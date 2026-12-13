//! Advisory guess at what kind of signal is near the selected tone, from a few
//! seconds of audio. Written and measured on synthetic signals only
//! (docs/classifier.md); it says "unknown" whenever no rule fits.

use rustfft::{num_complex::Complex, FftPlanner};

/// Audio the classifier looks at, and the least it will judge.
pub const WINDOW_S: f64 = 6.0;
pub const MIN_S: f64 = 4.0;

/// How far from the selected tone the signal's strongest point may be.
const SEARCH_HZ: f64 = 100.0;

/// Measurements the rules are made from.
#[derive(Debug, Clone, Default)]
pub struct Features {
    /// Peak of the averaged spectrum over its median bin, dB.
    pub snr_db: f64,
    /// Width holding 98% of the signal's power above the noise.
    pub width_hz: f64,
    /// Share of the active stretch where the level drops below a quarter.
    pub off: f64,
    /// Spread of the level while on, relative to its mean, less what the noise
    /// alone would cause.
    pub level_spread: f64,
    /// Strongest component elsewhere within 900 Hz, relative to the peak. An
    /// on-off keyed tone has none; one tone of a wider signal does.
    pub rival: f64,
    /// Spread of the instantaneous frequency while on, Hz.
    pub freq_spread_hz: f64,
    /// Distance between the two halves of the instantaneous frequency, Hz.
    pub shift_hz: f64,
    /// Share of the time the frequency is near one of those two values.
    pub two_tone: f64,
    /// Strength of a regular beat at each of [`BAUDS`] in level changes.
    pub level_beat: [f64; BAUDS.len()],
    /// The same in frequency changes.
    pub freq_beat: [f64; BAUDS.len()],
    /// Share of the window in which the signal is there at all.
    pub active: f64,
}

pub const BAUDS: [f64; 7] = [6.25, 20.833, 31.25, 45.45, 62.5, 125.0, 1200.0];
const FT8: usize = 0;
const FT4: usize = 1;
const PSK31: usize = 2;
const PSK63: usize = 4;
const PSK125: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Class {
    Carrier,
    Cw,
    Psk31,
    Psk63,
    Psk125,
    Rtty,
    Ft8,
    Ft4,
}

impl Class {
    pub const ALL: [Class; 8] = [
        Class::Carrier,
        Class::Cw,
        Class::Psk31,
        Class::Psk63,
        Class::Psk125,
        Class::Rtty,
        Class::Ft8,
        Class::Ft4,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Class::Carrier => "steady carrier or very narrow FSK",
            Class::Cw => "on-off keying (CW)",
            Class::Psk31 => "phase keying, 31 baud (PSK31)",
            Class::Psk63 => "phase keying, 63 baud (PSK63)",
            Class::Psk125 => "phase keying, 125 baud (PSK125)",
            Class::Rtty => "two-tone FSK (RTTY)",
            Class::Ft8 => "FT8 or JS8 Normal",
            Class::Ft4 => "FT4",
        }
    }
}

/// `None` is "unknown". `confidence` (0 to 1) says how well the measurements fit
/// the rules; it is not a probability.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Verdict {
    pub class: Option<Class>,
    pub confidence: f64,
}

pub fn classify(samples: &[f32], sample_rate: u32, target_hz: f64) -> Verdict {
    match features(samples, sample_rate, target_hz) {
        Some(f) => judge(&f),
        None => Verdict { class: None, confidence: 0.0 },
    }
}

/// 1 inside `low..=high`, falling to 0 at `soft` outside it.
fn within(value: f64, low: f64, high: f64, soft: f64) -> f64 {
    let outside = (low - value).max(value - high).max(0.0);
    (1.0 - outside / soft).max(0.0)
}

