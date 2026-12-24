//! The signal on the air: OFDM, 31.25 Hz tone spacing, 5 ms guard, in the
//! radio's audio. A burst is a preamble, a short PHY header, one control
//! segment at the sturdy level and, optionally, data blocks at a faster level.

use crate::fec::{self, Sequence};
use crate::ldpc::{self, Rate};
use rustfft::{num_complex::Complex32 as C, Fft, FftPlanner};
use std::sync::Arc;

pub const SAMPLE_RATE: u32 = 12_000;
const N: usize = 384;
const GUARD: usize = 60;
const SYMBOL: usize = N + GUARD;
/// Lowest tone used (312.5 Hz).
const FIRST: usize = 10;
/// Tones come in pairs, so a narrow (HF) burst runs from tone 10 to 87:
/// 312.5 to 2718.75 Hz, about 2.4 kHz occupied.
const NARROW_LAST: usize = 86;
/// Highest tone of a wide (FM) burst: 3968.75 Hz.
const WIDE_LAST: usize = 127;
/// Every third tone carries a known value, for the receiver to follow the channel.
const PILOT_EVERY: usize = 3;
/// Symbols fade into each other over this many samples, which keeps the signal
/// from spreading outside its tones.
const TAPER: usize = 24;
/// The receiver looks this far into the guard before each symbol.
const ADVANCE: usize = 30;
/// Length of the half-repeating part of the preamble.
const HALF: usize = N / 2;
const PEAK: f32 = 0.7;
/// Bits in a tone mask; each covers two tones from [`FIRST`].
const MASK_BYTES: usize = 8;
const HEADER_BYTES: usize = 8 + MASK_BYTES;
pub const MAX_CONTROL: usize = 600;
pub const MAX_BLOCKS: usize = 300;
pub const MAX_BLOCK: usize = 200;

/// Tones in use, one bit for each pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mask(pub [u8; MASK_BYTES]);

impl Mask {
    fn upto(last: usize) -> Self {
        let mut mask = [0; MASK_BYTES];
        for tone in (FIRST..=last).step_by(2) {
            let bit = (tone - FIRST) / 2;
            mask[bit / 8] |= 1 << (bit % 8);
        }
        Mask(mask)
    }
    pub fn narrow() -> Self {
        Self::upto(NARROW_LAST)
    }
    pub fn wide() -> Self {
        Self::upto(WIDE_LAST)
    }
    pub fn has(&self, tone: usize) -> bool {
        (FIRST..=WIDE_LAST).contains(&tone) && {
            let bit = (tone - FIRST) / 2;
            self.0[bit / 8] & (1 << (bit % 8)) != 0
        }
    }
    pub fn and(&self, other: &Mask) -> Mask {
        Mask(std::array::from_fn(|i| self.0[i] & other.0[i]))
    }
    fn data_tones(&self) -> Vec<usize> {
        (FIRST..=WIDE_LAST).filter(|&t| self.has(t) && !is_pilot(t)).collect()
    }
    /// Too few tones are useless; the sender then uses the narrow set.
    pub fn usable(&self) -> bool {
        self.data_tones().len() >= 16
    }
}

fn is_pilot(tone: usize) -> bool {
    (tone - FIRST).is_multiple_of(PILOT_EVERY)
}

/// How the bits of a codeword are protected.
#[derive(Debug, Clone, Copy)]
pub enum Code {
    /// Headers and control: the convolutional code, sent three times over.
    Control,
    Data(Rate),
}

impl Code {
    const COPIES: usize = 3;

    fn coded_len(self, bytes: usize) -> usize {
        match self {
            Code::Control => fec::coded_len(bytes) * Self::COPIES,
            Code::Data(rate) => rate.coded_len(bytes),
        }
    }
    fn encode(self, data: &[u8]) -> Vec<u8> {
        match self {
            Code::Control => fec::encode(data).repeat(Self::COPIES),
            Code::Data(rate) => ldpc::encode(data, rate),
        }
    }
    fn decode(self, soft: &[f32], bytes: usize) -> Vec<u8> {
        match self {
            Code::Control => {
                let mut sum = vec![0.0; fec::coded_len(bytes)];
                for copy in soft.chunks(sum.len()) {
                    sum.iter_mut().zip(copy).for_each(|(s, v)| *s += v);
                }
                fec::decode(&sum, bytes)
            }
            Code::Data(rate) => ldpc::decode(soft, bytes, rate),
        }
    }
}

