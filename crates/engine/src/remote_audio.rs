//! The connecting computer's headset and microphone, as two virtual devices.
//!
//! Over the network the station cannot play to, or listen on, the machine the
//! operator is sitting at. These two devices stand in for it: what the station
//! would play to a headset waits here until the client fetches it, and what the
//! client records waits here until a talk reads it. They are never offered in
//! the device lists, and never to the radio or as a receive input.

use crate::live::{AudioBackend, Capture, CaptureHealth, Playback};
use shackstack_domain::protocol::AudioDevice;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

pub const REMOTE_HEADSET: &str = "remote:headset";
pub const REMOTE_MIC: &str = "remote:mic";

/// Seconds of received audio kept for a client that is slow to fetch it.
const HEARD_KEEP_S: usize = 8;
/// Seconds of microphone audio kept for a station that is slow to read it.
const MIC_KEEP_S: usize = 2;
const DEFAULT_MIC_RATE: u32 = 48_000;

pub fn is_remote_device(id: &str) -> bool {
    id == REMOTE_HEADSET || id == REMOTE_MIC
}

#[derive(Default)]
struct Inner {
    rate: u32,
    heard: VecDeque<f32>,
    /// Count of samples that came before `heard[0]`, so a client can ask for "from here".
    start: u64,
    listening: bool,
    mic_rate: u32,
    mic: VecDeque<f32>,
    mic_open: bool,
}

/// Shared between the station (through the virtual devices) and the network service.
#[derive(Clone, Default)]
pub struct RemoteAudio(Arc<Mutex<Inner>>);

fn lock(m: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl RemoteAudio {
    /// What has been heard from sample number `from` on: its rate, the number of
    /// its first sample, and the samples. A client that fell behind, or that
    /// outlived a restart, gets what there is and sees from the number that it
    /// missed some.
    pub fn heard(&self, from: u64) -> (u32, u64, Vec<f32>) {
        let inner = lock(&self.0);
        let end = inner.start + inner.heard.len() as u64;
        let first = if from < inner.start || from > end { inner.start } else { from };
        let skip = (first - inner.start) as usize;
        (inner.rate, first, inner.heard.iter().skip(skip).copied().collect())
    }

    /// Whether a client has asked to listen.
    pub fn listening(&self) -> bool {
        lock(&self.0).listening
    }

    /// Whether a talk is waiting for microphone audio.
    pub fn mic_wanted(&self) -> bool {
        lock(&self.0).mic_open
    }

    /// Adds microphone audio. Dropped, and `false`, unless a talk has the microphone open.
    pub fn push_mic(&self, rate: u32, samples: &[f32]) -> bool {
        let mut inner = lock(&self.0);
        if !inner.mic_open || rate == 0 {
            return false;
        }
        inner.mic_rate = rate;
        inner.mic.extend(samples);
        let keep = MIC_KEEP_S * rate as usize;
        let excess = inner.mic.len().saturating_sub(keep);
        inner.mic.drain(..excess);
        true
    }
}

struct Headset(RemoteAudio);

impl Headset {
    fn open(remote: &RemoteAudio) -> Self {
        let mut inner = lock(&remote.0);
        inner.listening = true;
        // Whatever was left from before is stale.
        inner.start += inner.heard.len() as u64;
        inner.heard.clear();
        Self(remote.clone())
    }
}

impl Playback for Headset {
    fn name(&self) -> String {
        "Connecting computer's headset".into()
    }

    fn feed(&mut self, samples: &[f32], sample_rate: u32) -> Result<(), String> {
        let mut inner = lock(&(self.0).0);
        if inner.rate != sample_rate {
            inner.start += inner.heard.len() as u64;
            inner.heard.clear();
            inner.rate = sample_rate;
        }
        inner.heard.extend(samples);
        let excess = inner.heard.len().saturating_sub(HEARD_KEEP_S * sample_rate as usize);
        inner.heard.drain(..excess);
        inner.start += excess as u64;
        Ok(())
    }

    fn play(&mut self, samples: &[f32], sample_rate: u32) -> Result<(), String> {
        self.feed(samples, sample_rate)
    }

    fn stop(&mut self) {}

    fn failure(&self) -> Option<String> {
        None
    }
}

impl Drop for Headset {
    fn drop(&mut self) {
        let mut inner = lock(&(self.0).0);
        inner.listening = false;
        inner.start += inner.heard.len() as u64;
        inner.heard.clear();
    }
}

struct Microphone(RemoteAudio);

impl Microphone {
    fn open(remote: &RemoteAudio) -> Self {
        let mut inner = lock(&remote.0);
        inner.mic.clear();
        inner.mic_open = true;
        Self(remote.clone())
    }
}

impl Capture for Microphone {
    fn name(&self) -> String {
        "Connecting computer's microphone".into()
    }

    fn sample_rate(&self) -> u32 {
        match lock(&(self.0).0).mic_rate {
            0 => DEFAULT_MIC_RATE,
            rate => rate,
        }
    }

    fn channels(&self) -> u16 {
        1
    }

    fn read(&mut self, out: &mut Vec<f32>) -> CaptureHealth {
        out.extend(lock(&(self.0).0).mic.drain(..));
        CaptureHealth { dropped: 0, error: None }
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        let mut inner = lock(&(self.0).0);
        inner.mic_open = false;
        inner.mic.clear();
    }
}

struct WithRemote {
    inner: Box<dyn AudioBackend>,
    remote: RemoteAudio,
}

impl AudioBackend for WithRemote {
    fn inputs(&self) -> Result<Vec<AudioDevice>, String> {
        self.inner.inputs()
    }

    fn open(&self, id: &str) -> Result<Box<dyn Capture>, String> {
        match id {
            REMOTE_MIC => Ok(Box::new(Microphone::open(&self.remote))),
            REMOTE_HEADSET => Err("That is a headset, not a microphone.".into()),
            _ => self.inner.open(id),
        }
    }

    fn outputs(&self) -> Result<Vec<AudioDevice>, String> {
        self.inner.outputs()
    }

    fn open_output(&self, id: &str) -> Result<Box<dyn Playback>, String> {
        match id {
            REMOTE_HEADSET => Ok(Box::new(Headset::open(&self.remote))),
            REMOTE_MIC => Err("That is a microphone, not a headset.".into()),
            _ => self.inner.open_output(id),
        }
    }
}

/// `inner` plus the connecting computer's two devices, and the handle the network service uses.
pub fn with_remote(inner: Box<dyn AudioBackend>) -> (Box<dyn AudioBackend>, RemoteAudio) {
    let remote = RemoteAudio::default();
    (Box::new(WithRemote { inner, remote: remote.clone() }), remote)
}
