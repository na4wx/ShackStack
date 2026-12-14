//! The current receive source: a recording played on a virtual clock, or a
//! live capture kept in a rolling buffer.

use crate::live::Capture;
use serde::{Deserialize, Serialize};
use shackstack_domain::protocol::{SourceInfo, StationError};
use std::path::Path;

/// Rolling buffer length for live capture.
pub(crate) const KEEP_S: usize = 120;

/// Optional `<recording>.json` next to the WAV.
#[derive(Default, Deserialize, Serialize)]
pub(crate) struct Sidecar {
    pub name: Option<String>,
    pub provenance: Option<String>,
    pub utc_origin: Option<String>,
    pub dial_hz: Option<u64>,
    pub radio_mode: Option<String>,
}

pub(crate) struct Live {
    pub capture: Box<dyn Capture>,
    pub dropped: u64,
    /// Added to sample time to keep it aligned with UTC after gaps or drift.
    pub time_offset: f64,
    /// An IQ recording paced like a receiver: never transmit or report from it.
    pub replay: bool,
    /// When to next try reopening a sound card that dropped out; `None` while it works.
    pub retry_at: Option<f64>,
}

pub(crate) struct Source {
    /// `samples[0]` is absolute sample number `base`.
    pub samples: Vec<f32>,
    pub base: usize,
    pub info: SourceInfo,
    /// Absolute sample number processed so far.
    pub position: usize,
    pub playing: bool,
    /// Fraction of a sample owed by the virtual clock.
    pub carry: f64,
    pub live: Option<Live>,
    /// The file a recording was opened from.
    pub path: Option<std::path::PathBuf>,
}

impl Source {
    pub fn open(path: &Path) -> Result<Self, StationError> {
        let audio = shackstack_dsp::load_wav(path).map_err(|e| StationError::new("source", e.to_string()))?;
        let sidecar_path = path.with_extension("json");
        let sidecar: Sidecar = match std::fs::read_to_string(&sidecar_path) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|e| StationError::new("source", format!("bad metadata file: {e}")))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Sidecar::default(),
            Err(e) => return Err(StationError::new("source", e.to_string())),
        };
        let file_name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let info = SourceInfo {
            live: false,
            name: sidecar.name.unwrap_or(file_name),
            provenance: sidecar.provenance.unwrap_or_else(|| "unknown".into()),
            sample_rate: audio.sample_rate,
            channels: audio.source_channels,
            duration_s: audio.samples.len() as f64 / f64::from(audio.sample_rate),
            utc_origin: sidecar.utc_origin,
            dial_hz: sidecar.dial_hz,
            radio_mode: sidecar.radio_mode,
            clipped_samples: u32::try_from(audio.clipped).unwrap_or(u32::MAX),
            dropped_samples: 0,
            fault: None,
        };
        Ok(Self {
            samples: audio.samples,
            base: 0,
            info,
            position: 0,
            playing: false,
            carry: 0.0,
            live: None,
            path: Some(path.to_path_buf()),
        })
    }

    pub fn from_capture(capture: Box<dyn Capture>, utc_now: f64) -> Self {
        let info = SourceInfo {
            live: true,
            name: capture.name(),
            provenance: "live audio input".into(),
            sample_rate: capture.sample_rate(),
            channels: capture.channels(),
            duration_s: 0.0,
            utc_origin: chrono::DateTime::from_timestamp_millis((utc_now * 1000.0) as i64)
                .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
            dial_hz: None,
            radio_mode: None,
            clipped_samples: 0,
            dropped_samples: 0,
            fault: None,
        };
        Self {
            samples: Vec::new(),
            base: 0,
            info,
            position: 0,
            playing: true,
            carry: 0.0,
            live: Some(Live { capture, dropped: 0, time_offset: 0.0, replay: false, retry_at: None }),
            path: None,
        }
    }

    pub fn rate(&self) -> f64 {
        f64::from(self.info.sample_rate)
    }

    pub fn seconds(&self) -> f64 {
        self.position as f64 / self.rate()
    }

    pub fn end(&self) -> usize {
        self.base + self.samples.len()
    }

    /// Samples `[from, to)` by absolute number; both must be buffered.
    pub fn slice(&self, from: usize, to: usize) -> &[f32] {
        &self.samples[from - self.base..to - self.base]
    }

    pub fn utc_origin_s(&self) -> Option<f64> {
        let text = self.info.utc_origin.as_deref()?;
        chrono::DateTime::parse_from_rfc3339(text).ok().map(|t| t.timestamp_millis() as f64 / 1000.0)
    }

    /// Drops old live audio, keeping the last `KEEP_S` seconds.
    pub fn trim(&mut self) {
        let keep = KEEP_S * self.info.sample_rate as usize;
        // Trim in one-second steps so the buffer is not shifted every tick.
        if self.live.is_some() && self.samples.len() > keep + self.info.sample_rate as usize {
            let excess = self.samples.len() - keep;
            self.samples.drain(..excess);
            self.base += excess;
        }
    }
}