/// A speed: bits for each tone and the error correction.
#[derive(Debug, Clone, Copy)]
pub struct Level {
    pub bits: usize,
    pub code: Code,
}

/// Level 0 is the control level; 1 and up carry data.
pub const LEVELS: [Level; 9] = [
    Level { bits: 1, code: Code::Control },
    Level { bits: 1, code: Code::Data(Rate::Half) },
    Level { bits: 2, code: Code::Data(Rate::Half) },
    Level { bits: 2, code: Code::Data(Rate::ThreeQuarters) },
    Level { bits: 4, code: Code::Data(Rate::Half) },
    Level { bits: 4, code: Code::Data(Rate::TwoThirds) },
    Level { bits: 4, code: Code::Data(Rate::ThreeQuarters) },
    Level { bits: 6, code: Code::Data(Rate::TwoThirds) },
    Level { bits: 6, code: Code::Data(Rate::ThreeQuarters) },
];
pub const TOP_LEVEL: u8 = LEVELS.len() as u8 - 1;

/// What is sent in one transmission.
#[derive(Debug, Clone, PartialEq)]
pub struct Burst {
    pub control: Vec<u8>,
    /// Level of the data blocks, 1 to [`TOP_LEVEL`].
    pub level: u8,
    pub mask: Mask,
    /// Each at most [`MAX_BLOCK`] bytes; shorter ones are padded with zeros.
    pub blocks: Vec<Vec<u8>>,
}

impl Burst {
    pub fn control(control: Vec<u8>) -> Self {
        Self { control, level: 1, mask: Mask::narrow(), blocks: Vec::new() }
    }

    fn block_len(&self) -> usize {
        self.blocks.iter().map(Vec::len).max().unwrap_or(0)
    }

    fn symbols(&self) -> [usize; 3] {
        let narrow = Mask::narrow().data_tones().len();
        let header = Code::Control.coded_len(HEADER_BYTES + 2).div_ceil(narrow);
        let control = Code::Control.coded_len(self.control.len() + 4).div_ceil(narrow);
        let level = &LEVELS[usize::from(self.level.min(TOP_LEVEL))];
        let bits = self.blocks.len() * level.code.coded_len(self.block_len() + 4);
        let data = bits.div_ceil((self.mask.data_tones().len() * level.bits).max(1));
        [header, control, data]
    }

    /// Time on the air.
    pub fn seconds(&self) -> f64 {
        let symbols: usize = self.symbols().iter().sum();
        (preamble_len() + symbols * SYMBOL) as f64 / f64::from(SAMPLE_RATE)
    }
}

/// What a receiver made of one burst.
#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    /// `None` when the control segment did not survive.
    pub control: Option<Vec<u8>>,
    pub level: u8,
    /// Each block that passed its check, in place.
    pub blocks: Vec<Option<Vec<u8>>>,
    pub snr_db: f32,
    /// Every tone except those measured in this burst and found too weak.
    pub tones: Mask,
}

fn with_crc32(data: &[u8], len: usize) -> Vec<u8> {
    let mut out = data.to_vec();
    out.resize(len, 0);
    out.extend_from_slice(&fec::crc32(&out.clone()).to_be_bytes());
    out
}

fn check_crc32(mut data: Vec<u8>) -> Option<Vec<u8>> {
    let at = data.len().checked_sub(4)?;
    let tail = data.split_off(at);
    (tail == fec::crc32(&data).to_be_bytes()).then_some(data)
}

/// Scrambled, coded and interleaved bits for a run of codewords.
fn coded_bits(words: &[Vec<u8>], code: Code) -> Vec<u8> {
    let mut bits = Vec::new();
    for word in words {
        let mut scramble = Sequence::new(0x1ACF_FC1D);
        let data: Vec<u8> = word.iter().map(|&b| b ^ scramble.word() as u8).collect();
        bits.extend(code.encode(&data));
    }
    let order = fec::interleave_order(bits.len());
    order.iter().map(|&i| bits[i]).collect()
}

