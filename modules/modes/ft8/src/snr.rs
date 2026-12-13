//! SNR estimate in the conventional 2500 Hz reference bandwidth, measured from
//! the audio using the decoded symbols: power on the sent tone against the
//! surrounding noise floor. Accuracy is measured against reference lists in
//! tests/reference.rs.

use crate::Decode;
use rustfft::{num_complex::Complex32, FftPlanner};
use std::f64::consts::TAU;

/// Added after comparing with the reference decoder's figures (tests/reference.rs).
const CALIBRATION_DB: f64 = -0.6;

/// Power of `x` at `hz`, scaled so white noise of variance v gives v * len.
fn power(x: &[f32], hz: f64, rate: f64) -> f64 {
    let w = TAU * hz / rate;
    let coefficient = 2.0 * w.cos();
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for &s in x {
        let next = f64::from(s) + coefficient * a - b;
        b = a;
        a = next;
    }
    a * a + b * b - coefficient * a * b
}

/// Noise floor of one slot: symbol-length power spectra across the whole slot.
pub struct Floor {
    spectra: Vec<Vec<f32>>,
    bin_hz: f64,
}

impl Floor {
    pub fn new(audio: &[f32], rate: u32, ft4: bool) -> Self {
        let period = if ft4 { 0.048 } else { 0.16 };
        let per = (period * f64::from(rate)).round() as usize;
        let fft = FftPlanner::new().plan_fft_forward(per);
        let spectra = audio
            .chunks_exact(per)
            // Digital silence would read as a noiseless channel.
            .filter(|c| c.iter().any(|s| *s != 0.0))
            .map(|c| {
                let mut buf: Vec<Complex32> = c.iter().map(|&s| Complex32::new(s, 0.0)).collect();
                fft.process(&mut buf);
                buf[..per / 2].iter().map(|v| v.norm_sqr()).collect()
            })
            .collect();
        Self { spectra, bin_hz: 1.0 / period }
    }

    /// Mean noise power per bin near `hz`, from the lower quartile so signals do not count.
    fn at(&self, hz: f64) -> Option<f64> {
        let bins = self.spectra.first()?.len();
        let lo = (((hz - 600.0).max(200.0) / self.bin_hz) as usize).min(bins);
        let hi = (((hz + 650.0).min(3000.0) / self.bin_hz) as usize).min(bins);
        let mut values: Vec<f32> =
            self.spectra.iter().flat_map(|s| s[lo..hi.max(lo)].iter().copied()).collect();
        let k = values.len() * 25 / 100;
        if values.is_empty() {
            return None;
        }
        let (_, q25, _) = values.select_nth_unstable_by(k, f32::total_cmp);
        // Noise power is exponentially distributed: q25 = mean * ln(4/3).
        Some(f64::from(*q25) / (4.0f64 / 3.0).ln())
    }
}

pub fn estimate(audio: &[f32], rate: u32, ft4: bool, decode: &Decode, floor: &Floor) -> Option<f32> {
    let (period, analysis_delay) = if ft4 { (0.048, 0.048) } else { (0.16, 0.16) };
    let rate_hz = f64::from(rate);
    let per = (period * rate_hz).round() as usize;
    let spacing = 1.0 / period;
    let start = ((f64::from(decode.time_s) - analysis_delay) * rate_hz).round() as i64;
    let symbol = |i: usize, shift: i64| -> Option<&[f32]> {
        let from = usize::try_from(start + shift + (i * per) as i64).ok()?;
        audio.get(from..from + per)
    };

    // The search grid is coarse: refine time and frequency on the sent tones.
    let mut best = (f64::MIN, 0i64, 0.0f64);
    for shift_step in -2i64..=2 {
        for hz_step in -2i64..=2 {
            let shift = shift_step * per as i64 / 8;
            let df = hz_step as f64 * spacing / 4.0;
            let total: f64 = decode
                .tones
                .iter()
                .enumerate()
                .filter_map(|(i, &t)| {
                    Some(power(
                        symbol(i, shift)?,
                        f64::from(decode.freq_hz) + df + f64::from(t) * spacing,
                        rate_hz,
                    ))
                })
                .sum();
            if total > best.0 {
                best = (total, shift, df);
            }
        }
    }

    let (mut signal, mut count) = (0.0, 0usize);
    for (i, &sent) in decode.tones.iter().enumerate() {
        let Some(x) = symbol(i, best.1) else { continue };
        signal += power(x, f64::from(decode.freq_hz) + best.2 + f64::from(sent) * spacing, rate_hz);
        count += 1;
    }
    if count < decode.tones.len() / 2 {
        return None;
    }
    let noise = floor.at(f64::from(decode.freq_hz))?;
    let excess = (signal / count as f64 - noise).max(noise * 0.01);
    let snr = 10.0 * (excess / (noise * 2500.0 / spacing)).log10() + CALIBRATION_DB;
    Some(snr.clamp(-30.0, 40.0) as f32)
}