/// Each class is a set of ranges; its score is the worst of them.
fn scores(f: &Features) -> [f64; 8] {
    let worst = |parts: &[f64]| parts.iter().copied().fold(1.0, f64::min);
    let never = f64::INFINITY;
    let carrier = worst(&[
        within(f.width_hz, 0.0, 12.0, 8.0),
        within(f.off, 0.0, 0.02, 0.05),
        within(f.level_spread, 0.0, 0.15, 0.1),
    ]);
    let cw = worst(&[
        within(f.off, 0.2, 0.8, 0.1),
        within(f.freq_spread_hz, 0.0, 6.0, 6.0),
        within(f.width_hz, 8.0, 110.0, 40.0),
        within(f.level_spread, 0.0, 0.12, 0.08),
        within(f.rival, 0.0, 0.15, 0.2),
    ]);
    let psk = |beat: usize, baud: f64| {
        worst(&[
            within(f.level_beat[beat], 0.25, never, 0.1),
            within(f.width_hz, 0.6 * baud, 2.4 * baud, 0.4 * baud),
            within(f.level_spread, 0.11, never, 0.05),
            within(f.freq_spread_hz, 0.0, 0.2 * baud, 0.1 * baud),
        ])
    };
    let rtty = worst(&[
        within(f.shift_hz, 150.0, 900.0, 30.0),
        within(f.two_tone, 0.83, 1.0, 0.08),
        within(f.off, 0.0, 0.08, 0.1),
        within(f.level_spread, 0.0, 0.14, 0.08),
    ]);
    let fsk = |beat: usize, narrow: f64, wide: f64| {
        worst(&[
            within(f.width_hz, narrow, wide, 8.0),
            within(f.off, 0.0, 0.03, 0.05),
            within(f.level_spread, 0.0, 0.08, 0.08),
            within(f.freq_beat[beat], 0.2, never, 0.08),
        ])
    };
    [
        carrier,
        cw,
        psk(PSK31, 31.25),
        psk(PSK63, 62.5),
        psk(PSK125, 125.0),
        rtty,
        fsk(FT8, 30.0, 55.0),
        fsk(FT4, 60.0, 100.0),
    ]
}

fn judge(f: &Features) -> Verdict {
    let unknown = Verdict { class: None, confidence: 0.0 };
    // Too weak to measure the shape of anything.
    if f.snr_db < 20.0 || f.active < 0.3 {
        return unknown;
    }
    let mut ranked: Vec<(f64, Class)> = scores(f).into_iter().zip(Class::ALL).collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    let (best, class) = ranked[0];
    // Two classes fitting about equally well is not an answer.
    let confidence = best * (1.0 - 0.5 * ranked[1].0);
    if best < 0.5 || confidence < 0.4 {
        return unknown;
    }
    Verdict { class: Some(class), confidence }
}

/// The rate the rules were measured at; faster audio is brought down to it.
const RATE: u32 = 12_000;