/// The reverse, from soft bits.
fn decode_words(soft: &[f32], count: usize, bytes: usize, code: Code) -> Vec<Vec<u8>> {
    let coded = code.coded_len(bytes);
    let total = count * coded;
    let mut straight = vec![0.0; total];
    for (&at, &value) in fec::interleave_order(total).iter().zip(soft) {
        straight[at] = value;
    }
    straight
        .chunks(coded)
        .map(|word| {
            let mut scramble = Sequence::new(0x1ACF_FC1D);
            code.decode(word, bytes).into_iter().map(|b| b ^ scramble.word() as u8).collect()
        })
        .collect()
}

/// Amplitudes of one axis, Gray coded, for 1, 2 or 3 bits.
fn axis(bits: usize) -> &'static [f32] {
    const ONE: [f32; 2] = [1.0, -1.0];
    const TWO: [f32; 4] = [3.0, 1.0, -3.0, -1.0];
    const THREE: [f32; 8] = [7.0, 5.0, 1.0, 3.0, -7.0, -5.0, -1.0, -3.0];
    match bits {
        1 => &ONE,
        2 => &TWO,
        _ => &THREE,
    }
}

/// Brings a constellation to an average power of one.
fn scale(bits: usize) -> f32 {
    match bits {
        1 => 1.0,
        2 => 1.0 / 2f32.sqrt(),
        4 => 1.0 / 10f32.sqrt(),
        _ => 1.0 / 42f32.sqrt(),
    }
}

fn point(bits: &[u8], per_tone: usize) -> C {
    let value = |from: &[u8]| from.iter().fold(0usize, |v, &b| (v << 1) | usize::from(b));
    if per_tone == 1 {
        return C::new(axis(1)[value(&bits[..1])], 0.0);
    }
    let half = per_tone / 2;
    C::new(axis(half)[value(&bits[..half])], axis(half)[value(&bits[half..per_tone])]) * scale(per_tone)
}

/// Soft bits of one received value on one axis.
fn soft_axis(y: f32, bits: usize, unit: f32, weight: f32, out: &mut Vec<f32>) {
    let levels = axis(bits);
    for bit in (0..bits).rev() {
        let mut best = [f32::INFINITY; 2];
        for (index, level) in levels.iter().enumerate() {
            let which = (index >> bit) & 1;
            best[which] = best[which].min((y - level * unit).powi(2));
        }
        out.push((best[1] - best[0]) * weight);
    }
}

/// The known values: the same every time for a given symbol and tone.
fn known(kind: u32, symbol: usize) -> [C; N] {
    let mut random = Sequence::new(0x9E37_79B9 ^ (kind << 16) ^ symbol as u32);
    std::array::from_fn(|_| if random.bit() == 0 { C::new(1.0, 0.0) } else { C::new(-1.0, 0.0) })
}

/// Adds a symbol to the audio with its cyclic prefix, cross-faded into what is
/// already there. `repeats` is how many times the body is sent.
fn append(out: &mut Vec<f32>, body: &[f32], guard: usize, repeats: usize) {
    let length = guard + body.len() * repeats;
    let start = out.len().saturating_sub(TAPER);
    let lead = out.len() - start;
    for i in 0..length + TAPER {
        let v = body[(i + body.len() * 2 - guard) % body.len()];
        let edge = i.min(length + TAPER - 1 - i);
        let gain = if edge < TAPER {
            0.5 - 0.5 * (std::f32::consts::PI * (edge as f32 + 0.5) / TAPER as f32).cos()
        } else {
            1.0
        };
        if i < lead {
            out[start + i] += v * gain;
        } else {
            out.push(v * gain);
        }
    }
}

struct Ffts {
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
}

impl Ffts {
    fn new() -> Self {
        let mut planner = FftPlanner::new();
        Self { forward: planner.plan_fft_forward(N), inverse: planner.plan_fft_inverse(N) }
    }

    /// One symbol's samples from its tones, with the peaks trimmed without
    /// spilling outside `last`.
    fn synthesize(&self, tones: &[C; N], last: usize) -> Vec<f32> {
        let mut spectrum = *tones;
        for _ in 0..2 {
            let mut time = spectrum;
            self.inverse.process(&mut time);
            let rms = (time.iter().map(|v| v.re * v.re).sum::<f32>() / N as f32).sqrt();
            let limit = 2.2 * rms;
            for v in &mut time {
                *v = C::new(v.re.clamp(-limit, limit), 0.0);
            }
            self.forward.process(&mut time);
            spectrum = [C::default(); N];
            for tone in FIRST..=last {
                // The real signal's energy is split between a tone and its mirror.
                spectrum[tone] = time[tone] * (2.0 / N as f32);
            }
        }
        self.inverse.process(&mut spectrum);
        spectrum.iter().map(|v| v.re).collect()
    }
}

