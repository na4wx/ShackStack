//! 9600 baud G3RUH packet: scrambled baseband FSK. It needs flat FM data audio
//! (the discriminator output and the direct modulator input), sampled at
//! 38400 Hz or more. Ordinary microphone and speaker audio will not carry it.

use crate::hdlc::{self, Deframer};
use crate::hf::lowpass;

pub(crate) const BAUD: f64 = 9600.0;
/// Lowest sample rate the modem accepts.
pub const G3RUH_MIN_RATE: u32 = 38_400;

/// The G3RUH self-synchronising scrambler, 1 + x^12 + x^17.
#[derive(Default)]
pub(crate) struct Scrambler(u32);

impl Scrambler {
    fn taps(&self) -> u8 {
        ((self.0 >> 11 ^ self.0 >> 16) & 1) as u8
    }

    pub(crate) fn scramble(&mut self, bit: u8) -> u8 {
        let out = bit ^ self.taps();
        self.0 = self.0 << 1 | u32::from(out);
        out
    }

    pub(crate) fn descramble(&mut self, bit: u8) -> u8 {
        let out = bit ^ self.taps();
        self.0 = self.0 << 1 | u32::from(bit);
        out
    }
}

/// `rate` must be at least [`G3RUH_MIN_RATE`].
pub fn synthesize_9600(body: &[u8], rate: u32) -> Vec<f32> {
    let per = f64::from(rate) / BAUD;
    let mut scrambler = Scrambler::default();
    let mut level = 0u8;
    let mut square = Vec::new();
    // 0.3 s of flags lets the transmitter settle and the descrambler fill.
    for (n, bit) in hdlc::bits(body, 360).iter().enumerate() {
        if *bit == 0 {
            level ^= 1; // NRZI, then scrambling
        }
        let value = if scrambler.scramble(level) == 1 { 0.4 } else { -0.4 };
        while (square.len() as f64) < (n + 1) as f64 * per {
            square.push(value);
        }
    }
    let taps = lowpass(f64::from(rate), 5500.0, (per * 4.0).round() as usize | 1);
    let half = taps.len() / 2;
    (0..square.len() + half)
        .map(|n| {
            let sum: f64 = taps
                .iter()
                .enumerate()
                .filter_map(|(k, h)| (n + half).checked_sub(k).and_then(|i| square.get(i)).map(|v| h * v))
                .sum();
            sum as f32
        })
        .collect()
}

/// Demodulates 9600 baud G3RUH from discriminator audio of either polarity.
pub struct G3ruhDemodulator {
    rate: f64,
    taps: Vec<f64>,
    history: Vec<f64>,
    at: usize,
    mean: f64,
    previous: f64,
    clock: f64,
    descrambler: Scrambler,
    last: u8,
    deframer: Deframer,
}

impl G3ruhDemodulator {
    pub fn new(rate: u32) -> Self {
        let rate = f64::from(rate);
        let taps = lowpass(rate, 6000.0, (rate / BAUD * 2.0).round() as usize | 1);
        Self {
            rate,
            history: vec![0.0; taps.len()],
            taps,
            at: 0,
            mean: 0.0,
            previous: 0.0,
            clock: 0.0,
            descrambler: Scrambler::default(),
            last: 0,
            deframer: Deframer::default(),
        }
    }

    /// Returns a frame body (check sequence verified and removed).
    pub fn push(&mut self, sample: f32) -> Option<Vec<u8>> {
        self.history[self.at] = f64::from(sample);
        self.at = (self.at + 1) % self.history.len();
        let (older, newer) = self.history.split_at(self.at);
        let filtered: f64 = newer.iter().chain(older).zip(&self.taps).map(|(v, h)| v * h).sum();
        // Remove any DC offset left by a mistuned discriminator.
        self.mean += (filtered - self.mean) * BAUD / self.rate / 200.0;
        let value = filtered - self.mean;
        let previous = std::mem::replace(&mut self.previous, value);
        let step = BAUD / self.rate;
        self.clock += step;
        if (value > 0.0) != (previous > 0.0) {
            // Where between the two samples the crossing happened.
            let after = value / (value - previous);
            let crossing = self.clock - after * step;
            self.clock -= (crossing - 0.5) * 0.12;
        }
        if self.clock < 1.0 {
            return None;
        }
        self.clock -= 1.0;
        let level = self.descrambler.descramble(u8::from(value > 0.0));
        let bit = u8::from(level == self.last);
        self.last = level;
        self.deframer.bit(bit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrambler_has_the_g3ruh_taps_and_the_descrambler_synchronises() {
        // A single one comes back 12 and 17 bits later.
        let mut s = Scrambler::default();
        let out: Vec<u8> = (0..24).map(|i| s.scramble(u8::from(i == 0))).collect();
        assert_eq!((out[0], out[12], out[17]), (1, 1, 1));
        assert_eq!(out[1..12].iter().sum::<u8>(), 0);
        // Starting from the wrong state, it recovers after 17 bits.
        let mut tx = Scrambler(0x1_5A5A);
        let mut rx = Scrambler::default();
        for i in 0..200u32 {
            let bit = (i * 7 / 3 % 2) as u8;
            let got = rx.descramble(tx.scramble(bit));
            assert!(i < 17 || got == bit, "{i}");
        }
    }
}