pub fn features(samples: &[f32], sample_rate: u32, target_hz: f64) -> Option<Features> {
    let slower;
    let (samples, sample_rate) = if sample_rate > RATE {
        let keep = (WINDOW_S * f64::from(sample_rate)) as usize;
        let samples = &samples[samples.len().saturating_sub(keep)..];
        slower = shackstack_dsp::resample(samples, sample_rate, RATE, 5_000.0);
        (&slower[..], RATE)
    } else {
        (samples, sample_rate)
    };
    let rate = f64::from(sample_rate);
    if (samples.len() as f64) < MIN_S * rate {
        return None;
    }
    let samples = &samples[samples.len().saturating_sub((WINDOW_S * rate) as usize)..];
    let mut planner = FftPlanner::<f64>::new();

    // Averaged power spectrum.
    let size = ((rate / 3.0) as usize).next_power_of_two();
    let fft = planner.plan_fft_forward(size);
    let window: Vec<f64> =
        (0..size).map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / size as f64).cos()).collect();
    let mut power = vec![0.0; size / 2];
    let mut frames = 0;
    for frame in samples.windows(size).step_by(size / 2) {
        let mut x: Vec<_> =
            frame.iter().zip(&window).map(|(&s, w)| Complex::new(f64::from(s) * w, 0.0)).collect();
        fft.process(&mut x);
        power.iter_mut().zip(&x).for_each(|(p, v)| *p += v.norm_sqr());
        frames += 1;
    }
    if frames == 0 {
        return None;
    }
    let bin = rate / size as f64;
    let index = |hz: f64| ((hz / bin).round().max(0.0) as usize).min(size / 2 - 1);
    let mut sorted = power[index(200.0)..index(3500.0)].to_vec();
    sorted.sort_by(f64::total_cmp);
    let noise = sorted[sorted.len() / 2].max(1e-20);
    let peak = (index(target_hz - SEARCH_HZ)..=index(target_hz + SEARCH_HZ))
        .max_by(|&a, &b| power[a].total_cmp(&power[b]))?;
    let snr_db = 10.0 * (power[peak] / noise).log10();

    // Everything joined to the peak, across gaps no wider than 200 Hz.
    let floor = (noise * 8.0).max(power[peak] / 100.0);
    let gap = (200.0 / bin) as usize;
    let grow = |step: isize| {
        let (mut edge, mut at, mut quiet) = (peak, peak, 0);
        while quiet <= gap {
            let Some(next) = at.checked_add_signed(step).filter(|&n| n < power.len()) else { break };
            at = next;
            if power[at] > floor {
                (edge, quiet) = (at, 0);
            } else {
                quiet += 1;
            }
        }
        edge
    };
    let (mut low, mut high) = (grow(-1), grow(1));
    let excess = |i: usize| (power[i] - 2.0 * noise).max(0.0);
    let total: f64 = (low..=high).map(excess).sum();
    let mut trimmed = 0.0;
    while low < high && trimmed + excess(low) < 0.01 * total {
        trimmed += excess(low);
        low += 1;
    }
    trimmed = 0.0;
    while high > low && trimmed + excess(high) < 0.01 * total {
        trimmed += excess(high);
        high -= 1;
    }
    // The window's own main lobe is about two bins.
    let width_hz = ((high - low + 1) as f64 - 2.0).max(1.0) * bin;
    let centre = (low + high) as f64 / 2.0 * bin;

    let guard = (30.0 / bin) as usize;
    let around = index(centre - 900.0).max(index(200.0))..=index(centre + 900.0);
    let rival = around.filter(|&i| i + guard < low || i > high + guard).map(excess).fold(0.0, f64::max)
        / excess(peak).max(1e-20);

    // The signal alone, moved down to zero.
    let cut = (width_hz / 2.0 + 25.0).max(45.0);
    // Noise the filter lets through, relative to the signal.
    let noise_share = noise * (2.0 * cut / bin) / total.max(1e-20);
    let n = samples.len().next_power_of_two();
    let mut x: Vec<_> = samples.iter().map(|&s| Complex::new(f64::from(s), 0.0)).collect();
    x.resize(n, Complex::default());
    planner.plan_fft_forward(n).process(&mut x);
    let step = rate / n as f64;
    for (i, v) in x.iter_mut().enumerate() {
        let hz = i as f64 * step;
        if i >= n / 2 || (hz - centre).abs() > cut {
            *v = Complex::default();
        }
    }
    planner.plan_fft_inverse(n).process(&mut x);
    x.truncate(samples.len());
    let level: Vec<f64> = x.iter().map(|v| v.norm()).collect();
    let mut freq = vec![0.0; x.len()];
    for i in 1..x.len() {
        freq[i] = (x[i] * x[i - 1].conj()).arg() * rate / std::f64::consts::TAU - centre;
    }

    let mut sorted = level.clone();
    sorted.sort_by(f64::total_cmp);
    let strong = sorted[sorted.len() * 9 / 10];
    // From the first to the last moment the signal is there.
    let start = level.iter().position(|&a| a > 0.5 * strong)?;
    let end = level.iter().rposition(|&a| a > 0.5 * strong)? + 1;
    let active = (end - start) as f64 / level.len() as f64;
    let (level, freq) = (&level[start..end], &freq[start..end]);
    let off = level.iter().filter(|&&a| a < 0.25 * strong).count() as f64 / level.len() as f64;
    let on: Vec<usize> = (0..level.len()).filter(|&i| level[i] > 0.5 * strong).collect();
    let count = on.len().max(1) as f64;
    let mean = on.iter().map(|&i| level[i]).sum::<f64>() / count;
    let variance = on.iter().map(|&i| (level[i] - mean).powi(2)).sum::<f64>() / count;
    let level_spread = (variance / (mean * mean).max(1e-24) - noise_share / 2.0).max(0.0).sqrt();

    // Frequency smoothed over 2 ms, which keeps every symbol rate up to RTTY's.
    let smooth = smoothed(freq, level, ((0.004 * rate) as usize).max(1));
    let mut values: Vec<f64> = on.iter().map(|&i| smooth[i]).collect();
    values.sort_by(f64::total_cmp);
    let at = |q: f64| values.get((q * values.len() as f64) as usize).copied().unwrap_or(0.0);
    let middle = at(0.5);
    let deviation = |v: f64| (v - middle).abs().min(2000.0);
    let freq_spread_hz = (values.iter().map(|&v| deviation(v).powi(2)).sum::<f64>() / count).sqrt();
    // Two-means on the frequency values.
    let (mut a, mut b) = (at(0.1), at(0.9));
    for _ in 0..10 {
        let split = (a + b) / 2.0;
        let upper = values.partition_point(|&v| v < split);
        let average =
            |v: &[f64], or: f64| if v.is_empty() { or } else { v.iter().sum::<f64>() / v.len() as f64 };
        (a, b) = (average(&values[..upper], a), average(&values[upper..], b));
    }
    let shift_hz = b - a;
    let near = 0.2 * shift_hz.max(1.0);
    let two_tone =
        values.iter().filter(|&&v| (v - a).abs() < near || (v - b).abs() < near).count() as f64 / count;

    // Regular beats: a symbol rate shows as a line in the spectrum of changes.
    let level_beat = beats(&mut planner, level, rate);
    let mut changes_beat = |smooth: &[f64], lag_s: f64| {
        let lag = ((lag_s * rate) as usize).max(1);
        let changes: Vec<f64> = (0..smooth.len())
            .map(|i| {
                let j = i.saturating_sub(lag);
                if level[i] > 0.5 * strong && level[j] > 0.5 * strong {
                    (smooth[i] - smooth[j]).abs().min(2.0 * cut)
                } else {
                    0.0
                }
            })
            .collect();
        beats(&mut planner, &changes, rate)
    };
    let mut freq_beat = changes_beat(&smooth, 0.001);
    // Slow tones are smoothed longer, which lets FT8 and FT4 be heard in more noise.
    let slow = smoothed(freq, level, (0.016 * rate) as usize);
    let slow = changes_beat(&slow, 0.008);
    freq_beat[FT8] = slow[FT8];
    freq_beat[FT4] = slow[FT4];

    Some(Features {
        snr_db,
        width_hz,
        off,
        level_spread,
        rival,
        freq_spread_hz,
        shift_hz,
        two_tone,
        level_beat,
        freq_beat,
        active,
    })
}