const fn preamble_len() -> usize {
    (GUARD + 2 * N) + SYMBOL
}

/// The two preamble symbols: one that repeats every half period, for finding
/// the burst, and one with every tone, for measuring the channel.
fn preamble(ffts: &Ffts) -> Vec<f32> {
    let mut find = [C::default(); N];
    let values = known(1, 0);
    for tone in (FIRST..=NARROW_LAST).filter(|t| t % 2 == 0) {
        find[tone] = values[tone] * 2f32.sqrt();
    }
    let mut out = Vec::new();
    append(&mut out, &ffts.synthesize(&find, NARROW_LAST), GUARD, 2);
    let mut full = [C::default(); N];
    let values = known(2, 0);
    full[FIRST..=NARROW_LAST].copy_from_slice(&values[FIRST..=NARROW_LAST]);
    append(&mut out, &ffts.synthesize(&full, NARROW_LAST), GUARD, 1);
    out
}

fn highest(mask: &Mask) -> usize {
    (FIRST..=WIDE_LAST).rev().find(|&t| mask.has(t)).unwrap_or(NARROW_LAST)
}

fn tone_hz(tone: usize) -> f32 {
    tone as f32 * SAMPLE_RATE as f32 / N as f32
}

/// A linear phase filter that removes what spreads outside the tones.
fn band_pass(samples: &[f32], low_hz: f32, high_hz: f32) -> Vec<f32> {
    const TAPS: i32 = 255;
    let mid = TAPS / 2;
    let sinc = |cut: f32, k: i32| {
        let f = cut / SAMPLE_RATE as f32;
        if k == 0 {
            2.0 * f
        } else {
            (std::f32::consts::TAU * f * k as f32).sin() / (std::f32::consts::PI * k as f32)
        }
    };
    let taps: Vec<f32> = (0..TAPS)
        .map(|i| {
            let window = 0.54 - 0.46 * (std::f32::consts::TAU * i as f32 / (TAPS - 1) as f32).cos();
            (sinc(high_hz, i - mid) - sinc(low_hz, i - mid)) * window
        })
        .collect();
    let mut padded = vec![0.0; mid as usize];
    padded.extend_from_slice(samples);
    padded.extend(std::iter::repeat_n(0.0, mid as usize));
    padded.windows(TAPS as usize).map(|w| w.iter().zip(&taps).map(|(a, b)| a * b).sum()).collect()
}

/// Turns a burst into audio at [`SAMPLE_RATE`].
pub fn modulate(burst: &Burst) -> Vec<f32> {
    let ffts = Ffts::new();
    let mask = if burst.blocks.is_empty() { Mask::narrow() } else { burst.mask };
    let mut header = vec![0x02, burst.level.clamp(1, TOP_LEVEL)];
    header.extend_from_slice(&(burst.control.len() as u16).to_be_bytes());
    header.extend_from_slice(&(burst.blocks.len() as u16).to_be_bytes());
    header.extend_from_slice(&(burst.block_len() as u16).to_be_bytes());
    header.extend_from_slice(&mask.0);
    header.extend_from_slice(&fec::crc16(&header.clone()).to_be_bytes());
    let level = &LEVELS[usize::from(burst.level.clamp(1, TOP_LEVEL))];
    let blocks: Vec<Vec<u8>> = burst.blocks.iter().map(|b| with_crc32(b, burst.block_len())).collect();
    let control = with_crc32(&burst.control, burst.control.len());
    let segments = [
        (coded_bits(&[header], Code::Control), 1, Mask::narrow()),
        (coded_bits(&[control], Code::Control), 1, Mask::narrow()),
        (coded_bits(&blocks, level.code), level.bits, mask),
    ];
    let mut out = preamble(&ffts);
    let mut symbol = 0;
    for (bits, per_tone, mask) in segments {
        let data = mask.data_tones();
        let last = highest(&mask);
        let mut random = Sequence::new(0x0B5E_55ED);
        for chunk in bits.chunks((data.len() * per_tone).max(1)) {
            let mut tones = [C::default(); N];
            let pilots = known(3, symbol);
            for tone in (FIRST..=last).filter(|&t| is_pilot(t) && mask.has(t)) {
                tones[tone] = pilots[tone];
            }
            for (index, &tone) in data.iter().enumerate() {
                let mut group = [0u8; 6];
                for (i, slot) in group.iter_mut().take(per_tone).enumerate() {
                    // Spare places at the end are filled, so the level stays even.
                    *slot = chunk.get(index * per_tone + i).copied().unwrap_or_else(|| random.bit());
                }
                tones[tone] = point(&group, per_tone);
            }
            append(&mut out, &ffts.synthesize(&tones, last), GUARD, 1);
            symbol += 1;
        }
    }
    let top = if blocks.is_empty() { NARROW_LAST } else { highest(&mask).max(NARROW_LAST) };
    let mut out = band_pass(&out, tone_hz(FIRST) - 90.0, tone_hz(top) + 90.0);
    let peak = out.iter().fold(0f32, |p, v| p.max(v.abs())).max(1e-9);
    out.iter_mut().for_each(|v| *v *= PEAK / peak);
    out
}

