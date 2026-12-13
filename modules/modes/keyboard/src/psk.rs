//! BPSK31 and BPSK63: mix to baseband, integrate over a symbol, recover timing
//! from the envelope dips at phase reversals, detect differentially.

use crate::varicode;
use shackstack_domain::module::*;
use std::f64::consts::{PI, TAU};

const SUBSTEPS: usize = 16;

pub fn synthesize(text: &str, hz: f64, baud: f64, rate: u32) -> Option<Vec<f32>> {
    // Preamble of reversals, the characters, then an unmodulated tail.
    let mut bits = vec![0u8; 32];
    for c in text.chars() {
        bits.extend(varicode::encode(c)?.bytes().map(|b| b - b'0'));
        bits.extend([0, 0]);
    }
    bits.extend([1; 24]);
    let per = f64::from(rate) / baud;
    let total = (bits.len() as f64 * per) as usize;
    let mut levels = Vec::with_capacity(bits.len() + 1);
    let mut level = 1.0f64;
    levels.push(level);
    for b in bits {
        if b == 0 {
            level = -level;
        }
        levels.push(level);
    }
    Some(
        (0..total)
            .map(|i| {
                let position = i as f64 / per;
                let k = (position as usize).min(levels.len() - 2);
                // Raised-cosine transition between consecutive symbol levels.
                let w = 0.5 - 0.5 * (PI * (position - k as f64)).cos();
                let envelope = levels[k] * (1.0 - w) + levels[k + 1] * w;
                (0.5 * envelope * (TAU * hz * i as f64 / f64::from(rate)).cos()) as f32
            })
            .collect(),
    )
}

pub struct PskSession {
    rate: f64,
    baud: f64,
    hz: f64,
    /// AFC correction added to `hz`.
    correction: f64,
    squelch: f64,
    sink: Sink,
    n: u64,
    phase: f64,
    /// Mixed samples of the current sub-step.
    acc: (f64, f64),
    acc_n: usize,
    /// Samples since the last sub-step was due; keeps fractions so the clock holds.
    elapsed: f64,
    /// Last symbol's worth of sub-steps.
    window: Vec<(f64, f64)>,
    step: usize,
    energy: [f64; SUBSTEPS],
    sample_at: usize,
    previous: (f64, f64),
    quality: f64,
    code: String,
    zeros: u32,
}

impl PskSession {
    pub fn new(config: &SessionConfig, baud: f64, sink: Sink) -> Self {
        Self {
            rate: f64::from(config.sample_rate),
            baud,
            hz: config.analysis_hz,
            correction: 0.0,
            squelch: config.setting("squelch", 0.5),
            sink,
            n: 0,
            phase: 0.0,
            acc: (0.0, 0.0),
            acc_n: 0,
            elapsed: 0.0,
            window: vec![(0.0, 0.0); SUBSTEPS],
            step: 0,
            energy: [0.0; SUBSTEPS],
            sample_at: 0,
            previous: (0.0, 0.0),
            quality: 0.0,
            code: String::new(),
            zeros: 0,
        }
    }

    fn symbol(&mut self, value: (f64, f64), at_s: f64) {
        let (i, q) = value;
        let (pi, pq) = self.previous;
        self.previous = value;
        let dot = (i * pi + q * pq, q * pi - i * pq);
        let size = dot.0.hypot(dot.1);
        if size < 1e-12 {
            return;
        }
        // Coherent BPSK puts the difference phase near 0 or 180 degrees.
        let double = 2.0 * dot.1.atan2(dot.0);
        self.quality = 0.9 * self.quality + 0.1 * double.cos();
        if self.quality > self.squelch {
            let error_hz = double.sin().atan2(double.cos()) / 2.0 / TAU * self.baud;
            self.correction = (self.correction + 0.05 * error_hz).clamp(-self.baud / 2.0, self.baud / 2.0);
        }
        let bit = u8::from(dot.0 > 0.0);
        if bit == 0 {
            self.zeros += 1;
            if self.zeros == 2 && !self.code.is_empty() {
                // The second zero ends the character; the first was held back.
                self.code.pop();
                if self.quality > self.squelch {
                    if let Some(c) = varicode::decode(&self.code).filter(|c| !c.is_control() || *c == '\n') {
                        self.sink.emit(at_s, Output::Text { text: c.to_string() });
                    }
                }
                self.code.clear();
            } else if self.zeros == 1 && !self.code.is_empty() {
                self.code.push('0');
            }
        } else {
            self.zeros = 0;
            if self.code.len() < 12 {
                self.code.push('1');
            }
        }
    }

    fn reset(&mut self) {
        self.window.fill((0.0, 0.0));
        self.energy = [0.0; SUBSTEPS];
        self.correction = 0.0;
        self.quality = 0.0;
        self.code.clear();
        self.zeros = 0;
    }
}

impl ModeSession for PskSession {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        let per_step = self.rate / self.baud / SUBSTEPS as f64;
        for (k, &s) in samples.iter().enumerate() {
            self.phase = (self.phase + TAU * (self.hz + self.correction) / self.rate) % TAU;
            self.acc.0 += f64::from(s) * self.phase.cos();
            self.acc.1 -= f64::from(s) * self.phase.sin();
            self.acc_n += 1;
            self.n += 1;
            self.elapsed += 1.0;
            if self.elapsed < per_step {
                continue;
            }
            self.elapsed -= per_step;
            self.window[self.step] = (self.acc.0 / self.acc_n as f64, self.acc.1 / self.acc_n as f64);
            (self.acc, self.acc_n) = ((0.0, 0.0), 0);
            // Matched filter: cosine-weighted sum over the last symbol.
            let (mut i, mut q) = (0.0, 0.0);
            for j in 0..SUBSTEPS {
                let v = self.window[(self.step + 1 + j) % SUBSTEPS];
                let w = (PI * (j as f64 + 0.5) / SUBSTEPS as f64).sin();
                i += v.0 * w;
                q += v.1 * w;
            }
            let power = i * i + q * q;
            self.energy[self.step] = 0.9 * self.energy[self.step] + 0.1 * power;
            if self.step == self.sample_at {
                self.symbol((i, q), start_s + k as f64 / self.rate);
            }
            self.step = (self.step + 1) % SUBSTEPS;
            if self.step == 0 {
                // The envelope is largest at symbol centres; track that position.
                let best =
                    (0..SUBSTEPS).max_by(|&a, &b| self.energy[a].total_cmp(&self.energy[b])).unwrap_or(0);
                if best != self.sample_at {
                    let forward = (best + SUBSTEPS - self.sample_at) % SUBSTEPS;
                    let move_by = if forward <= SUBSTEPS / 2 { 1 } else { SUBSTEPS - 1 };
                    self.sample_at = (self.sample_at + move_by) % SUBSTEPS;
                }
            }
        }
    }

    fn set_analysis_frequency(&mut self, hz: f64) {
        self.hz = hz;
        self.reset();
    }

    fn gap(&mut self) {
        self.reset();
    }
}
