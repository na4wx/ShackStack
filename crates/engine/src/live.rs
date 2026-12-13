//! Seam for live capture, so the engine stays free of device libraries.

use shackstack_domain::protocol::AudioDevice;

pub struct CaptureHealth {
    /// Total samples or overruns lost since the stream opened.
    pub dropped: u64,
    /// Set once the device can no longer deliver.
    pub error: Option<String>,
}

pub trait Capture: Send {
    fn name(&self) -> String;
    fn sample_rate(&self) -> u32;
    fn channels(&self) -> u16;
    /// Appends everything captured since the last call, without blocking.
    fn read(&mut self, out: &mut Vec<f32>) -> CaptureHealth;
}

pub trait AudioBackend: Send {
    fn inputs(&self) -> Result<Vec<AudioDevice>, String>;
    /// Must open exactly the requested device or fail.
    fn open(&self, id: &str) -> Result<Box<dyn Capture>, String>;

    fn outputs(&self) -> Result<Vec<AudioDevice>, String> {
        Ok(Vec::new())
    }
    /// Must open exactly the requested device or fail.
    fn open_output(&self, _id: &str) -> Result<Box<dyn Playback>, String> {
        Err("No audio output is available.".into())
    }
}

/// An output device held for transmitting.
pub trait Playback: Send {
    fn name(&self) -> String;
    /// Queues more mono audio on a continuous stream, for monitoring and live voice.
    fn feed(&mut self, _samples: &[f32], _sample_rate: u32) -> Result<(), String> {
        Err("This output cannot stream.".into())
    }
    /// Starts playing mono audio and returns at once.
    fn play(&mut self, samples: &[f32], sample_rate: u32) -> Result<(), String>;
    fn stop(&mut self);
    /// Why the device can no longer play, if it cannot.
    fn failure(&self) -> Option<String>;
}

/// UTC as Unix seconds. Replaceable so tests control time.
pub type UnixClock = Box<dyn Fn() -> f64 + Send>;

pub(crate) fn system_clock() -> UnixClock {
    Box::new(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
    })
}
