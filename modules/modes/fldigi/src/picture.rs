//! Receiving THOR and FSQ pictures. fldigi's modem still finds the header that
//! announces one; the picture itself is read here, from audio kept back, because
//! fldigi starts sampling wherever its decoder happens to be and the picture
//! lands shifted by up to thousands of pixels. The frequency-to-pixel mapping
//! and line order are fldigi's (thor.cxx, fsq.cxx; see VENDORED.md).
//! GPL-3.0-or-later.

use std::collections::VecDeque;
use std::f64::consts::TAU;

/// Audio samples per pixel, in both families.
const PER_PIXEL: usize = 10;
/// fldigi's THOR sends this many symbols of sync tone before the pixels.
const SYNC_SYMBOLS: usize = 20;
/// FSQ's symbol length while a picture is being sent, at 12000 Hz.
const FSQ_SYMBOL: usize = 4096;
/// Audio kept back: the header is decoded some seconds after it was sent.
const KEEP_S: usize = 30;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Scheme {
    /// Occupied bandwidth and symbol length in samples.
    Thor {
        bandwidth: f64,
        symlen: usize,
    },
    Fsq,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Announced {
    pub width: u32,
    pub height: u32,
    pub grey: bool,
}

pub(crate) struct Row {
    pub width: u32,
    pub height: u32,
    pub y: u32,
    pub rgb: Vec<u8>,
}

/// Instantaneous frequency of the audio around `center`, lined up sample for
/// sample with the audio (the filter's delay is taken out).
struct Discriminator {
    taps: Vec<f32>,
    step: f64,
    rate: f64,
    /// Absolute sample index of `base[0]` and `freq[0]`.
    from: u64,
    mixed: Vec<(f32, f32)>,
    base: Vec<(f32, f32)>,
    freq: Vec<f32>,
}

impl Discriminator {
    fn new(rate: f64, center: f64, cutoff: f64, from: u64) -> Self {
        let n = 129;
        let half = (n / 2) as f64;
        let mut taps: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f64 - half;
                let w = 2.0 * cutoff / rate;
                let sinc = if t == 0.0 {
                    w
                } else {
                    (std::f64::consts::PI * w * t).sin() / (std::f64::consts::PI * t)
                };
                let window = 0.54 - 0.46 * (TAU * i as f64 / (n - 1) as f64).cos();
                (sinc * window) as f32
            })
            .collect();
        let sum: f32 = taps.iter().sum();
        taps.iter_mut().for_each(|v| *v /= sum);
        Self {
            taps,
            step: TAU * center / rate,
            rate,
            from,
            mixed: Vec::new(),
            base: Vec::new(),
            freq: Vec::new(),
        }
    }

    /// Takes the audio not yet seen; `history[0]` is sample `first`.
    fn update(&mut self, history: &VecDeque<f32>, first: u64) {
        let have = first + history.len() as u64;
        let delay = self.taps.len() / 2;
        for at in self.from + self.mixed.len() as u64..have {
            let v = history[(at - first) as usize];
            let phase = (self.step * at as f64) % TAU;
            self.mixed.push((v * phase.cos() as f32, -v * phase.sin() as f32));
        }
        for i in self.base.len()..self.mixed.len().saturating_sub(delay) {
            let (mut re, mut im) = (0.0f32, 0.0f32);
            for (k, &t) in self.taps.iter().enumerate() {
                if let Some(&(x, y)) = (i + k).checked_sub(delay).and_then(|j| self.mixed.get(j)) {
                    re += t * x;
                    im += t * y;
                }
            }
            let (a, b) = self.base.last().copied().unwrap_or((re, im));
            let turn = f64::from(a * im - b * re).atan2(f64::from(a * re + b * im));
            self.base.push((re, im));
            self.freq.push((turn * self.rate / TAU) as f32);
        }
    }
}

struct Active {
    announced: Announced,
    disc: Discriminator,
    trigger: u64,
    /// Where the first pixel is, once found.
    begin: Option<u64>,
    lines_done: u32,
    rgb: Vec<u8>,
}

