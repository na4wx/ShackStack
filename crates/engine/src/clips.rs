//! Recorded voice messages: mono WAV files in `<data>/voice`.

use crate::live::Capture;
use crate::Station;
use shackstack_domain::protocol::{Reply, StationError};
use shackstack_dsp::Audio;
use std::path::{Path, PathBuf};

fn fail(message: impl ToString) -> StationError {
    StationError::new("voice", message.to_string())
}

/// Longer than one transmission can be.
const MAX_CLIP_S: usize = 60;
/// Quieter than this at either end is dead air.
const SILENCE: f32 = 0.02;

/// A voice memory being recorded from the operator's microphone.
pub(crate) struct Recording {
    mic: Box<dyn Capture>,
    samples: Vec<f32>,
}

fn trimmed(samples: &[f32]) -> &[f32] {
    let loud = |v: &f32| v.abs() > SILENCE;
    match (samples.iter().position(loud), samples.iter().rposition(loud)) {
        (Some(from), Some(to)) => &samples[from..=to],
        _ => &[],
    }
}

impl Station {
    fn clip_dir(&self) -> PathBuf {
        self.data_dir.join("voice")
    }

    fn clip_names(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.clip_dir()).into_iter().flatten().flatten();
        let mut names: Vec<String> = entries
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "wav"))
            .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .collect();
        names.sort();
        names
    }

    pub(crate) fn clips(&self) -> Reply {
        Reply::Clips(self.clip_names())
    }

    /// Only a listed name is opened, so a name cannot reach outside the folder.
    pub(crate) fn load_clip(&self, name: &str) -> Result<Audio, StationError> {
        if !self.clip_names().iter().any(|n| n == name) {
            return Err(fail("Choose a recorded voice message to send."));
        }
        shackstack_dsp::load_wav(&self.clip_dir().join(format!("{name}.wav"))).map_err(fail)
    }

    fn store_clip(&self, stem: &str, samples: &[f32], rate: u32) -> Result<Reply, StationError> {
        let samples = trimmed(samples);
        if samples.is_empty() {
            return Err(fail("That audio is silent."));
        }
        if samples.len() > MAX_CLIP_S * rate as usize {
            return Err(fail("Voice messages are limited to 60 seconds."));
        }
        std::fs::create_dir_all(self.clip_dir()).map_err(fail)?;
        let path = (1..)
            .map(|n| if n == 1 { stem.to_string() } else { format!("{stem}-{n}") })
            .map(|name| self.clip_dir().join(format!("{name}.wav")))
            .find(|p| !p.exists())
            .expect("an unused name");
        shackstack_dsp::save_wav(&path, samples, rate).map_err(fail)?;
        Ok(self.clips())
    }

    pub(crate) fn import_clip(&mut self, path: &str) -> Result<Reply, StationError> {
        let path = Path::new(path.trim());
        let audio = shackstack_dsp::load_wav(path).map_err(fail)?;
        let stem = path.file_stem().map_or_else(|| "message".into(), |s| s.to_string_lossy().into_owned());
        self.store_clip(&stem, &audio.samples, audio.sample_rate)
    }

    /// Starts recording from `mic_id`, or with `None` stops and keeps what was
    /// said. Nothing is transmitted.
    pub(crate) fn record_memory(&mut self, mic_id: Option<&str>) -> Result<Reply, StationError> {
        let Some(mic_id) = mic_id else {
            self.pump_memory();
            let Some(done) = self.memory.take() else { return Ok(self.clips()) };
            let rate = done.mic.sample_rate();
            return self.store_clip("memory", &done.samples, rate);
        };
        if self.talk.is_some() {
            return Err(fail("Release talk before recording."));
        }
        let mic = self.backend()?.open(mic_id).map_err(fail)?;
        self.memory = Some(Recording { mic, samples: Vec::new() });
        Ok(self.clips())
    }

    /// Gathers microphone audio, stopping at the longest message.
    pub(crate) fn pump_memory(&mut self) {
        let Some(memory) = self.memory.as_mut() else { return };
        let health = memory.mic.read(&mut memory.samples);
        memory.samples.truncate(MAX_CLIP_S * memory.mic.sample_rate() as usize);
        if let Some(error) = health.error {
            self.memory = None;
            self.notice = Some(format!("Microphone lost: {error}."));
        }
    }

    pub(crate) fn delete_clip(&mut self, name: &str) -> Result<Reply, StationError> {
        if !self.clip_names().iter().any(|n| n == name) {
            return Err(fail("There is no such voice message."));
        }
        std::fs::remove_file(self.clip_dir().join(format!("{name}.wav"))).map_err(fail)?;
        Ok(self.clips())
    }

    /// Keeps the last `seconds` of live input, such as a microphone, as a message.
    pub(crate) fn record_clip(&mut self, seconds: u32) -> Result<Reply, StationError> {
        let source = self
            .source
            .as_ref()
            .filter(|s| s.live.is_some())
            .ok_or_else(|| fail("Listen to your microphone first, then record."))?;
        let rate = source.info.sample_rate;
        let want = seconds.clamp(1, MAX_CLIP_S as u32) as usize * rate as usize;
        let from = source.end().saturating_sub(want).max(source.base);
        let samples = source.slice(from, source.end()).to_vec();
        self.store_clip("message", &samples, rate)
    }
}
