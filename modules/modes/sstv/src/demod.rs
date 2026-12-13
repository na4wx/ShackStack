//! FM demodulator: mix the audio down from 1900 Hz, low-pass, and take the phase
//! step between successive samples.

use crate::modes::CENTRE_HZ;
use std::f64::consts::{PI, TAU};

const CUTOFF_HZ: f64 = 1000.0;

pub struct Demodulator {
    rate: f64,
    decimation: usize,
    taps: Vec<f32>,
    history: Vec<(f32, f32)>,
    at: usize,
    count: usize,
    phase: f64,
    previous: (f32, f32),
}

impl Demodulator {
    pub fn new(sample_rate: u32) -> Self {
        let rate = f64::from(sample_rate.max(1));
        let n = (3.3 * rate / CUTOFF_HZ) as usize | 1;
        let middle = (n / 2) as f64;
        let mut taps: Vec<f64> = (0..n)
            .map(|i| {
                let t = i as f64 - middle;
                let x = 2.0 * CUTOFF_HZ / rate * t;
                let sinc = if t == 0.0 { 1.0 } else { (PI * x).sin() / (PI * x) };
                sinc * (0.54 - 0.46 * (TAU * i as f64 / (n - 1).max(1) as f64).cos())
            })
            .collect();
        let gain: f64 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= gain);
        Self {
            rate,
            decimation: (sample_rate / 12_000).max(1) as usize,
            taps: taps.into_iter().map(|t| t as f32).collect(),
            history: vec![(0.0, 0.0); n],
            at: 0,
            count: 0,
            phase: 0.0,
            previous: (0.0, 0.0),
        }
    }

    /// Frequency samples per second.
    pub fn output_rate(&self) -> f64 {
        self.rate / self.decimation as f64
    }

    /// Input samples of delay through the filter.
    pub fn delay(&self) -> usize {
        self.taps.len()
    }

    /// Appends the instantaneous frequency in hertz.
    pub fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        let n = self.taps.len();
        for &sample in samples {
            let sample = if sample.is_finite() { sample } else { 0.0 };
            self.phase = (self.phase + TAU * CENTRE_HZ / self.rate) % TAU;
            let (sin, cos) = self.phase.sin_cos();
            self.history[self.at] = (sample * cos as f32, -sample * sin as f32);
            self.at = (self.at + 1) % n;
            self.count += 1;
            if self.count < self.decimation {
                continue;
            }
            self.count = 0;
            let (newer, older) = self.history.split_at(self.at);
            let (mut i, mut q) = (0.0f32, 0.0f32);
            for (tap, value) in self.taps.iter().zip(older.iter().chain(newer)) {
                i += tap * value.0;
                q += tap * value.1;
            }
            let (pi, pq) = self.previous;
            self.previous = (i, q);
            let step = f64::from(q * pi - i * pq).atan2(f64::from(i * pi + q * pq));
            let hz = CENTRE_HZ + step * self.output_rate() / TAU;
            out.push(hz.clamp(1000.0, 2500.0) as f32);
        }
    }
}