pub(crate) struct PictureReceiver {
    scheme: Scheme,
    rate: u32,
    history: VecDeque<f32>,
    first: u64,
    active: Option<Active>,
}

impl PictureReceiver {
    pub fn new(scheme: Scheme, rate: u32) -> Self {
        Self { scheme, rate, history: VecDeque::new(), first: 0, active: None }
    }

    fn now(&self) -> u64 {
        self.first + self.history.len() as u64
    }

    pub fn push(&mut self, audio: &[f64]) {
        self.history.extend(audio.iter().map(|&v| v as f32));
        let keep = self.rate as usize * KEEP_S;
        let extra = self.history.len().saturating_sub(keep);
        self.history.drain(..extra);
        self.first += extra as u64;
    }

    /// fldigi has just read the header of a picture.
    pub fn announce(&mut self, announced: Announced, center: f64) {
        let rate = f64::from(self.rate);
        let (cutoff, back) = match self.scheme {
            Scheme::Thor { bandwidth, symlen } => (0.75 * bandwidth, (SYNC_SYMBOLS + 60) * symlen),
            Scheme::Fsq => (400.0, 10 * FSQ_SYMBOL),
        };
        let trigger = self.now();
        let from = trigger.saturating_sub(back as u64).max(self.first);
        let disc = Discriminator::new(rate, center, cutoff, from);
        let rgb = vec![0; (announced.width * announced.height * 3) as usize];
        self.active = Some(Active { announced, disc, trigger, begin: None, lines_done: 0, rgb });
    }

    /// Stops a picture that is being received.
    pub fn abandon(&mut self) {
        self.active = None;
        self.history.clear();
        self.first = 0;
    }

    /// The rows completed since the last call.
    pub fn rows(&mut self) -> Vec<Row> {
        let mut out = Vec::new();
        let now = self.now();
        let Some(active) = &mut self.active else { return out };
        // The announced audio may have scrolled out of the history.
        if active.disc.from + (active.disc.mixed.len() as u64) < self.first {
            self.active = None;
            return out;
        }
        active.disc.update(&self.history, self.first);
        if active.begin.is_none() {
            active.begin = match self.scheme {
                Scheme::Thor { bandwidth, symlen } => {
                    let found = sync_end(active, bandwidth, symlen);
                    if found.is_none() && now > active.trigger + 150 * symlen as u64 {
                        self.active = None;
                        return out;
                    }
                    found
                }
                Scheme::Fsq => fsq_start(active),
            };
        }
        let Some(begin) = active.begin else { return out };
        let Announced { width, height, grey } = active.announced;
        let planes = if grey { 1 } else { 3 };
        let line = width as usize * PER_PIXEL;
        let (center_value, hz_per_step) = match self.scheme {
            Scheme::Thor { bandwidth, .. } => (128.0, bandwidth / 256.0),
            // Sent as 200 Hz below the centre plus 1.5 Hz a step.
            Scheme::Fsq => (200.0 / 1.5, 1.5),
        };
        while active.lines_done < height * planes {
            let start = (begin - active.disc.from) as usize + active.lines_done as usize * line;
            if active.disc.freq.len() < start + line {
                break;
            }
            let y = active.lines_done / planes;
            let plane = (active.lines_done % planes) as usize;
            for x in 0..width as usize {
                let at = start + x * PER_PIXEL;
                // The edges of a pixel are smeared into its neighbours.
                let hz: f32 = active.disc.freq[at + 2..at + PER_PIXEL - 1].iter().sum::<f32>() / 7.0;
                let value = (f64::from(hz) / hz_per_step + center_value).round().clamp(0.0, 255.0) as u8;
                let to = (y as usize * width as usize + x) * 3;
                if grey {
                    active.rgb[to..to + 3].fill(value);
                } else {
                    // FSQ sends blue, green, red; THOR red, green, blue.
                    let c = if matches!(self.scheme, Scheme::Fsq) { 2 - plane } else { plane };
                    active.rgb[to + c] = value;
                }
            }
            active.lines_done += 1;
            let at = (y * width * 3) as usize;
            out.push(Row { width, height, y, rgb: active.rgb[at..at + width as usize * 3].to_vec() });
        }
        if active.lines_done == height * planes {
            self.active = None;
        }
        out
    }
}