/// Turns real audio into its analytic signal, so a tuning error can be removed.
struct Analytic {
    taps: Vec<f32>,
    history: Vec<f32>,
}

const HILBERT: usize = 127;

impl Analytic {
    fn new() -> Self {
        let mid = (HILBERT / 2) as i32;
        let taps = (0..HILBERT as i32)
            .map(|i| {
                let k = i - mid;
                let window = 0.54 - 0.46 * (std::f32::consts::TAU * i as f32 / (HILBERT - 1) as f32).cos();
                if k % 2 == 0 {
                    0.0
                } else {
                    window * 2.0 / (std::f32::consts::PI * k as f32)
                }
            })
            .collect();
        Self { taps, history: vec![0.0; HILBERT - 1] }
    }

    fn push(&mut self, samples: &[f32], out: &mut Vec<C>) {
        self.history.extend_from_slice(samples);
        let mid = HILBERT / 2;
        for window in self.history.windows(HILBERT) {
            let im = self.taps.iter().rev().zip(window).map(|(t, v)| t * v).sum();
            out.push(C::new(window[mid], im));
        }
        let keep = self.history.len() - (HILBERT - 1);
        self.history.drain(..keep);
    }
}

struct Sync {
    /// Where the first data symbol's guard begins.
    start: usize,
    /// Tuning error in hertz.
    offset: f32,
}

/// Finds bursts in received audio and decodes them.
pub struct Receiver {
    ffts: Ffts,
    matcher: Matcher,
    analytic: Analytic,
    buffer: Vec<C>,
    /// Next position to search.
    at: usize,
    sync: Option<(Sync, Option<Header>)>,
    /// Running sums for the preamble search.
    sums: Option<(C, f32)>,
}

#[derive(Clone)]
struct Header {
    level: u8,
    control: usize,
    blocks: usize,
    block_len: usize,
    mask: Mask,
}

impl Default for Receiver {
    fn default() -> Self {
        Self::new()
    }
}

/// Finds the known second symbol of the preamble in a stretch of audio.
struct Matcher {
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    /// The symbol's spectrum, conjugated.
    template: Vec<C>,
    power: f32,
}

/// Holds the longest stretch looked at, so that nothing wraps round.
const MATCH: usize = 2048;
const _: () = assert!(preamble_len() + 2 * N <= MATCH);

impl Matcher {
    fn new(ffts: &Ffts) -> Self {
        let mut planner = FftPlanner::new();
        let forward = planner.plan_fft_forward(MATCH);
        let mut template = vec![C::default(); N];
        let values = known(2, 0);
        template[FIRST..=NARROW_LAST].copy_from_slice(&values[FIRST..=NARROW_LAST]);
        ffts.inverse.process(&mut template);
        let power = template.iter().map(|v| v.norm_sqr()).sum();
        template.resize(MATCH, C::default());
        forward.process(&mut template);
        template.iter_mut().for_each(|v| *v = v.conj() / MATCH as f32);
        Self { forward, inverse: planner.plan_fft_inverse(MATCH), template, power }
    }

