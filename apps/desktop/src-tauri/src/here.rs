//! This computer's speakers and microphone for a station that is somewhere else.
//!
//! The station plays what it hears to a virtual headset and listens to a virtual microphone (see
//! `shackstack_engine::remote_audio`); these two workers carry that audio to and from this
//! computer's own sound devices, over the same connection as the commands.

use shackstack_audio::CpalBackend;
use shackstack_domain::protocol::{Command, Reply, Snapshot, TxState};
use shackstack_engine::live::{AudioBackend, Playback};
use shackstack_engine::remote_audio::REMOTE_HEADSET;
use shackstack_engine::Station;
use shackstack_remote::Remote;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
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
    pub receiving: Option<Worker>,
    pub shared: Arc<Receiving>,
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

/// What the station was last seen doing, taken from the snapshots the window already asks for.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Seen {
    /// Receiving a voice mode, and not transmitting.
    pub speech: bool,
    /// The device the station is playing to.
    pub monitor: Option<String>,
}

/// What the receiving loop shares with the window's commands.
#[derive(Default)]
pub struct Receiving {
    speaker: Mutex<Option<Box<dyn Playback>>>,
    /// Applied here, so that the audio recognised does not depend on how loud it is played.
    volume: Mutex<f32>,
    seen: Mutex<Seen>,
    /// The station's voice modes. Its snapshots carry the mode list only when the window lacks it.
    voice: Mutex<Option<Vec<String>>>,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Receiving {
    /// Opens `device` now, so a wrong choice is reported to the person who made it, then plays the
    /// station's received audio on it. `None` stops.
    pub fn play_on(&self, device: Option<&str>) -> Result<(), String> {
        let mut speaker = held(&self.speaker);
        *speaker = None;
        if let Some(device) = device {
            *speaker = Some(CpalBackend.open_output(device)?);
        }
        Ok(())
    }

    pub fn set_volume(&self, volume: f32) {
        *held(&self.volume) = volume;
    }

    pub fn saw(&self, snap: &Snapshot) {
        let mut voice = held(&self.voice);
        if !snap.modules.is_empty() {
            let spoken =
                snap.modules.iter().filter(|m| m.manifest.capabilities.iter().any(|c| c == "voice_clips"));
            *voice = Some(spoken.map(|m| m.manifest.id.clone()).collect());
        }
        let speech = voice.as_ref().zip(snap.active_module.as_ref()).is_some_and(|(v, a)| v.contains(a));
        *held(&self.seen) = Seen {
            speech: speech && snap.tx.state != TxState::Transmitting,
            monitor: snap.monitor_id.clone(),
        };
    }
}

/// Fetches the station's received audio for as long as the worker lives, to play it here and to
/// recognise the speech in it here. The station is left to do neither.
pub fn receive(remote: Remote, station: Arc<Mutex<Station>>, shared: Arc<Receiving>) -> Worker {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::spawn(move || {
        // This computer does the recognising, so the station's own is turned off.
        let off = Command::SetTranscription { enabled: false, model: String::new() };
        if let Err(e) = remote.command(&off) {
            eprintln!("the station's voice to text was left as it was: {e:?}");
        }
        let mut next = 0;
        while !flag.load(Ordering::Relaxed) {
            std::thread::sleep(POLL);
            let transcribing = lock_station(&station).transcribing();
            // The window may have had the list before this began, and then never be sent it again.
            if transcribing && held(&shared.voice).is_none() {
                if let Ok(Reply::Snapshot(snap)) =
                    remote.command(&Command::Snapshot { after: 0, modules_rev: 0 })
                {
                    shared.saw(&snap);
                }
            }
            let seen = held(&shared.seen).clone();
            let wanted = transcribing && seen.speech;
            // The station offers the audio only while something is listening to it.
            if wanted && seen.monitor.is_none() {
                let _ = remote
                    .command(&Command::SetMonitor { output_id: Some(REMOTE_HEADSET.into()), volume: 1.0 });
            }
            if !wanted && held(&shared.speaker).is_none() {
                continue;
            }
            let Ok((rate, first, mut samples)) = remote.audio(next) else {
                std::thread::sleep(RETRY);
                continue;
            };
            next = first + samples.len() as u64;
            if samples.is_empty() || rate == 0 || flag.load(Ordering::Relaxed) {
                continue;
            }
            lock_station(&station).hear_elsewhere(&samples, rate, seen.speech);
            let volume = *held(&shared.volume);
            let mut speaker = held(&shared.speaker);
            if let Some(out) = speaker.as_mut() {
                samples.iter_mut().for_each(|v| *v = (*v * volume).clamp(-1.0, 1.0));
                if out.feed(&samples, rate).is_err() || out.failure().is_some() {
                    out.stop();
                    *speaker = None;
                }
            }
        }
    });
    Worker(stop)
}

fn lock_station(s: &Mutex<Station>) -> MutexGuard<'_, Station> {
    s.lock().unwrap_or_else(PoisonError::into_inner)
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
    use shackstack_engine::Registry;

    #[test]
    fn speech_is_looked_for_only_while_the_station_receives_a_voice_mode() {
        let dir = std::env::temp_dir().join(format!("shackstack-seen-{}", std::process::id()));
        let registry = Registry::with_extras(shackstack_builtins::providers, Vec::new()).unwrap().0;
        let mut station = Station::new(registry, dir.clone(), dir.clone()).unwrap();
        let shared = Receiving::default();
        let mut ask = |mode: &str, modules_rev| {
            let id = format!("shackstack.mode.{mode}");
            station.handle(Command::SelectModule { id }).unwrap();
            match station.handle(Command::Snapshot { after: 0, modules_rev }) {
                Ok(Reply::Snapshot(snap)) => snap,
                _ => panic!("no snapshot"),
            }
        };
        let speech = |snap: &Snapshot| {
            shared.saw(snap);
            held(&shared.seen).speech
        };
        let first = ask("usb", 0);
        assert!(speech(&first));
        // The window now holds the mode list, so the station leaves it out from then on.
        let next = ask("usb", first.modules_rev);
        assert!(next.modules.is_empty());
        assert!(speech(&next), "voice mode forgotten once the list is left out");
        assert!(!speech(&ask("ft8", first.modules_rev)));
        assert!(speech(&ask("fm", first.modules_rev)));
        let _ = std::fs::remove_dir_all(dir);
    }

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
