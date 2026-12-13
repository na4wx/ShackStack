//! Sample loading and spectral analysis. No UI, storage or device knowledge.
//!
//! Level reference: a full-scale sine centred on a bin reads 0 dBFS
//! (Hann window, coherent-gain corrected).

use rustfft::{num_complex::Complex32, Fft, FftPlanner};
use std::{path::Path, sync::Arc};

pub const MAX_SECONDS: u64 = 30 * 60;

#[derive(Debug, thiserror::Error)]
pub enum WavError {
    #[error("cannot read WAV: {0}")]
    Read(#[from] hound::Error),
    #[error("unsupported WAV: {0}")]
    Unsupported(String),
}

#[derive(Debug)]
pub struct Audio {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub source_channels: u16,
    pub clipped: usize,
}

/// Loads channel 0 as f32 in [-1, 1]. Other channels are ignored, not mixed.
pub fn load_wav(path: &Path) -> Result<Audio, WavError> {
    let mut reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    if spec.channels == 0 || !(4_000..=192_000).contains(&spec.sample_rate) {
        return Err(WavError::Unsupported(format!("{} ch at {} Hz", spec.channels, spec.sample_rate)));
    }
    if u64::from(reader.duration()) > MAX_SECONDS * u64::from(spec.sample_rate) {
        return Err(WavError::Unsupported("longer than 30 minutes".into()));
    }
    let step = usize::from(spec.channels);
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().step_by(step).collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = (1u64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .step_by(step)
                .map(|s| s.map(|v| v as f32 / scale))
                .collect::<Result<_, _>>()?
        }
    };
    if samples.is_empty() {
        return Err(WavError::Unsupported("no samples".into()));
    }
    let clipped = samples.iter().filter(|s| s.abs() >= 0.999).count();
    Ok(Audio { samples, sample_rate: spec.sample_rate, source_channels: spec.channels, clipped })
}

/// Writes mono 16-bit PCM.
pub fn save_wav(path: &Path, samples: &[f32], sample_rate: u32) -> Result<(), WavError> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec)?;
    for s in samples {
        writer.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)?;
    }
    writer.finalize()?;
    Ok(())
}

pub struct SpectrumAnalyzer {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    gain: f32,
}

