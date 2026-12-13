//! Wideband spectrum from complex samples, lowest frequency first.

use crate::SdrError;
use rustfft::{num_complex::Complex32, Fft, FftPlanner};
use std::sync::Arc;

/// Offset from the centre frequency of bin `i` in a row of `bins`.
pub fn bin_offset_hz(i: usize, bins: usize, sample_rate: f64) -> f64 {
    (i as f64 - (bins / 2) as f64) * sample_rate / bins as f64
}

pub struct IqSpectrum {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    gain: f32,
}

impl IqSpectrum {
    /// `size` must be a power of two, 64 to 65536. Hann window.
    pub fn new(size: usize) -> Result<Self, SdrError> {
        if !(64..=65_536).contains(&size) || !size.is_power_of_two() {
            return Err(SdrError::OutOfRange(format!("FFT size {size}")));
        }
        let window: Vec<f32> =
            (0..size).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos()).collect();
        let gain = 1.0 / window.iter().sum::<f32>();
        Ok(Self { fft: FftPlanner::new().plan_fft_forward(size), window, gain })
    }

    pub fn size(&self) -> usize {
        self.window.len()
    }

    /// dBFS per bin, averaging the power of half-overlapped windows across
    /// `samples`. Index `size/2` is the centre frequency; lower indices are
    /// below it. `None` if there are fewer than `size` samples.
    pub fn row(&self, samples: &[Complex32]) -> Option<Vec<f32>> {
        let n = self.size();
        if samples.len() < n {
            return None;
        }
        let mut power = vec![0.0f32; n];
        let mut buf = vec![Complex32::default(); n];
        let mut count = 0;
        let mut start = 0;
        while start + n <= samples.len() {
            for ((b, &s), &w) in buf.iter_mut().zip(&samples[start..]).zip(&self.window) {
                *b = s * w;
            }
            self.fft.process(&mut buf);
            for (i, p) in power.iter_mut().enumerate() {
                *p += buf[(i + n / 2) % n].norm_sqr();
            }
            count += 1;
            start += n / 2;
        }
        let scale = self.gain * self.gain / count as f32;
        Some(power.iter().map(|p| 10.0 * (p * scale).max(1e-18).log10()).collect())
    }
}

/// Streaming rows at a fixed rate of source time.
pub struct SpectrumRows {
    spectrum: IqSpectrum,
    step: usize,
    pending: Vec<Complex32>,
}

impl SpectrumRows {
    /// Each row averages at most this many windows' worth of samples, which
    /// bounds the cost at high sample rates.
    const MAX_AVERAGE: usize = 8;

    pub fn new(size: usize, sample_rate: f64, rows_per_second: f64) -> Result<Self, SdrError> {
        if !(0.1..=100.0).contains(&rows_per_second) {
            return Err(SdrError::OutOfRange(format!("{rows_per_second} rows per second")));
        }
        let step = ((sample_rate / rows_per_second) as usize).max(1);
        Ok(Self { spectrum: IqSpectrum::new(size)?, step, pending: Vec::new() })
    }

    pub fn size(&self) -> usize {
        self.spectrum.size()
    }

    pub fn push(&mut self, samples: &[Complex32]) -> Vec<Vec<f32>> {
        let n = self.size();
        let keep = self.step.max(n);
        self.pending.extend_from_slice(samples);
        let mut rows = Vec::new();
        let mut used = 0;
        while used + keep <= self.pending.len() {
            let block = &self.pending[used..used + keep];
            let tail = keep.min(n * Self::MAX_AVERAGE);
            rows.extend(self.spectrum.row(&block[keep - tail..]));
            used += keep;
        }
        self.pending.drain(..used);
        rows
    }

    /// Forgets partial data, after a gap or retune.
    pub fn clear(&mut self) {
        self.pending.clear();
    }
}