/// Moving average of `freq` over `n` samples, weighted by level squared.
fn smoothed(freq: &[f64], level: &[f64], n: usize) -> Vec<f64> {
    let (mut sum, mut weight) = (0.0, 0.0);
    let mut raw = Vec::with_capacity(freq.len());
    for i in 0..freq.len() {
        let w = level[i] * level[i];
        sum += w * freq[i];
        weight += w;
        if i >= n {
            let w = level[i - n] * level[i - n];
            sum -= w * freq[i - n];
            weight -= w;
        }
        raw.push(sum / weight.max(1e-20));
    }
    // Centre the average on its sample.
    (0..raw.len()).map(|i| raw[(i + n / 2).min(raw.len() - 1)]).collect()
}

/// For each symbol rate, how much of the variation is a line at that rate: the
/// amplitude of the strongest component within 1.5%, over the spread.
fn beats(planner: &mut FftPlanner<f64>, signal: &[f64], rate: f64) -> [f64; BAUDS.len()] {
    let mean = signal.iter().sum::<f64>() / signal.len().max(1) as f64;
    let spread = (signal.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / signal.len().max(1) as f64).sqrt();
    let n = (2 * signal.len()).next_power_of_two();
    let mut x: Vec<_> = signal.iter().map(|&v| Complex::new(v - mean, 0.0)).collect();
    x.resize(n, Complex::default());
    planner.plan_fft_forward(n).process(&mut x);
    let step = rate / n as f64;
    BAUDS.map(|baud| {
        let from = (baud * 0.985 / step).floor() as usize;
        let to = ((baud * 1.015 / step).ceil() as usize).min(n / 2);
        let line = x.get(from..=to).map_or(0.0, |s| s.iter().map(|v| v.norm()).fold(0.0, f64::max));
        2.0 * line / signal.len().max(1) as f64 / spread.max(1e-12)
    })
}