    /// The match at every start, with the audio turned by `each` per sample.
    fn correlate(&self, heard: &[C], each: C) -> Vec<C> {
        let mut turned = vec![C::default(); MATCH];
        let mut rotation = C::new(1.0, 0.0);
        for (i, (out, v)) in turned.iter_mut().zip(heard).enumerate() {
            *out = v * rotation;
            rotation *= each;
            if i % 256 == 255 {
                rotation /= rotation.norm();
            }
        }
        self.forward.process(&mut turned);
        turned.iter_mut().zip(&self.template).for_each(|(v, t)| *v *= t);
        self.inverse.process(&mut turned);
        turned
    }
}

impl Receiver {
    pub fn new() -> Self {
        let ffts = Ffts::new();
        Self {
            matcher: Matcher::new(&ffts),
            ffts,
            analytic: Analytic::new(),
            buffer: Vec::new(),
            at: 0,
            sync: None,
            sums: None,
        }
    }

    /// A burst is arriving, so nothing should be sent.
    pub fn busy(&self) -> bool {
        self.sync.is_some()
    }

    /// Takes audio at [`SAMPLE_RATE`] and returns the bursts completed by it.
    pub fn push(&mut self, samples: &[f32]) -> Vec<Heard> {
        self.analytic.push(samples, &mut self.buffer);
        let mut heard = Vec::new();
        loop {
            match self.sync.take() {
                None => match self.search() {
                    Some(sync) => self.sync = Some((sync, None)),
                    None => break,
                },
                Some((sync, None)) => {
                    let symbols = Burst::control(Vec::new()).symbols()[0];
                    if self.buffer.len() < sync.start + symbols * SYMBOL + N {
                        self.sync = Some((sync, None));
                        break;
                    }
                    match self.header(&sync, symbols) {
                        Some(header) => self.sync = Some((sync, Some(header))),
                        // Not a burst after all: carry on looking past it.
                        None => self.at = sync.start,
                    }
                }
                Some((sync, Some(header))) => {
                    let shape = Burst {
                        control: vec![0; header.control],
                        level: header.level,
                        mask: header.mask,
                        blocks: vec![vec![0; header.block_len]; header.blocks],
                    };
                    let symbols = shape.symbols();
                    let end = sync.start + symbols.iter().sum::<usize>() * SYMBOL;
                    if self.buffer.len() < end {
                        self.sync = Some((sync, Some(header)));
                        break;
                    }
                    heard.push(self.body(&sync, &header, symbols));
                    self.at = end;
                }
            }
        }
        // Forget what has been dealt with.
        let done = if self.sync.is_some() { 0 } else { self.at.saturating_sub(SYMBOL) };
        if done > SAMPLE_RATE as usize {
            self.buffer.drain(..done);
            self.at -= done;
            self.sums = None;
        }
        heard
    }

    /// Looks for the half-repeating preamble, then confirms it against the
    /// known second symbol.
    fn search(&mut self) -> Option<Sync> {
        // Enough to hold a whole preamble after the position examined.
        let need = preamble_len() + 3 * N;
        while self.at + need <= self.buffer.len() {
            let at = self.at;
            let (mut p, mut r) = self.sums.unwrap_or_else(|| {
                let p = (0..N).map(|m| self.buffer[at + m].conj() * self.buffer[at + m + HALF]).sum();
                let r = (0..N).map(|m| self.buffer[at + m + HALF].norm_sqr()).sum();
                (p, r)
            });
            let metric = p.norm_sqr() / (r * r).max(1e-20);
            if metric > 0.1 && r > 1e-6 {
                // The phase is best measured where the two halves match best.
                let (best_at, best) = self.peak(at);
                if let Some(sync) = self.confirm(best_at, best) {
                    self.sums = None;
                    return Some(sync);
                }
                // Skip past this plateau.
                self.at += N;
                self.sums = None;
                continue;
            }
            let b = &self.buffer;
            p += b[at + N].conj() * b[at + N + HALF] - b[at].conj() * b[at + HALF];
            r += b[at + N + HALF].norm_sqr() - b[at + HALF].norm_sqr();
            self.sums = Some((p, r.max(0.0)));
            self.at += 1;
        }
        None
    }

