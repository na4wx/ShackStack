//! The engine-facing seam: an IQ source turned into audio per receiver.

use crate::{ReceiverAudio, ReceiverSet, SdrError, SpectrumRows};
use rustfft::num_complex::Complex32;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceInfo {
    pub sample_rate: f64,
    /// `None` when the source does not say. Never guessed.
    pub center_hz: Option<f64>,
    /// A live source cannot be paused or sought.
    pub live: bool,
}

/// What one read returned.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Read {
    pub samples: usize,
    /// Samples known to be missing immediately before these.
    pub lost_before: u64,
    /// The stream is not continuous with the previous read (gap, seek, retune).
    pub discontinuity: bool,
    pub center_hz: Option<f64>,
    /// A recording has been read to its end.
    pub end: bool,
}

pub trait IqSource: Send {
    fn info(&self) -> SourceInfo;

    /// Appends at most `max` samples to `out`. A live source returns what has
    /// arrived, possibly nothing, without blocking for long.
    fn read(&mut self, out: &mut Vec<Complex32>, max: usize) -> Result<Read, SdrError>;

    /// Moves the centre frequency. Recordings cannot.
    fn tune(&mut self, _center_hz: f64) -> Result<(), SdrError> {
        Err(SdrError::Unsupported("this source cannot be retuned".into()))
    }

    /// Index of the next sample, for a recording.
    fn position(&self) -> Option<u64> {
        None
    }

    /// Moves to a sample of a recording. A receiver cannot.
    fn seek(&mut self, _sample: u64) -> Result<(), SdrError> {
        Err(SdrError::Unsupported("this source cannot be sought".into()))
    }
}

#[derive(Debug)]
pub struct Block {
    /// The raw samples, for IQ recording.
    pub iq: Vec<Complex32>,
    pub read: Read,
    /// One entry per receiver, in the order added.
    pub audio: Vec<ReceiverAudio>,
    /// New spectrum rows, dBFS, lowest frequency first.
    pub rows: Vec<Vec<f32>>,
}

pub struct SdrSession {
    pub source: Box<dyn IqSource>,
    pub receivers: ReceiverSet,
    pub spectrum: SpectrumRows,
    /// For a source wired Q-first, which mirrors the spectrum.
    pub swap_iq: bool,
}

impl SdrSession {
    pub fn new(source: Box<dyn IqSource>, fft_size: usize, rows_per_second: f64) -> Result<Self, SdrError> {
        let rate = source.info().sample_rate;
        Ok(Self {
            receivers: ReceiverSet::new(rate)?,
            spectrum: SpectrumRows::new(fft_size, rate, rows_per_second)?,
            source,
            swap_iq: false,
        })
    }

    /// Reads up to `max` samples and processes them.
    pub fn pump(&mut self, max: usize) -> Result<Block, SdrError> {
        let mut iq = Vec::new();
        let read = self.source.read(&mut iq, max)?;
        if self.swap_iq {
            for c in &mut iq {
                *c = Complex32::new(c.im, c.re);
            }
        }
        if read.discontinuity {
            self.spectrum.clear();
        }
        let audio = self.receivers.process(&iq);
        let rows = self.spectrum.push(&iq);
        Ok(Block { iq, read, audio, rows })
    }
}
