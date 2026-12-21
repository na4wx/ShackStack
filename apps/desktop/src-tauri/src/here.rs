//! This computer's speakers and microphone for a station that is somewhere else.
//!
//! The station plays what it hears to a virtual headset and listens to a virtual microphone (see
//! `shackstack_engine::remote_audio`); these two workers carry that audio to and from this
//! computer's own sound devices, over the same connection as the commands.

use shackstack_audio::CpalBackend;
use shackstack_engine::live::AudioBackend;
use shackstack_remote::Remote;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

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

/// The audio workers in use: at most one of each.
#[derive(Default)]
pub struct Here {
    pub listening: Option<Worker>,
    pub talking: Option<Worker>,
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
pub fn talk(remote: Remote, device: &str) -> Result<Worker, String> {
    let mut mic = CpalBackend.open(device)?;
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    std::thread::spawn(move || {
        let mut heard = Vec::new();
        while !flag.load(Ordering::Relaxed) {
            heard.clear();
            let health = mic.read(&mut heard);
            if !heard.is_empty() {
                // A failed send is speech lost, not worth stopping the talk for.
                let _ = remote.mic(mic.sample_rate(), &heard);
            }
            if health.error.is_some() {
                break;
            }
            std::thread::sleep(MIC_EVERY);
        }
    });
    Ok(Worker(stop))
}