/// Where THOR's sync tone, 0.6 of the bandwidth below the centre and exactly
/// `SYNC_SYMBOLS` long, gives way to the pixels, none of which goes below 0.5.
fn sync_end(active: &Active, bandwidth: f64, symlen: usize) -> Option<u64> {
    let freq = &active.disc.freq;
    let long = SYNC_SYMBOLS * symlen;
    let after = long / 4;
    if freq.len() < long + after {
        return None;
    }
    let below = (-0.55 * bandwidth) as f32;
    let mut sum = Vec::with_capacity(freq.len() + 1);
    sum.push(0i64);
    for &f in freq {
        sum.push(sum[sum.len() - 1] + i64::from(f < below));
    }
    let last = freq.len() - after;
    let (end, score) = (long..=last)
        .map(|e| (e, 2 * sum[e] - sum[e - long] - sum[e + after]))
        .max_by_key(|&(_, score)| score)?;
    // Past the peak, so that it is the peak.
    let settled = last >= end + 2 * symlen;
    (settled && score * 4 >= 3 * long as i64).then(|| active.disc.from + end as u64)
}

/// FSQ has no marker before its pixels: they follow the last symbol. The symbol
/// clock is recovered from the symbols before the header was read.
fn fsq_start(active: &Active) -> Option<u64> {
    const SHRINK: usize = 16;
    const SHORT: usize = FSQ_SYMBOL / SHRINK;
    const SYMBOLS: usize = 7;
    let base: Vec<(f32, f32)> = active.disc.base.iter().step_by(SHRINK).copied().collect();
    let trigger = (active.trigger - active.disc.from) as usize / SHRINK;
    // The newest whole symbols surely before the trigger.
    let room = trigger.checked_sub(SHORT)?.min(base.len().checked_sub(SHORT)?);
    let start = room.checked_sub(SYMBOLS * SHORT)?;
    // Bins of a symbol-long transform spanning the tones: 2.93 Hz apart.
    let turns: Vec<(f32, f32)> = (0..SHORT)
        .map(|i| (TAU * i as f64 / SHORT as f64).sin_cos())
        .map(|(s, c)| (c as f32, s as f32))
        .collect();
    let peak = |at: usize| {
        (-55isize..=55)
            .map(|bin| {
                let step = bin.rem_euclid(SHORT as isize) as usize;
                let (mut re, mut im) = (0.0f32, 0.0f32);
                for (i, &(x, y)) in base[at..at + SHORT].iter().enumerate() {
                    let (c, s) = turns[(step * i) % SHORT];
                    re += x * c + y * s;
                    im += y * c - x * s;
                }
                re * re + im * im
            })
            .fold(0.0f32, f32::max)
    };
    let phase = (0..SHORT)
        .map(|p| (p, (0..SYMBOLS).map(|n| peak(start + p + n * SHORT)).sum::<f32>()))
        .max_by(|a, b| a.1.total_cmp(&b.1))?
        .0;
    let boundary = (start + phase) * SHRINK;
    // fldigi reads the last symbol at about its end.
    let near = (active.trigger - active.disc.from) as i64 + FSQ_TRIGGER_LEAD;
    let symbols = (near - boundary as i64 + FSQ_SYMBOL as i64 / 2).div_euclid(FSQ_SYMBOL as i64);
    let end = boundary as i64 + symbols * FSQ_SYMBOL as i64;
    // Ten samples of phasing tone come first.
    u64::try_from(end + PER_PIXEL as i64).ok().map(|at| active.disc.from + at)
}

/// How long after fldigi reads the header the last symbol ends, in samples:
/// two symbols of its end-of-transmission marker are still to come.
const FSQ_TRIGGER_LEAD: i64 = 2 * FSQ_SYMBOL as i64;
