//! This computer's speakers and microphone for a station that is somewhere else.
//!
//! The station plays what it hears to a virtual headset and listens to a virtual microphone (see
//! `shackstack_engine::remote_audio`); these two workers carry that audio to and from this
//! computer's own sound devices, over the same connection as the commands.

use shackstack_audio::CpalBackend;
use shackstack_engine::live::AudioBackend;
use shackstack_remote::Remote;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(100);
const RETRY: Duration = Duration::from_secs(1);
const MIC_EVERY: Duration = Duration::from_millis(40);

/// A background loop that ends when dropped.
pub struct Worker(Arc<AtomicBool>);

impl Drop for Worker {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// What the microphone picked up and what became of it, for the level bar.
#[derive(Default)]
pub struct MicMeter {
    started: Option<Instant>,
    /// Loudest sample since the last reading, and since the talk began (1.0 is full scale).
    now: f32,
    best: f32,
    captured: bool,
    /// Blocks the station took into an open microphone.
    reached: u32,
    problem: Option<String>,
}

#[derive(serde::Serialize)]
pub struct MicReading {
    ms: u64,
    now: f32,
    best: f32,
    captured: bool,
    reached: u32,
    problem: Option<String>,
}

impl MicMeter {
    fn heard(&mut self, samples: &[f32]) {
        let peak = samples.iter().fold(0.0f32, |peak, v| peak.max(v.abs()));
        self.captured |= !samples.is_empty();
        self.now = self.now.max(peak);
        self.best = self.best.max(peak);
    }

    /// The station answers `false` while no talk has its microphone open, which is normal for the
    /// first and last blocks, so only blocks taken and errors are counted.
    fn sent(&mut self, taken: Result<bool, String>) {
        match taken {
            Ok(true) => {
                self.reached += 1;
                self.problem = None;
            }
            Ok(false) => {}
            Err(error) => self.problem = Some(error),
        }
    }

    pub fn read(&mut self) -> Option<MicReading> {
        let ms = self.started?.elapsed().as_millis() as u64;
        let now = std::mem::take(&mut self.now);
        let Self { best, captured, reached, ref problem, .. } = *self;
        Some(MicReading { ms, now, best, captured, reached, problem: problem.clone() })
    }
}

pub type Meter = Arc<Mutex<MicMeter>>;

fn note(meter: &Meter, change: impl FnOnce(&mut MicMeter)) {
    change(&mut meter.lock().unwrap_or_else(PoisonError::into_inner));
}

/// The audio workers in use: at most one of each.
#[derive(Default)]
pub struct Here {
    pub listening: Option<Worker>,
    pub talking: Option<Worker>,
    /// Kept after the talk ends, so the last reading can still be seen.
    pub meter: Meter,
}

#[derive(serde::Serialize)]
pub struct Devices {
    inputs: Vec<shackstack_domain::protocol::AudioDevice>,
    outputs: Vec<shackstack_domain::protocol::AudioDevice>,
}

pub fn devices() -> Result<Devices, String> {
    let backend = CpalBackend;
    Ok(Devices { inputs: backend.inputs()?, outputs: backend.outputs()? })
}

/// Opens `device` now, so a wrong choice is reported to the person who made it, then plays the
/// station's received audio on it until the worker is dropped.
pub fn listen(remote: Remote, device: &str) -> Result<Worker, String> {
    let mut speaker = CpalBackend.open_output(device)?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::spawn(move || {
        let mut next = 0;
        while !flag.load(Ordering::Relaxed) {
            match remote.audio(next) {
                Ok((rate, first, samples)) => {
                    next = first + samples.len() as u64;
                    if !samples.is_empty() && rate > 0 && speaker.feed(&samples, rate).is_err() {
                        break;
                    }
                    std::thread::sleep(POLL);
                }
                Err(_) => std::thread::sleep(RETRY),
            }
            if speaker.failure().is_some() {
                break;
            }
        }
        speaker.stop();
    });
    Ok(Worker(stop))
}

/// Sends the microphone `device` to the station until the worker is dropped.
pub fn talk(remote: Remote, device: &str, meter: Meter) -> Result<Worker, String> {
    let mut mic = CpalBackend.open(device)?;
    note(&meter, |m| *m = MicMeter { started: Some(Instant::now()), ..MicMeter::default() });
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::spawn(move || {
        let mut heard = Vec::new();
        while !flag.load(Ordering::Relaxed) {
            heard.clear();
            let health = mic.read(&mut heard);
            if !heard.is_empty() {
                note(&meter, |m| m.heard(&heard));
                // A failed send is speech lost, not worth stopping the talk for, but it is shown.
                let taken = remote.mic(mic.sample_rate(), &heard).map_err(|e| e.message);
                note(&meter, |m| m.sent(taken));
            }
            if let Some(error) = health.error {
                note(&meter, |m| m.problem = Some(format!("Microphone lost: {error}")));
                break;
            }
            std::thread::sleep(MIC_EVERY);
        }
    });
    Ok(Worker(stop))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_meter_tells_silence_from_speech_and_loss_from_delivery() {
        let mut meter = MicMeter { started: Some(Instant::now()), ..MicMeter::default() };
        meter.heard(&[0.0, 0.0]);
        let quiet = meter.read().unwrap();
        assert!(quiet.captured && quiet.best == 0.0 && quiet.reached == 0);
        meter.heard(&[0.1, -0.5]);
        meter.sent(Err("unreachable".into()));
        assert_eq!(meter.read().unwrap().problem.as_deref(), Some("unreachable"));
        meter.sent(Ok(false));
        meter.sent(Ok(true));
        let later = meter.read().unwrap();
        assert_eq!((later.best, later.now, later.reached, later.problem), (0.5, 0.0, 1, None));
    }
}
