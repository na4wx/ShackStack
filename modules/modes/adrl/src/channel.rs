//! Whether anyone else is using the frequency. No one test is enough: a
//! radio's automatic gain makes a steady signal as loud as the noise it
//! replaces. So a signal is anything that stands out of its neighbourhood in
//! the spectrum, is louder than the channel usually is, or lifts the S-meter.

use rustfft::{num_complex::Complex32 as C, Fft, FftPlanner};
use std::collections::VecDeque;
use std::sync::Arc;

const WINDOW: usize = 1024;
/// Spectra averaged into one look, about half a second.
const LOOK: usize = 6;
/// Spectrum bins in one band, and the bands looked at (375 to 2800 Hz).
const BAND: usize = 8;
const BANDS: std::ops::Range<usize> = 4..30;
/// How far either side a band is compared, and by how much it must stand out.
const NEAR: usize = 8;
const STANDS_OUT: f32 = 4.0;
/// Louder than usual by this much power (8 dB).
const LOUDER: f32 = 6.3;
/// Two S-units on the meter's scale of 0 to 255.
const LIFTED: u8 = 28;
/// What is usual is the quietest tenth of the last ten minutes, so that a long
/// transmission is not taken for noise.
const KEPT: usize = 1200;
/// Someone pausing for breath has not finished.
const HOLD_S: f64 = 3.0;

pub struct Channel {
    fft: Arc<dyn Fft<f32>>,
    samples: Vec<f32>,
    bands: [f32; 32],
    power: f32,
    looks: usize,
    levels: VecDeque<f32>,
    meters: VecDeque<u8>,
    lifted: u32,
    until: f64,
}

fn quietest_tenth<T: Copy + PartialOrd>(values: &VecDeque<T>) -> Option<T> {
    let mut sorted: Vec<T> = values.iter().copied().collect();
    let at = sorted.len() / 10;
    (!sorted.is_empty()).then(|| {
        *sorted.select_nth_unstable_by(at, |a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)).1
    })
}

impl Default for Channel {
    fn default() -> Self {
        Self {
            fft: FftPlanner::new().plan_fft_forward(WINDOW),
            samples: Vec::new(),
            bands: [0.0; 32],
            power: 0.0,
            looks: 0,
            levels: VecDeque::new(),
            meters: VecDeque::new(),
            lifted: 0,
            until: f64::MIN,
        }
    }
}

impl Channel {
    /// The power usually heard here; `None` before the first look.
    pub fn usual(&self) -> Option<f32> {
        quietest_tenth(&self.levels)
    }

    pub fn in_use(&self, now: f64) -> bool {
        now < self.until
    }

    /// What was heard was one of the net's own transmissions.
    pub fn was_ours(&mut self) {
        self.until = f64::MIN;
        self.start_over();
    }

    fn start_over(&mut self) {
        self.samples.clear();
        (self.bands, self.power, self.looks, self.lifted) = ([0.0; 32], 0.0, 0, 0);
    }

    /// Takes audio at [`SAMPLE_RATE`] and the S-meter, when the radio gives it.
    pub fn feed(&mut self, now: f64, audio: &[f32], meter: Option<u8>) {
        self.samples.extend_from_slice(audio);
        while self.samples.len() >= WINDOW {
            let mut block: Vec<C> = self
                .samples
                .drain(..WINDOW)
                .enumerate()
                .map(|(i, v)| {
                    let turn = std::f32::consts::TAU * i as f32 / WINDOW as f32;
                    C::new(v * (0.5 - 0.5 * turn.cos()), 0.0)
                })
                .collect();
            self.fft.process(&mut block);
            for (band, bins) in self.bands.iter_mut().zip(block.chunks(BAND)) {
                let power = bins.iter().map(|v| v.norm_sqr()).sum::<f32>();
                *band += power;
                self.power += power;
            }
            self.looks += 1;
            if self.looks == LOOK {
                self.look(now, meter);
            }
        }
    }

