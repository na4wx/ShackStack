//! GFSK audio for FT8/FT4 symbols (Franke, Somerville, Taylor, QEX 2020).

use std::f64::consts::{LN_2, PI, TAU};

/// Error function, Abramowitz and Stegun 7.1.26 (|error| < 1.5e-7).
fn erf(x: f64) -> f64 {
    let t = 1.0 / (1.0 + 0.327_591_1 * x.abs());
    let poly = t
        * (0.254_829_592
            + t * (-0.284_496_736 + t * (1.421_413_741 + t * (-1.453_152_027 + t * 1.061_405_429))));
    (1.0 - poly * (-x * x).exp()).copysign(x)
}

/// Response to one symbol, three symbols long.
fn pulse(t: f64, bt: f64) -> f64 {
    let k = PI * (2.0 / LN_2).sqrt() * bt;
    0.5 * (erf(k * (t + 0.5)) - erf(k * (t - 0.5)))
}

/// Phase of the transmission at each sample, and samples per symbol.
fn phases(tones: &[u8], ft4: bool, base_hz: f64, rate: u32) -> (Vec<f64>, usize) {
    let (period, bt) = if ft4 { (0.048, 1.0) } else { (0.16, 2.0) };
    let per = (period * f64::from(rate)).round() as usize;
    let count = tones.len();
    let mut deviation = vec![0.0f64; (count + 2) * per];
    let shape: Vec<f64> = (0..3 * per).map(|i| pulse(i as f64 / per as f64 - 1.5, bt)).collect();
    // The first and last symbols are extended so the edges do not sag towards zero.
    for i in 0..count + 2 {
        let tone = f64::from(tones[i.saturating_sub(1).min(count - 1)]);
        for (j, p) in shape.iter().enumerate() {
            let at = (i * per + j).checked_sub(per);
            if let Some(slot) = at.and_then(|a| deviation.get_mut(a)) {
                *slot += tone * p;
            }
        }
    }
    let mut phase = 0.0f64;
    let phases = (0..count * per).map(|i| {
        let hz = base_hz + deviation[i + per] / period;
        phase = (phase + TAU * hz / f64::from(rate)) % TAU;
        phase
    });
    (phases.collect(), per)
}

/// Cosine and sine of a unit-amplitude transmission, for subtracting one that was received.
pub(crate) fn quadrature(tones: &[u8], ft4: bool, base_hz: f64, rate: u32) -> (Vec<f32>, Vec<f32>) {
    let (phases, _) = phases(tones, ft4, base_hz, rate);
    phases.iter().map(|p| (p.cos() as f32, p.sin() as f32)).unzip()
}

/// `base_hz` is the lowest tone. Output peaks at 0.5 (-6 dBFS) with cosine ramps.
pub fn synthesize(tones: &[u8], ft4: bool, base_hz: f64, rate: u32) -> Vec<f32> {
    let (phases, per) = phases(tones, ft4, base_hz, rate);
    let ramp_fraction = if ft4 { 1.0 } else { 0.125 };
    let ramp = ((per as f64 * ramp_fraction) as usize).max(1);
    let total = phases.len();
    phases
        .iter()
        .enumerate()
        .map(|(i, phase)| {
            let edge = (i.min(total - 1 - i) as f64 / ramp as f64).min(1.0);
            (0.5 * (0.5 - 0.5 * (PI * edge).cos()) * phase.sin()) as f32
        })
        .collect()
}
