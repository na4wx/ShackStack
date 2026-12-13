//! 300 baud HF packet: FSK with 200 Hz shift (1600/1800 Hz by default) on SSB.

use crate::hdlc::{self, Deframer};
use std::f64::consts::TAU;

pub(crate) const BAUD: f64 = 300.0;
pub(crate) const SHIFT: f64 = 200.0;
/// Audio centre used when none is chosen.
pub const HF_CENTRE: f64 = 1700.0;
/// Mistuning covered by parallel decoders, in Hz either side.
const OFFSETS: [f64; 7] = [0.0, -30.0, 30.0, -60.0, 60.0, -90.0, 90.0];

pub fn synthesize_300(body: &[u8], rate: u32, centre: f64) -> Vec<f32> {
    let per = f64::from(rate) / BAUD;
    let mut out = Vec::new();
    let (mut phase, mut mark) = (0.0f64, true);
    for (n, bit) in hdlc::bits(body, 24).iter().enumerate() {
        if *bit == 0 {
            mark = !mark; // NRZI
        }
        // Mark is the lower tone.
        let hz = if mark { centre - SHIFT / 2.0 } else { centre + SHIFT / 2.0 };
        while (out.len() as f64) < (n + 1) as f64 * per {
            phase = (phase + TAU * hz / f64::from(rate)) % TAU;
            out.push((0.5 * phase.sin()) as f32);
        }
    }
    out
}

pub(crate) fn lowpass(rate: f64, cutoff: f64, taps: usize) -> Vec<f64> {
    let mid = (taps - 1) as f64 / 2.0;
    let mut h: Vec<f64> = (0..taps)
        .map(|k| {
            let t = k as f64 - mid;
            let x = TAU * cutoff / rate * t;
            let sinc = if t == 0.0 { 1.0 } else { x.sin() / x };
            sinc * (0.54 - 0.46 * (TAU * k as f64 / (taps - 1) as f64).cos())
        })
        .collect();
    let sum: f64 = h.iter().sum();
    h.iter_mut().for_each(|v| *v /= sum);
    h
}

/// One discriminator tuned to one centre frequency.
struct Branch {
    step: f64,
    phase: f64,
    baseband: Vec<(f64, f64)>,
    at: usize,
    previous: (f64, f64),
    smooth: Vec<f64>,
    smooth_at: usize,
    sum: f64,
    clock: f64,
    level: bool,
    last_sampled: bool,
    deframer: Deframer,
}

impl Branch {
    fn push(&mut self, sample: f64, taps: &[f64], rate: f64) -> Option<Vec<u8>> {
        self.phase = (self.phase + self.step) % TAU;
        self.baseband[self.at] = (sample * self.phase.cos(), -sample * self.phase.sin());
        self.at = (self.at + 1) % self.baseband.len();
        let (older, newer) = self.baseband.split_at(self.at);
        let (i, q) =
            newer.iter().chain(older).zip(taps).fold((0.0, 0.0), |a, (z, h)| (a.0 + z.0 * h, a.1 + z.1 * h));
        let (pi, pq) = std::mem::replace(&mut self.previous, (i, q));
        let frequency = (q * pi - i * pq).atan2(i * pi + q * pq);
        self.sum += frequency - self.smooth[self.smooth_at];
        self.smooth[self.smooth_at] = frequency;
        self.smooth_at = (self.smooth_at + 1) % self.smooth.len();
        let level = self.sum < 0.0;
        self.clock += BAUD / rate;
        if level != self.level {
            self.clock -= (self.clock - 0.5) * 0.2;
            self.level = level;
        }
        if self.clock < 1.0 {
            return None;
        }
        self.clock -= 1.0;
        let bit = u8::from(level == self.last_sampled);
        self.last_sampled = level;
        self.deframer.bit(bit)
    }
}

/// Demodulates 300 baud packet around a centre frequency.
pub struct HfDemodulator {
    rate: f64,
    taps: Vec<f64>,
    branches: Vec<Branch>,
    n: u64,
    /// Last frame reported, and when, so parallel decoders report it once.
    last: (Vec<u8>, u64),
}

impl HfDemodulator {
    pub fn new(rate: u32, centre: f64) -> Self {
        let rate = f64::from(rate);
        let taps = lowpass(rate, 220.0, (rate / BAUD * 2.0).round() as usize | 1);
        let branches = OFFSETS
            .iter()
            .map(|offset| Branch {
                step: TAU * (centre + offset) / rate,
                phase: 0.0,
                baseband: vec![(0.0, 0.0); taps.len()],
                at: 0,
                previous: (0.0, 0.0),
                smooth: vec![0.0; ((rate / BAUD * 0.6).round() as usize).max(1)],
                smooth_at: 0,
                sum: 0.0,
                clock: 0.0,
                level: true,
                last_sampled: true,
                deframer: Deframer::default(),
            })
            .collect();
        Self { rate, taps, branches, n: 0, last: (Vec::new(), 0) }
    }

    /// Returns a frame body (check sequence verified and removed).
    pub fn push(&mut self, sample: f32) -> Option<Vec<u8>> {
        self.n += 1;
        let mut found = None;
        for branch in &mut self.branches {
            if let Some(body) = branch.push(f64::from(sample), &self.taps, self.rate) {
                found = Some(body);
            }
        }
        let body = found?;
        let recent = self.n - self.last.1 < (self.rate * 0.25) as u64;
        if recent && self.last.0 == body {
            return None;
        }
        self.last = (body.clone(), self.n);
        Some(body)
    }
}
