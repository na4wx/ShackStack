//! One wide IQ stream to many narrow demodulated receivers.

use crate::{
    filter::{bandpass, lowpass, Fir, Resampler},
    SdrError,
};
use rustfft::num_complex::{Complex32, Complex64};
use std::{f64::consts::TAU, time::Instant};

/// Audio sample rates a receiver can deliver.
pub const AUDIO_RATES: [u32; 2] = [12_000, 48_000];
const MAX_RECEIVERS: usize = 32;
/// Narrow FM deviation that produces full-scale audio.
const FM_FULL_SCALE_HZ: f32 = 5_000.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Demod {
    Usb,
    Lsb,
    /// A carrier at the tuned frequency is heard at `pitch_hz`.
    Cw {
        pitch_hz: f32,
    },
    Am,
    /// `deemphasis_us` of `None` gives flat (discriminator) audio, as packet
    /// and other data modes need. De-emphasis has unity gain at 1 kHz.
    Fm {
        deemphasis_us: Option<f32>,
    },
}

impl Demod {
    fn channel_rate(self) -> f64 {
        match self {
            Demod::Fm { .. } => 48_000.0,
            _ => 12_000.0,
        }
    }

    /// Default filter edges in hertz relative to the tuned frequency.
    pub fn default_passband(self) -> (f32, f32) {
        match self {
            Demod::Usb => (100.0, 3_000.0),
            Demod::Lsb => (-3_000.0, -100.0),
            Demod::Cw { .. } => (-250.0, 250.0),
            Demod::Am => (-4_500.0, 4_500.0),
            Demod::Fm { .. } => (-8_000.0, 8_000.0),
        }
    }

