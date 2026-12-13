//! Kaiser-windowed FIR design, decimating FIR and a polyphase rate converter.

use rustfft::num_complex::Complex32;
use std::{
    f64::consts::{PI, TAU},
    ops::{Add, Mul},
};

const ATTENUATION_DB: f64 = 70.0;
const BETA: f64 = 0.1102 * (ATTENUATION_DB - 8.7);
const PHASES: usize = 256;

fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..40 {
        term *= (x / (2.0 * f64::from(k))).powi(2);
        sum += term;
    }
    sum
}

/// Low-pass impulse response at `t` samples from the centre, windowed to `half`.
fn kernel(t: f64, cutoff: f64, half: f64) -> f64 {
    let x = t / half;
    if x.abs() > 1.0 {
        return 0.0;
    }
    let a = TAU * cutoff * t;
    let sinc = if a.abs() < 1e-9 { 1.0 } else { a.sin() / a };
    2.0 * cutoff * sinc * bessel_i0(BETA * (1.0 - x * x).sqrt()) / bessel_i0(BETA)
}

/// Taps needed for a transition width given in cycles per sample.
fn length(transition: f64) -> usize {
    (((ATTENUATION_DB - 8.0) / (2.285 * TAU * transition)).ceil() as usize).max(8) | 1
}

/// Unity-DC-gain low-pass. `cutoff` and `transition` are in cycles per sample.
pub(crate) fn lowpass(cutoff: f64, transition: f64) -> Vec<f32> {
    let n = length(transition);
    let half = (n - 1) as f64 / 2.0;
    let taps: Vec<f64> = (0..n).map(|i| kernel(i as f64 - half, cutoff, half + 1.0)).collect();
    let sum: f64 = taps.iter().sum();
    taps.iter().map(|&t| (t / sum) as f32).collect()
}

/// Band-pass with complex taps: passes only `low..high` (hertz, either sign).
pub(crate) fn bandpass(rate: f64, low: f64, high: f64, transition_hz: f64) -> Vec<Complex32> {
    let centre = (low + high) / 2.0;
    let taps = lowpass((high - low) / 2.0 / rate, transition_hz / rate);
    let half = (taps.len() - 1) as f64 / 2.0;
    taps.iter()
        .enumerate()
        .map(|(i, &t)| {
            let a = PI * 2.0 * centre * (i as f64 - half) / rate;
            Complex32::new(a.cos() as f32, a.sin() as f32) * t
        })
        .collect()
}

/// Streaming FIR with optional integer decimation.
pub(crate) struct Fir<S, T> {
    /// Stored newest-last, so the taps are applied reversed (convolution).
    taps: Vec<T>,
    buf: Vec<S>,
    step: usize,
    /// Start of the next output window within `buf`.
    at: usize,
}

impl<S, T> Fir<S, T>
where
    S: Copy + Default + Add<Output = S> + Mul<T, Output = S>,
    T: Copy,
{
    pub fn new(mut taps: Vec<T>, step: usize) -> Self {
        taps.reverse();
        let buf = vec![S::default(); taps.len() - 1];
        Self { taps, buf, step, at: 0 }
    }

    pub fn push(&mut self, input: &[S], out: &mut Vec<S>) {
        self.buf.extend_from_slice(input);
        let n = self.taps.len();
        while self.at + n <= self.buf.len() {
            let window = &self.buf[self.at..self.at + n];
            out.push(window.iter().zip(&self.taps).fold(S::default(), |sum, (&s, &t)| sum + s * t));
            self.at += self.step;
        }
        let used = self.at.min(self.buf.len());
        self.buf.drain(..used);
        self.at -= used;
    }
}

/// Arbitrary-ratio polyphase rate converter. Equal rates pass through.
pub(crate) struct Resampler<S> {
    step: f64,
    half: usize,
    /// `PHASES + 1` rows of `2 * half` taps.
    table: Vec<f32>,
    buf: Vec<S>,
    at: f64,
}

impl<S> Resampler<S>
where
    S: Copy + Default + Add<Output = S> + Mul<f32, Output = S>,
{
    /// Flat to `pass_hz` and suppressing everything that would fold back below it.
    pub fn new(from: f64, to: f64, pass_hz: f64) -> Self {
        let low = from.min(to);
        let pass = pass_hz.min(0.45 * low);
        let stop = low - pass;
        let cutoff = (pass + stop) / 2.0 / from;
        let half = length((stop - pass) / from).div_ceil(2);
        let mut table = Vec::new();
        if from != to {
            for p in 0..=PHASES {
                let frac = p as f64 / PHASES as f64;
                let row: Vec<f64> = (0..2 * half)
                    .map(|j| kernel(j as f64 - (half - 1) as f64 - frac, cutoff, half as f64))
                    .collect();
                let sum: f64 = row.iter().sum();
                table.extend(row.iter().map(|&t| (t / sum) as f32));
            }
        }
        let buf = vec![S::default(); if table.is_empty() { 0 } else { half - 1 }];
        Self { step: from / to, half, table, buf, at: (half - 1) as f64 }
    }

    pub fn push(&mut self, input: &[S], out: &mut Vec<S>) {
        if self.table.is_empty() {
            out.extend_from_slice(input);
            return;
        }
        self.buf.extend_from_slice(input);
        let width = 2 * self.half;
        while (self.at as usize) + self.half < self.buf.len() {
            let i = self.at as usize;
            let phase = (self.at - i as f64) * PHASES as f64;
            let p = (phase as usize).min(PHASES - 1);
            let mix = (phase - p as f64) as f32;
            let window = &self.buf[i + 1 - self.half..=i + self.half];
            let (a, b) = self.table[p * width..(p + 2) * width].split_at(width);
            let mut sum = S::default();
            for ((&s, &a), &b) in window.iter().zip(a).zip(b) {
                sum = sum + s * (a + (b - a) * mix);
            }
            out.push(sum);
            self.at += self.step;
        }
        let used = (self.at as usize + 1).saturating_sub(self.half).min(self.buf.len());
        self.buf.drain(..used);
        self.at -= used as f64;
    }
}
