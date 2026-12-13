//! Converts the source's sample rate to the modem's.

use std::f64::consts::PI;

const HALF: usize = 16;

/// Windowed-sinc resampler with a continuous input position.
pub(crate) struct Resampler {
    step: f64,
    /// Low-pass corner as a fraction of the input rate.
    cutoff: f64,
    buffer: Vec<f32>,
    position: f64,
}

impl Resampler {
    pub(crate) fn new(from: u32, to: u32) -> Self {
        let step = f64::from(from) / f64::from(to);
        Self { step, cutoff: 0.45 / step.max(1.0), buffer: vec![0.0; HALF], position: HALF as f64 }
    }

    pub(crate) fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.step == 1.0 {
            out.extend_from_slice(input);
            return;
        }
        self.buffer.extend_from_slice(input);
        let reach = (HALF as f64 * self.step.max(1.0)).ceil() as usize;
        while self.position + reach as f64 + 1.0 < self.buffer.len() as f64 {
            let centre = self.position;
            let first = (centre.floor() as usize).saturating_sub(reach - 1);
            let (mut sum, mut weight) = (0.0, 0.0);
            for (k, &sample) in self.buffer.iter().enumerate().skip(first).take(2 * reach) {
                let t = k as f64 - centre;
                if t.abs() >= reach as f64 {
                    continue;
                }
                let x = 2.0 * PI * self.cutoff * t;
                let sinc = if x == 0.0 { 1.0 } else { x.sin() / x };
                let w = sinc * (0.5 + 0.5 * (PI * t / reach as f64).cos());
                sum += w * f64::from(sample);
                weight += w;
            }
            out.push((sum / weight) as f32);
            self.position += self.step;
        }
        let used = (self.position as usize).saturating_sub(reach + 1).min(self.buffer.len());
        self.buffer.drain(..used);
        self.position -= used as f64;
    }
}