    fn peak(&self, from: usize) -> (usize, C) {
        let mut best = (0.0, from, C::default());
        for at in (from..=from + N).step_by(16) {
            let p: C = (0..N).map(|m| self.buffer[at + m].conj() * self.buffer[at + m + HALF]).sum();
            let r: f32 = (0..N).map(|m| self.buffer[at + m + HALF].norm_sqr()).sum();
            let metric = p.norm_sqr() / (r * r).max(1e-20);
            if metric > best.0 {
                best = (metric, at, p);
            }
        }
        (best.1, best.2)
    }

    fn confirm(&self, at: usize, p: C) -> Option<Sync> {
        let fraction = p.arg() / std::f32::consts::TAU * SAMPLE_RATE as f32 / HALF as f32;
        let step = SAMPLE_RATE as f32 / HALF as f32;
        // The second symbol's body starts about this far on from the plateau's start.
        let mut best = (0.0f32, 0usize, 0.0f32);
        let first = at.saturating_sub(N);
        let last = (at + preamble_len()).min(self.buffer.len().saturating_sub(N)).max(first);
        let heard = &self.buffer[first..last + N];
        let mut energy = vec![0.0f64; heard.len() + 1];
        for (i, v) in heard.iter().enumerate() {
            energy[i + 1] = energy[i] + f64::from(v.norm_sqr());
        }
        for k in -2..=2 {
            let offset = fraction + k as f32 * step;
            let each = C::from_polar(1.0, -std::f32::consts::TAU * offset / SAMPLE_RATE as f32);
            for (start, sum) in self.matcher.correlate(heard, each).into_iter().enumerate().take(last - first)
            {
                let power = (energy[start + N] - energy[start]) as f32;
                let score = sum.norm_sqr() / (power * self.matcher.power).max(1e-20);
                if score > best.0 {
                    best = (score, first + start, offset);
                }
            }
        }
        let (score, body, offset) = best;
        if score < 0.2 {
            return None;
        }
        Some(Sync { start: body + N, offset })
    }

    /// The tones of the `N` samples from `from`, with the tuning error removed
    /// and the look into the guard undone.
    fn spectrum(&self, from: usize, offset: f32) -> [C; N] {
        let turn = -std::f32::consts::TAU * offset / SAMPLE_RATE as f32;
        let mut block: [C; N] = std::array::from_fn(|i| {
            self.buffer.get(from + i).copied().unwrap_or_default()
                * C::from_polar(1.0, turn * (from + i) as f32)
        });
        self.ffts.forward.process(&mut block);
        for (tone, v) in block.iter_mut().enumerate() {
            *v *= C::from_polar(1.0 / N as f32, std::f32::consts::TAU * (tone * ADVANCE) as f32 / N as f32);
        }
        block
    }

    /// Soft bits of `count` symbols starting at symbol `first`, plus the noise
    /// and strength seen on the pilots of each tone.
    fn demodulate(
        &self,
        sync: &Sync,
        first: usize,
        count: usize,
        mask: Mask,
        per_tone: usize,
        quality: &mut Vec<(usize, f32, f32)>,
    ) -> Vec<f32> {
        let tones: Vec<usize> = (FIRST..=WIDE_LAST).filter(|&t| mask.has(t)).collect();
        let pilots: Vec<usize> = tones.iter().copied().filter(|&t| is_pilot(t)).collect();
        let data = mask.data_tones();
        let spectra: Vec<[C; N]> = (first..first + count)
            .map(|s| self.spectrum(sync.start + s * SYMBOL + GUARD - ADVANCE, sync.offset))
            .collect();
        let raw: Vec<Vec<C>> = spectra
            .iter()
            .enumerate()
            .map(|(i, spectrum)| {
                let values = known(3, first + i);
                pilots.iter().map(|&t| spectrum[t] * values[t].conj()).collect()
            })
            .collect();
        // The channel on the pilots, smoothed over neighbouring symbols.
        let smooth: Vec<Vec<C>> = (0..count)
            .map(|i| {
                let span = i.saturating_sub(2)..(i + 3).min(count);
                (0..pilots.len())
                    .map(|p| span.clone().map(|s| raw[s][p]).sum::<C>() / span.len() as f32)
                    .collect()
            })
            .collect();
        let mut error = vec![0.0f32; pilots.len()];
        let mut power = vec![0.0f32; pilots.len()];
        for (r, s) in raw.iter().zip(&smooth) {
            for p in 0..pilots.len() {
                error[p] += (r[p] - s[p]).norm_sqr();
                power[p] += s[p].norm_sqr();
            }
        }
        let noise = (error.iter().sum::<f32>() / (count * pilots.len()).max(1) as f32).max(1e-12);
        quality.extend(
            pilots.iter().enumerate().map(|(p, &t)| (t, power[p] / count as f32, error[p] / count as f32)),
        );
        let mut soft = Vec::with_capacity(count * data.len() * per_tone);
        for (i, spectrum) in spectra.iter().enumerate() {
            for &tone in &data {
                let above = pilots.partition_point(|&p| p < tone).min(pilots.len().saturating_sub(1));
                let below = above.saturating_sub(1);
                let (a, b) = (pilots[below], pilots[above]);
                let mix = if b > a { (tone as f32 - a as f32) / (b - a) as f32 } else { 0.0 };
                let h = smooth[i][below] * (1.0 - mix) + smooth[i][above] * mix;
                let strength = h.norm_sqr().max(1e-12);
                let y = spectrum[tone] / h;
                let weight = strength / noise;
                if per_tone == 1 {
                    soft_axis(y.re, 1, 1.0, weight, &mut soft);
                } else {
                    let (half, unit) = (per_tone / 2, scale(per_tone));
                    soft_axis(y.re, half, unit, weight, &mut soft);
                    soft_axis(y.im, half, unit, weight, &mut soft);
                }
            }
        }
        soft
    }