    fn look(&mut self, now: f64, meter: Option<u8>) {
        let bands = &self.bands[BANDS];
        let stands_out = bands.iter().enumerate().any(|(i, &power)| {
            let mut near = bands[i.saturating_sub(NEAR)..(i + NEAR + 1).min(bands.len())].to_vec();
            let middle = near.len() / 2;
            let usual = *near.select_nth_unstable_by(middle, f32::total_cmp).1;
            power > usual.max(1e-6) * STANDS_OUT
        });
        let louder = self.usual().is_some_and(|usual| self.power > usual.max(1e-5) * LOUDER);
        // The meter is read a little behind the sound, so once is not enough.
        let lifted = meter
            .zip(quietest_tenth(&self.meters))
            .is_some_and(|(now, usual)| now > usual.saturating_add(LIFTED));
        let lifted_for = if lifted { self.lifted + 1 } else { 0 };
        if stands_out || louder || lifted_for >= 2 {
            self.until = now + HOLD_S;
        }
        self.levels.push_back(self.power);
        if self.levels.len() > KEPT {
            self.levels.pop_front();
        }
        self.meters.extend(meter);
        if self.meters.len() > KEPT {
            self.meters.pop_front();
        }
        (self.bands, self.power, self.looks, self.lifted) = ([0.0; 32], 0.0, 0, lifted_for);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fec::Sequence;
    use crate::modem::SAMPLE_RATE;

    const RATE: f64 = SAMPLE_RATE as f64;

    /// Seconds out of `length`, after 60 of noise, in which the channel was
    /// seen as used. `signal` is a sample at a time from its start.
    fn used(length: f64, gain: f32, mut signal: impl FnMut(f64) -> f32) -> f64 {
        let mut channel = Channel::default();
        let mut random = Sequence::new(3);
        let mut seconds = 0.0;
        for step in 0..((60.0 + length) * 50.0) as usize {
            let now = step as f64 / 50.0;
            let on = now >= 60.0;
            let block: Vec<f32> = (0..240)
                .map(|k| {
                    let noise = (0..4).map(|_| random.word() as f32 / 4.3e9 - 0.5).sum::<f32>() * 0.02;
                    let t = now - 60.0 + k as f64 / RATE;
                    if on {
                        (noise + signal(t)) * gain
                    } else {
                        noise
                    }
                })
                .collect();
            channel.feed(now, &block, None);
            seconds += if on && channel.in_use(now) { 0.02 } else { 0.0 };
        }
        seconds
    }

    fn tone(hz: f64, t: f64) -> f32 {
        (std::f64::consts::TAU * (hz * t).fract()).sin() as f32
    }

    #[test]
    fn noise_is_not_a_signal() {
        assert_eq!(used(900.0, 1.0, |_| 0.0), 0.0);
        // Nor when the radio turns its gain down.
        assert_eq!(used(300.0, 0.3, |_| 0.0), 0.0);
    }

    #[test]
    fn other_signals_are_noticed_for_as_long_as_they_last() {
        // The gain keeps every one of them as loud as the noise was.
        let rtty =
            |t: f64| 0.03 * tone(if ((t * 45.45) as u64 * 7).is_multiple_of(3) { 2125.0 } else { 2295.0 }, t);
        assert!(used(240.0, 0.6, rtty) > 238.0, "RTTY");
        assert!(used(240.0, 0.9, |t| 0.008 * tone(1500.0, t)) > 238.0, "a weak carrier");
        let morse = |t: f64| if (t * 8.0) as u64 % 5 < 3 { 0.03 * tone(700.0, t) } else { 0.0 };
        assert!(used(120.0, 0.7, morse) > 118.0, "Morse");
        // Speech: a buzz with changing resonances and pauses.
        let voice = |t: f64| {
            let peak = 500.0 + 300.0 * (t * 2.1).sin();
            let on = (t * 0.7).fract() < 0.7;
            let part = |n: u32| {
                let hz = 120.0 * f64::from(n);
                tone(hz, t) * (-((hz - peak) / 200.0).powi(2)).exp() as f32
            };
            if on {
                0.03 * (3..15).map(part).sum::<f32>()
            } else {
                0.0
            }
        };
        assert!(used(120.0, 0.7, voice) > 110.0, "voice");
    }

    #[test]
    fn a_signal_like_noise_is_noticed_by_level_or_meter() {
        let mut random = Sequence::new(8);
        assert!(used(240.0, 1.0, |_| (random.word() as f32 / 4.3e9 - 0.5) * 0.12) > 238.0);
        // Held to the same loudness by the radio's gain, only the meter shows it.
        let mut channel = Channel::default();
        for step in 0..6000 {
            let now = f64::from(step) / 50.0;
            let block: Vec<f32> = (0..240).map(|_| (random.word() as f32 / 4.3e9 - 0.5) * 0.05).collect();
            channel.feed(now, &block, Some(if now < 20.0 { 40 } else { 120 }));
            assert_eq!(channel.in_use(now), now > 21.1 || (now > 20.4 && channel.in_use(now)), "{now}");
        }
    }
}
