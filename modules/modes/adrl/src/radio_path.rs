//! A simulated radio path, for tests and measurements: noise, a two-path
//! fading channel, tuning and sample clock errors, and the audio filter of a
//! radio. Never used on the air.

use crate::fec::Sequence;
use crate::modem::SAMPLE_RATE;
use rustfft::{num_complex::Complex32 as C, FftPlanner};

#[derive(Debug, Clone, Copy)]
pub struct Path {
    /// Signal to noise ratio in 3 kHz of bandwidth, while the signal is on.
    pub snr_db: f32,
    /// Delay of the second path; 0 for a single path without fading.
    pub delay_ms: f32,
    /// How fast the paths fade.
    pub doppler_hz: f32,
    pub offset_hz: f32,
    pub clock_ppm: f32,
    /// Audio that gets through the radios.
    pub passband_hz: (f32, f32),
}

impl Path {
    pub fn clean(snr_db: f32) -> Self {
        Self {
            snr_db,
            delay_ms: 0.0,
            doppler_hz: 0.0,
            offset_hz: 0.0,
            clock_ppm: 0.0,
            passband_hz: (200.0, 3200.0),
        }
    }
    /// The usual "good" and "poor" HF test channels (ITU-R F.1487).
    pub fn hf_good(snr_db: f32) -> Self {
        Self { delay_ms: 0.5, doppler_hz: 0.1, offset_hz: 17.0, clock_ppm: 20.0, ..Self::clean(snr_db) }
    }
    pub fn hf_poor(snr_db: f32) -> Self {
        Self { delay_ms: 2.0, doppler_hz: 1.0, offset_hz: -40.0, clock_ppm: -30.0, ..Self::clean(snr_db) }
    }
}

fn gaussian(random: &mut Sequence) -> f32 {
    let unit = |r: &mut Sequence| (r.word() as f64 + 1.0) as f32 / 4_294_967_300.0;
    let (a, b) = (unit(random), unit(random));
    (-2.0 * a.max(1e-12).ln()).sqrt() * (std::f32::consts::TAU * b).cos()
}

/// The analytic signal, band limited to `passband`, by way of the spectrum.
fn analytic(samples: &[f32], passband: (f32, f32)) -> Vec<C> {
    let n = samples.len().next_power_of_two();
    let mut planner = FftPlanner::new();
    let mut spectrum: Vec<C> = samples.iter().map(|&v| C::new(v, 0.0)).collect();
    spectrum.resize(n, C::default());
    planner.plan_fft_forward(n).process(&mut spectrum);
    for (i, v) in spectrum.iter_mut().enumerate() {
        let hz = i as f32 * SAMPLE_RATE as f32 / n as f32;
        *v *= if hz >= passband.0 && hz <= passband.1 { 2.0 / n as f32 } else { 0.0 };
    }
    planner.plan_fft_inverse(n).process(&mut spectrum);
    spectrum.truncate(samples.len());
    spectrum
}

/// A slowly wandering complex gain of average power one.
struct Fade(Vec<(f32, f32)>);

impl Fade {
    fn new(doppler_hz: f32, random: &mut Sequence) -> Self {
        Self(
            (0..16)
                .map(|_| {
                    let phase = gaussian(random) * 10.0;
                    (gaussian(random) * doppler_hz / 2.0, phase)
                })
                .collect(),
        )
    }
    fn at(&self, seconds: f32) -> C {
        let sum: C =
            self.0.iter().map(|&(hz, p)| C::from_polar(1.0, std::f32::consts::TAU * hz * seconds + p)).sum();
        sum / (self.0.len() as f32).sqrt()
    }
}

/// What a receiver hears of `sent`, with half a second of noise either side.
pub fn carry(sent: &[f32], path: &Path, seed: u32) -> Vec<f32> {
    let mut random = Sequence::new(seed.wrapping_mul(2_654_435_761));
    for _ in 0..16 {
        random.word();
    }
    let pad = SAMPLE_RATE as usize / 2;
    let mut padded = vec![0.0; pad];
    padded.extend_from_slice(sent);
    padded.extend(std::iter::repeat_n(0.0, pad));
    let clean = analytic(&padded, path.passband_hz);
    let rms = (sent.iter().map(|v| v * v).sum::<f32>() / sent.len().max(1) as f32).sqrt();
    let delay = (path.delay_ms / 1000.0 * SAMPLE_RATE as f32).round() as usize;
    let faded: Vec<f32> = {
        let paths = (path.delay_ms > 0.0)
            .then(|| (Fade::new(path.doppler_hz, &mut random), Fade::new(path.doppler_hz, &mut random)));
        (0..clean.len())
            .map(|i| {
                let t = i as f32 / SAMPLE_RATE as f32;
                let v = match &paths {
                    Some((a, b)) => {
                        let late = if i >= delay { clean[i - delay] } else { C::default() };
                        (clean[i] * a.at(t) + late * b.at(t)) / 2f32.sqrt()
                    }
                    None => clean[i],
                };
                (v * C::from_polar(1.0, std::f32::consts::TAU * path.offset_hz * t)).re
            })
            .collect()
    };
    // The receiving sound card's clock runs a little fast or slow.
    let step = 1.0 + f64::from(path.clock_ppm) * 1e-6;
    let count = (faded.len() as f64 / step) as usize - 1;
    // Noise across the whole audio band, so that 3 kHz of it gives the ratio asked for.
    let noise = rms * 10f32.powf(-path.snr_db / 20.0) * (SAMPLE_RATE as f32 / 2.0 / 3000.0).sqrt();
    (0..count)
        .map(|i| {
            let at = i as f64 * step;
            let (k, f) = (at as usize, (at.fract()) as f32);
            faded[k] * (1.0 - f) + faded[k + 1] * f + gaussian(&mut random) * noise
        })
        .collect()
}