impl SpectrumAnalyzer {
    pub fn new(size: usize) -> Self {
        let window: Vec<f32> =
            (0..size).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos()).collect();
        let gain = 2.0 / window.iter().sum::<f32>();
        Self { fft: FftPlanner::new().plan_fft_forward(size), window, gain }
    }

    pub fn size(&self) -> usize {
        self.window.len()
    }

    /// `size/2` dBFS bins for the window ending at `end` (zero padded before the start).
    pub fn dbfs_ending_at(&self, samples: &[f32], end: usize) -> Vec<f32> {
        let n = self.size();
        let end = end.min(samples.len());
        let mut buf = vec![Complex32::default(); n];
        let available = end.min(n);
        for i in 0..available {
            let k = n - available + i;
            buf[k].re = samples[end - available + i] * self.window[k];
        }
        self.fft.process(&mut buf);
        buf[..n / 2].iter().map(|c| 20.0 * (c.norm() * self.gain).max(1e-9).log10()).collect()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SignalMeasurement {
    pub peak_hz: f32,
    pub peak_dbfs: f32,
    pub noise_dbfs: f32,
    /// Width of the contiguous region within 26 dB of the peak (includes window leakage).
    pub bandwidth_hz: f32,
}

/// Measures the strongest component within `span_hz` of `target_hz`.
/// Noise is the median bin level of the whole spectrum.
pub fn measure(dbfs: &[f32], bin_hz: f32, target_hz: f32, span_hz: f32) -> Option<SignalMeasurement> {
    if dbfs.len() < 3 {
        return None;
    }
    let lo = (((target_hz - span_hz) / bin_hz).floor().max(1.0) as usize).min(dbfs.len() - 2);
    let hi = (((target_hz + span_hz) / bin_hz).ceil().max(1.0) as usize).min(dbfs.len() - 2);
    let k = (lo..=hi).max_by(|&a, &b| dbfs[a].total_cmp(&dbfs[b]))?;
    let (a, b, c) = (dbfs[k - 1], dbfs[k], dbfs[k + 1]);
    let denom = a - 2.0 * b + c;
    let delta = if denom.abs() > 1e-6 { (0.5 * (a - c) / denom).clamp(-0.5, 0.5) } else { 0.0 };
    let floor = b - 26.0;
    let left = (0..k).rev().take_while(|&i| dbfs[i] > floor).count();
    let right = dbfs[k + 1..].iter().take_while(|&&v| v > floor).count();
    let mut sorted = dbfs.to_vec();
    sorted.sort_by(f32::total_cmp);
    Some(SignalMeasurement {
        peak_hz: (k as f32 + delta) * bin_hz,
        peak_dbfs: b - 0.25 * (a - c) * delta,
        noise_dbfs: sorted[sorted.len() / 2],
        bandwidth_hz: (left + right + 1) as f32 * bin_hz,
    })
}

/// Streaming rate conversion by linear interpolation, for voice heard or sent
/// live. Sound cards mostly run at 44.1 or 48 kHz, where the images are far
/// above the voice band; use [`resample`] for whole recordings.
pub struct Linear {
    step: f64,
    /// Position of the next output, in samples after `last`.
    at: f64,
    last: f32,
}

impl Linear {
    pub fn new(from: u32, to: u32) -> Self {
        Self { step: f64::from(from) / f64::from(to.max(1)), at: 1.0, last: 0.0 }
    }

    pub fn push(&mut self, input: &[f32]) -> Vec<f32> {
        let mut out = Vec::new();
        for &next in input {
            while self.at <= 1.0 {
                out.push(self.last + (next - self.last) * self.at as f32);
                self.at += self.step;
            }
            self.at -= 1.0;
            self.last = next;
        }
        out
    }
}

/// Windowed-sinc low-pass and rate change, without non-finite values.
pub fn resample(input: &[f32], from: u32, to: u32, cutoff_hz: f64) -> Vec<f32> {
    const CROSSINGS: f64 = 16.0;
    let step = f64::from(from) / f64::from(to);
    let cutoff = cutoff_hz / f64::from(from); // cycles per input sample
    let half = CROSSINGS / (2.0 * cutoff);
    let length = (input.len() as f64 / step) as usize;
    (0..length)
        .map(|n| {
            let t = n as f64 * step;
            let first = (t - half).ceil().max(0.0) as usize;
            let last = ((t + half).floor().max(0.0) as usize).min(input.len().saturating_sub(1));
            let mut sum = 0.0;
            for (k, &v) in input.iter().enumerate().take(last + 1).skip(first) {
                let x = k as f64 - t;
                let a = std::f64::consts::TAU * cutoff * x;
                let sinc = if a.abs() < 1e-9 { 1.0 } else { a.sin() / a };
                let window = 0.5 + 0.5 * (std::f64::consts::PI * x / half).cos();
                if v.is_finite() {
                    sum += f64::from(v) * 2.0 * cutoff * sinc * window;
                }
            }
            sum as f32
        })
        .collect()
}

/// Streaming [`resample`]: the same filter, fed block by block, for decoders
/// that need their own sample rate and would hear aliases from [`Linear`].
pub struct Resampler {
    step: f64,
    cutoff: f64,
    half: f64,
    history: Vec<f32>,
    /// Position of the next output within `history`.
    at: f64,
}

impl Resampler {
    pub fn new(from: u32, to: u32, cutoff_hz: f64) -> Self {
        let cutoff = cutoff_hz / f64::from(from);
        let half = 16.0 / (2.0 * cutoff);
        Self { step: f64::from(from) / f64::from(to.max(1)), cutoff, half, history: Vec::new(), at: 0.0 }
    }

    pub fn push(&mut self, input: &[f32]) -> Vec<f32> {
        self.history.extend(input.iter().map(|&v| if v.is_finite() { v } else { 0.0 }));
        let mut out = Vec::new();
        while self.at + self.half < self.history.len() as f64 {
            let first = (self.at - self.half).ceil().max(0.0) as usize;
            let last = (self.at + self.half).floor() as usize;
            let mut sum = 0.0;
            for (k, &v) in self.history.iter().enumerate().take(last + 1).skip(first) {
                let x = k as f64 - self.at;
                let a = std::f64::consts::TAU * self.cutoff * x;
                let sinc = if a.abs() < 1e-9 { 1.0 } else { a.sin() / a };
                let window = 0.5 + 0.5 * (std::f64::consts::PI * x / self.half).cos();
                sum += f64::from(v) * 2.0 * self.cutoff * sinc * window;
            }
            out.push(sum as f32);
            self.at += self.step;
        }
        let used = ((self.at - self.half).floor().max(0.0) as usize).min(self.history.len());
        self.history.drain(..used);
        self.at -= used as f64;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// DSP-01
    #[test]
    fn known_tones_peak_within_one_bin() {
        for rate in [8_000u32, 12_000, 48_000] {
            for size in [1024usize, 2048, 4096] {
                for hz in [350.0f32, 700.0, 1500.0, 2711.0] {
                    let s: Vec<f32> = (0..size)
                        .map(|i| 0.5 * (std::f32::consts::TAU * hz * i as f32 / rate as f32).sin())
                        .collect();
                    let spec = SpectrumAnalyzer::new(size).dbfs_ending_at(&s, size);
                    let bin = rate as f32 / size as f32;
                    let m = measure(&spec, bin, hz, 100.0).unwrap();
                    assert!((m.peak_hz - hz).abs() <= bin, "{rate} {size} {hz}: {}", m.peak_hz);
                    assert!((m.peak_dbfs - -6.02).abs() < 1.6, "level {}", m.peak_dbfs);
                }
            }
        }
    }
}

#[cfg(test)]
mod linear_tests {
    use super::Linear;

    #[test]
    fn block_boundaries_do_not_change_the_output() {
        let input: Vec<f32> = (0..441).map(|i| (i as f32 * 0.05).sin()).collect();
        let whole = Linear::new(44_100, 48_000).push(&input);
        let mut pieces = Linear::new(44_100, 48_000);
        let joined: Vec<f32> = input.chunks(13).flat_map(|c| pieces.push(c)).collect();
        assert_eq!(whole, joined);
        assert!((whole.len() as i64 - 480).abs() <= 1);
    }
}
