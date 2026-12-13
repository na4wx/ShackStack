//! Rate conversion and sample formats shared by the two protocols.

use shackstack_dsp::Resampler;

/// Streaming conversion to a fixed rate; passes audio through when already there.
pub struct ToRate {
    to: u32,
    from: u32,
    cutoff_hz: f64,
    resampler: Option<Resampler>,
}

impl ToRate {
    pub fn new(to: u32, cutoff_hz: f64) -> Self {
        Self { to, from: to, cutoff_hz, resampler: None }
    }

    pub fn push(&mut self, input: &[f32], from: u32) -> Vec<f32> {
        if from != self.from {
            self.from = from;
            let cutoff = self.cutoff_hz.min(0.48 * f64::from(from));
            self.resampler = (from != self.to).then(|| Resampler::new(from, self.to, cutoff));
        }
        match self.resampler.as_mut() {
            Some(r) => r.push(input),
            None => input.iter().map(|&v| if v.is_finite() { v } else { 0.0 }).collect(),
        }
    }

    pub fn reset(&mut self) {
        self.from = self.to;
        self.resampler = None;
    }
}

/// Silence sent before a modulator's first frame, so that a playback queue fed
/// one modem frame at a time does not run dry between frames.
pub const LEAD_S: f64 = 0.06;

pub fn to_i16(v: f32) -> i16 {
    (v * 32_767.0).clamp(-32_767.0, 32_767.0) as i16
}

pub fn from_i16(v: i16) -> f32 {
    f32::from(v) / 32_768.0
}

/// Decoded speech waiting to be taken, bounded in case nobody listens.
#[derive(Default)]
pub struct Speech(Vec<f32>);

impl Speech {
    const RATE: u32 = 8_000;
    const LIMIT: usize = 10 * Self::RATE as usize;

    pub fn push(&mut self, samples: &[i16]) {
        self.0.extend(samples.iter().map(|&v| from_i16(v)));
        let excess = self.0.len().saturating_sub(Self::LIMIT);
        self.0.drain(..excess);
    }

    pub fn take(&mut self, out: &mut Vec<f32>) -> Option<u32> {
        if self.0.is_empty() {
            return None;
        }
        out.append(&mut self.0);
        Some(Self::RATE)
    }
}