    fn transition_hz(self) -> f64 {
        match self {
            Demod::Usb | Demod::Lsb => 200.0,
            Demod::Cw { .. } => 150.0,
            Demod::Am => 800.0,
            Demod::Fm { .. } => 3_000.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ReceiverConfig {
    /// Tuned (suppressed or actual) carrier relative to the IQ centre.
    pub offset_hz: f64,
    pub demod: Demod,
    /// Filter edges relative to the tuned frequency; `None` uses the default.
    pub passband_hz: Option<(f32, f32)>,
    pub audio_rate: u32,
    /// Mute when the channel level is below this; `None` is always open.
    pub squelch_dbfs: Option<f32>,
    pub gain_db: f32,
}

impl ReceiverConfig {
    pub fn new(offset_hz: f64, demod: Demod) -> Self {
        Self { offset_hz, demod, passband_hz: None, audio_rate: 12_000, squelch_dbfs: None, gain_db: 0.0 }
    }

    pub fn passband(&self) -> (f32, f32) {
        self.passband_hz.unwrap_or_else(|| self.demod.default_passband())
    }

    fn check(&self, rate: f64) -> Result<(), SdrError> {
        let (low, high) = self.passband();
        let limit = (0.45 * self.demod.channel_rate()) as f32;
        if !AUDIO_RATES.contains(&self.audio_rate) {
            return Err(SdrError::Unsupported(format!("audio rate {} Hz", self.audio_rate)));
        }
        if !(low >= -limit && high <= limit && high - low >= 50.0) {
            return Err(SdrError::OutOfRange(format!("passband {low}..{high} Hz (limit ±{limit})")));
        }
        if let Demod::Cw { pitch_hz } = self.demod {
            if !(100.0..=3_000.0).contains(&pitch_hz) {
                return Err(SdrError::OutOfRange(format!("CW pitch {pitch_hz} Hz")));
            }
        }
        let (lo, hi) = (self.offset_hz + f64::from(low), self.offset_hz + f64::from(high));
        if !(lo >= -rate / 2.0 && hi <= rate / 2.0) {
            return Err(SdrError::OutOfRange(format!(
                "{:.0} Hz from center is outside the ±{:.0} Hz this source covers",
                self.offset_hz,
                rate / 2.0
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReceiverId(pub u32);

#[derive(Debug, Clone)]
pub struct ReceiverAudio {
    pub id: ReceiverId,
    pub rate: u32,
    /// Silence while the squelch is closed, so timing is preserved.
    pub samples: Vec<f32>,
    /// Mean channel power over this block; `None` if no samples came out.
    pub level_dbfs: Option<f32>,
    pub squelch_open: bool,
}

struct Oscillator {
    phase: Complex64,
    step: Complex64,
}

impl Oscillator {
    fn new(cycles_per_sample: f64) -> Self {
        let mut o = Self { phase: Complex64::new(1.0, 0.0), step: Complex64::default() };
        o.set(cycles_per_sample);
        o
    }

    fn set(&mut self, cycles_per_sample: f64) {
        self.step = Complex64::from_polar(1.0, TAU * cycles_per_sample);
    }

    fn next(&mut self) -> Complex32 {
        let now = Complex32::new(self.phase.re as f32, self.phase.im as f32);
        self.phase *= self.step;
        self.phase /= self.phase.norm();
        now
    }

    fn mix(&mut self, samples: &mut [Complex32]) {
        for chunk in samples.chunks_mut(1024) {
            for s in chunk {
                *s *= Complex32::new(self.phase.re as f32, self.phase.im as f32);
                self.phase *= self.step;
            }
            self.phase /= self.phase.norm();
        }
    }
}

struct Receiver {
    id: ReceiverId,
    config: ReceiverConfig,
    tune: Oscillator,
    decimators: Vec<Fir<Complex32, f32>>,
    to_channel: Resampler<Complex32>,
    filter: Fir<Complex32, Complex32>,
    /// CW beat oscillator.
    bfo: Oscillator,
    previous: Complex32,
    dc: f32,
    deemphasis: f32,
    power: f32,
    open: bool,
    gate: f32,
    to_audio: Resampler<f32>,
}

impl Receiver {
    fn new(id: ReceiverId, config: ReceiverConfig, rate: f64) -> Self {
        let channel = config.demod.channel_rate();
        let mut decimators = Vec::new();
        let mut at = rate;
        // Integer stages down to 4..8 times the channel rate.
        while at >= 8.0 * channel {
            let factor = ((at / (4.0 * channel)) as usize).min(8);
            let next = at / factor as f64;
            let taps = lowpass(next / 2.0 / at, (next - channel) / at);
            decimators.push(Fir::new(taps, factor));
            at = next;
        }
        let (low, high) = config.passband();
        let taps = bandpass(channel, low.into(), high.into(), config.demod.transition_hz());
        let pitch = match config.demod {
            Demod::Cw { pitch_hz } => f64::from(pitch_hz),
            _ => 0.0,
        };
        Self {
            id,
            config,
            tune: Oscillator::new(-config.offset_hz / rate),
            decimators,
            to_channel: Resampler::new(at, channel, 0.45 * channel),
            filter: Fir::new(taps, 1),
            bfo: Oscillator::new(pitch / channel),
            previous: Complex32::default(),
            dc: 0.0,
            deemphasis: 0.0,
            power: 0.0,
            open: config.squelch_dbfs.is_none(),
            gate: 0.0,
            to_audio: Resampler::new(
                channel,
                f64::from(config.audio_rate),
                0.4 * channel.min(f64::from(config.audio_rate)),
            ),
        }
    }

    fn process(&mut self, input: &[Complex32]) -> ReceiverAudio {
        let mut x = input.to_vec();
        self.tune.mix(&mut x);
        for d in &mut self.decimators {
            let mut y = Vec::new();
            d.push(&x, &mut y);
            x = y;
        }
        let mut channel = Vec::new();
        self.to_channel.push(&x, &mut channel);
        let mut z = Vec::new();
        self.filter.push(&channel, &mut z);

        let rate = self.config.demod.channel_rate() as f32;
        let one_pole = |tau_s: f32| 1.0 - (-1.0 / (tau_s * rate)).exp();
        let (smooth, ramp, dc_rate) = (one_pole(0.01), one_pole(0.003), one_pole(0.008));
        let gain = 10f32.powf(self.config.gain_db / 20.0);
        let total: f32 = z.iter().map(|c| c.norm_sqr()).sum();
        let level_dbfs = (!z.is_empty()).then(|| 10.0 * (total / z.len() as f32).max(1e-18).log10());

        let mut audio = Vec::with_capacity(z.len());
        for &s in &z {
            self.power += smooth * (s.norm_sqr() - self.power);
            if let Some(threshold) = self.config.squelch_dbfs {
                let now = 10.0 * self.power.max(1e-18).log10();
                // 2 dB of hysteresis stops chatter at the threshold.
                self.open = now >= if self.open { threshold - 2.0 } else { threshold };
            }
            let sample = match self.config.demod {
                Demod::Usb | Demod::Lsb => s.re,
                Demod::Cw { .. } => (s * self.bfo.next()).re,
                Demod::Am => {
                    let envelope = s.norm();
                    self.dc += dc_rate * (envelope - self.dc);
                    envelope - self.dc
                }
                Demod::Fm { deemphasis_us } => {
                    let turn = (s * self.previous.conj()).arg();
                    self.previous = s;
                    let flat = turn * rate / (std::f32::consts::TAU * FM_FULL_SCALE_HZ);
                    // A tuning error appears as a constant: remove it.
                    self.dc += one_pole(0.05) * (flat - self.dc);
                    let flat = flat - self.dc;
                    match deemphasis_us {
                        Some(us) => {
                            let tau = us * 1e-6;
                            self.deemphasis += one_pole(tau) * (flat - self.deemphasis);
                            let at_1k = std::f32::consts::TAU * 1_000.0 * tau;
                            self.deemphasis * (1.0 + at_1k * at_1k).sqrt()
                        }
                        None => flat,
                    }
                }
            };
            self.gate += ramp * (f32::from(u8::from(self.open)) - self.gate);
            let gate = if !self.open && self.gate < 1e-3 { 0.0 } else { self.gate };
            audio.push(sample * gain * gate);
        }
        let mut samples = Vec::new();
        self.to_audio.push(&audio, &mut samples);
        ReceiverAudio {
            id: self.id,
            rate: self.config.audio_rate,
            samples,
            level_dbfs,
            squelch_open: self.open,
        }
    }
}

/// Independent receivers over one IQ stream. Each has its own filters and state.
pub struct ReceiverSet {
    rate: f64,
    receivers: Vec<Receiver>,
    next: u32,
    busy_s: f64,
    signal_s: f64,
}

impl ReceiverSet {
    pub fn new(sample_rate: f64) -> Result<Self, SdrError> {
        if !(8_000.0..=20_000_000.0).contains(&sample_rate) {
            return Err(SdrError::Unsupported(format!("IQ sample rate {sample_rate} Hz")));
        }
        Ok(Self { rate: sample_rate, receivers: Vec::new(), next: 1, busy_s: 0.0, signal_s: 0.0 })
    }

    pub fn sample_rate(&self) -> f64 {
        self.rate
    }

    pub fn add(&mut self, config: ReceiverConfig) -> Result<ReceiverId, SdrError> {
        if self.receivers.len() >= MAX_RECEIVERS {
            return Err(SdrError::OutOfRange(format!("more than {MAX_RECEIVERS} receivers")));
        }
        config.check(self.rate)?;
        let id = ReceiverId(self.next);
        self.next += 1;
        self.receivers.push(Receiver::new(id, config, self.rate));
        Ok(id)
    }

    /// Changes a receiver. A change of offset, squelch or gain only is seamless;
    /// anything else restarts that receiver's filters.
    pub fn set(&mut self, id: ReceiverId, config: ReceiverConfig) -> Result<(), SdrError> {
        config.check(self.rate)?;
        let rate = self.rate;
        let r = self
            .receivers
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| SdrError::OutOfRange(format!("no receiver {}", id.0)))?;
        let old = r.config;
        if old.demod == config.demod
            && old.passband() == config.passband()
            && old.audio_rate == config.audio_rate
        {
            r.tune.set(-config.offset_hz / rate);
            r.open |= config.squelch_dbfs.is_none();
            r.config = config;
        } else {
            *r = Receiver::new(id, config, rate);
        }
        Ok(())
    }

    pub fn remove(&mut self, id: ReceiverId) -> bool {
        let before = self.receivers.len();
        self.receivers.retain(|r| r.id != id);
        self.receivers.len() != before
    }

    pub fn configs(&self) -> impl Iterator<Item = (ReceiverId, ReceiverConfig)> + '_ {
        self.receivers.iter().map(|r| (r.id, r.config))
    }

    pub fn process(&mut self, iq: &[Complex32]) -> Vec<ReceiverAudio> {
        let started = Instant::now();
        let clean: Vec<Complex32> = iq
            .iter()
            .map(|c| if c.re.is_finite() && c.im.is_finite() { *c } else { Complex32::default() })
            .collect();
        let out = self.receivers.iter_mut().map(|r| r.process(&clean)).collect();
        if !self.receivers.is_empty() {
            // A short memory, so the figure follows the current receiver count.
            let keep = (-(iq.len() as f64 / self.rate) / 5.0).exp();
            self.busy_s = self.busy_s * keep + started.elapsed().as_secs_f64();
            self.signal_s = self.signal_s * keep + iq.len() as f64 / self.rate;
        }
        out
    }

    /// Measured processing time as a fraction of real time (1.0 = no headroom
    /// on one core). `None` until something has been processed.
    pub fn load(&self) -> Option<f32> {
        (self.signal_s > 0.0).then(|| (self.busy_s / self.signal_s) as f32)
    }
}