    fn header(&self, sync: &Sync, symbols: usize) -> Option<Header> {
        let soft = self.demodulate(sync, 0, symbols, Mask::narrow(), 1, &mut Vec::new());
        let word = decode_words(&soft, 1, HEADER_BYTES + 2, Code::Control).pop()?;
        let (body, crc) = word.split_at(HEADER_BYTES);
        let number = |at: usize| usize::from(u16::from_be_bytes([body[at], body[at + 1]]));
        let header = Header {
            level: body[1],
            control: number(2),
            blocks: number(4),
            block_len: number(6),
            mask: Mask(body[8..].try_into().ok()?),
        };
        let sound = crc == fec::crc16(body).to_be_bytes()
            && body[0] == 0x02
            && (1..=TOP_LEVEL).contains(&header.level)
            && header.control <= MAX_CONTROL
            && header.blocks <= MAX_BLOCKS
            && header.block_len <= MAX_BLOCK
            && (header.blocks == 0 || header.mask.usable());
        sound.then_some(header)
    }

    fn body(&self, sync: &Sync, header: &Header, symbols: [usize; 3]) -> Heard {
        let mut quality = Vec::new();
        let soft = self.demodulate(sync, symbols[0], symbols[1], Mask::narrow(), 1, &mut quality);
        let control = decode_words(&soft, 1, header.control + 4, Code::Control).pop().and_then(check_crc32);
        let level = &LEVELS[usize::from(header.level)];
        let blocks = if header.blocks == 0 {
            Vec::new()
        } else {
            let soft = self.demodulate(
                sync,
                symbols[0] + symbols[1],
                symbols[2],
                header.mask,
                level.bits,
                &mut quality,
            );
            decode_words(&soft, header.blocks, header.block_len + 4, level.code)
                .into_iter()
                .map(check_crc32)
                .collect()
        };
        let signal: f32 = quality.iter().map(|q| q.1).sum();
        let noise: f32 = quality.iter().map(|q| q.2).sum::<f32>().max(1e-12);
        let snr_db = 10.0 * (signal / noise).max(1e-3).log10();
        // Tones well below the average are not worth using. A tone nothing was
        // measured near is left in, to be tried.
        let average = signal / quality.len().max(1) as f32;
        let mut tones = Mask::wide();
        for tone in (FIRST..=WIDE_LAST).step_by(2) {
            let mut near = quality
                .iter()
                .filter(|q| q.0 + PILOT_EVERY > tone && q.0 < tone + 1 + PILOT_EVERY)
                .peekable();
            if near.peek().is_some() && near.any(|q| q.1 < average * 0.05 || q.1 < q.2 * 1.5) {
                let bit = (tone - FIRST) / 2;
                tones.0[bit / 8] &= !(1 << (bit % 8));
            }
        }
        Heard { control, level: header.level, blocks, snr_db, tones }
    }
}
