//! M17: 4FSK at 4800 symbols a second carried by an FM transmitter. The audio
//! here is the baseband of the radio's data port (9600-baud style, unfiltered),
//! not speaker or microphone audio. Framing and coding are libm17's; the sample
//! timing and level recovery are ours.

use crate::audio::{to_i16, Speech, ToRate, LEAD_S};
use crate::callsign_from_settings;
use crate::ffi::{self, Lsf, Vocoder};
use shackstack_domain::module::*;
use std::collections::BTreeMap;

const RATE: u32 = 48_000;
/// Samples per symbol.
const SPS: usize = 10;
const FRAME_SYMBOLS: usize = 192;
const FRAME: usize = FRAME_SYMBOLS * SPS;
/// Largest sample the modulator produces.
const PEAK: f32 = 0.8;
const INVERT: &str = "invert";
const CAN: &str = "can";
const REPORT_S: f64 = 0.5;

const LSF_SYNC: [f32; 8] = [3.0, 3.0, 3.0, 3.0, -3.0, -3.0, 3.0, -3.0];
const STREAM_SYNC: [f32; 8] = [-3.0, -3.0, -3.0, -3.0, 3.0, 3.0, -3.0, 3.0];
const END_MARK: [f32; 8] = [3.0, 3.0, 3.0, 3.0, 3.0, 3.0, -3.0, 3.0];
/// Mean squared symbol error below which eight symbols look like a syncword.
const SYNC_ERROR: f32 = 0.6;
/// Viterbi metric per corrected bit.
const PER_BIT: f32 = 65_535.0;
/// More corrected bits than this and a frame is noise, not speech.
const MAX_LSF_BITS: f32 = 40.0;
const MAX_STREAM_BITS: f32 = 22.0;
/// Missed frames before the signal is declared gone.
const MAX_MISSED: u32 = 6;

const TYPE_STREAM_VOICE: u16 = 1 | (2 << 1);

pub(crate) fn callsign_text(bytes: &[u8]) -> String {
    assert!(bytes.len() >= 6);
    let mut out = [0 as std::ffi::c_char; 12];
    // SAFETY: the decoder writes at most ten bytes from six.
    unsafe { ffi::decode_callsign_bytes(out.as_mut_ptr(), bytes.as_ptr()) };
    out.iter().take_while(|&&c| c != 0).map(|&c| c as u8 as char).filter(char::is_ascii_graphic).collect()
}

fn taps() -> &'static [f32; 81] {
    // SAFETY: a constant table in libm17.
    unsafe { &*std::ptr::addr_of!(ffi::rrc_taps_10) }
}

fn polarity(settings: f64) -> f32 {
    if settings >= 0.5 {
        -1.0
    } else {
        1.0
    }
}

pub struct M17Provider;

impl ModeProvider for M17Provider {
    fn manifest(&self) -> ModuleManifest {
        let mut manifest = ModuleManifest::receive(
            "shackstack.mode.m17",
            "M17",
            "Digital voice",
            "M17 digital voice on FM. Needs the radio's data port (9600 baud, unfiltered), not mic or speaker audio.",
            ViewKind::Measurements,
        );
        manifest.capabilities.extend(["transmit".into(), "digital_voice".into()]);
        manifest.settings = vec![
            SettingSpec {
                key: CAN.into(),
                label: "Channel access number".into(),
                min: 0.0,
                max: 15.0,
                default: 0.0,
            },
            SettingSpec {
                key: INVERT.into(),
                label: "Invert (0 or 1)".into(),
                min: 0.0,
                max: 1.0,
                default: 0.0,
            },
        ];
        manifest.tuned("data-fm", &[433_475_000])
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        if config.sample_rate < 8_000 {
            return Err(ModuleError("M17 needs audio sampled at 8 kHz or more.".into()));
        }
        let sign = polarity(config.setting(INVERT, 0.0));
        let receiver = Receiver::new(sign, config.sample_rate, sink)
            .ok_or_else(|| ModuleError("The codec2 vocoder could not start.".into()))?;
        Ok(Box::new(receiver))
    }

    /// Returns `None` without the operator's callsign (see `OPERATOR_CALLSIGN`):
    /// M17 carries the source address in every transmission.
    fn voice_modulator(&self, settings: &BTreeMap<String, f64>) -> Option<Box<dyn VoiceModulator>> {
        let call = callsign_from_settings(settings)?;
        let can = settings.get(CAN).copied().unwrap_or(0.0).clamp(0.0, 15.0) as u16;
        let sign = polarity(settings.get(INVERT).copied().unwrap_or(0.0));
        Some(Box::new(Modulator::new(&call, can, sign)?))
    }

    fn voice_band(&self) -> Option<(f64, f64)> {
        // Nine kilohertz of RF around the carrier.
        Some((-4_500.0, 4_500.0))
    }
}

struct Modulator {
    lsf: Lsf,
    vocoder: Vocoder,
    rate: ToRate,
    speech_rate: u32,
    pending: Vec<i16>,
    /// The newest payload, held back so the last one can be marked as last.
    held: Option<[u8; 16]>,
    frame_number: u16,
    started: bool,
    filter: [f32; 81],
    gain: f32,
}

impl Modulator {
    fn new(call: &str, can: u16, sign: f32) -> Option<Self> {
        let source = std::ffi::CString::new(call).ok()?;
        let mut lsf: Lsf = [0; 30];
        let kind = TYPE_STREAM_VOICE | (can << 7);
        // SAFETY: a 30-byte LSF and two terminated strings; a null META is allowed.
        let status = unsafe {
            ffi::set_LSF(lsf.as_mut_ptr(), source.as_ptr(), c"@ALL".as_ptr(), kind, std::ptr::null())
        };
        if status != 0 {
            return None;
        }
        // The largest value the shaping filter can reach with symbols of +/-3.
        let worst = (0..SPS)
            .map(|phase| taps().iter().skip(phase).step_by(SPS).map(|t| t.abs()).sum::<f32>() * 3.0)
            .fold(0.0f32, f32::max);
        Some(Self {
            lsf,
            vocoder: Vocoder::new(ffi::CODEC2_MODE_3200)?,
            rate: ToRate::new(8_000, 3_600.0),
            speech_rate: 8_000,
            pending: Vec::new(),
            held: None,
            frame_number: 0,
            started: false,
            filter: [0.0; 81],
            gain: sign * PEAK / worst,
        })
    }

    fn shape(&mut self, sample: f32, out: &mut Vec<f32>) {
        self.filter.copy_within(1.., 0);
        self.filter[80] = sample;
        let v: f32 = self.filter.iter().zip(taps()).map(|(s, t)| s * t).sum();
        out.push(v * self.gain);
    }

    fn symbols(&mut self, symbols: &[i8], out: &mut Vec<f32>) {
        for &symbol in symbols {
            self.shape(f32::from(symbol), out);
            for _ in 1..SPS {
                self.shape(0.0, out);
            }
        }
    }

    fn start(&mut self, out: &mut Vec<f32>) {
        let mut frame = [0i8; FRAME_SYMBOLS];
        let mut count = 0;
        out.resize(out.len() + (LEAD_S * f64::from(RATE)) as usize, 0.0);
        // SAFETY: each call writes exactly one frame of 192 symbols.
        unsafe { ffi::gen_preamble_i8(frame.as_mut_ptr(), &mut count, 0) };
        self.symbols(&frame, out);
        // SAFETY: as above; frame type 0 is the link setup frame.
        unsafe { ffi::gen_frame_i8(frame.as_mut_ptr(), std::ptr::null(), 0, self.lsf.as_ptr(), 0, 0) };
        self.symbols(&frame, out);
        self.started = true;
    }

    fn stream_frame(&mut self, payload: [u8; 16], last: bool, out: &mut Vec<f32>) {
        let mut frame = [0i8; FRAME_SYMBOLS];
        let number = self.frame_number & 0x7FFF;
        let lich = (number % 6) as u8;
        let marked = number | if last { 0x8000 } else { 0 };
        // SAFETY: 16 payload bytes, a 30-byte LSF and a LICH counter below six.
        unsafe {
            ffi::gen_frame_i8(frame.as_mut_ptr(), payload.as_ptr(), 1, self.lsf.as_ptr(), lich, marked);
        }
        self.frame_number = (number + 1) & 0x7FFF;
        self.symbols(&frame, out);
    }

    fn encode(&mut self, out: &mut Vec<f32>) {
        let n = self.vocoder.samples;
        let mut used = 0;
        while self.pending.len() - used >= 2 * n {
            let mut payload = [0u8; 16];
            for (half, bytes) in payload.as_chunks_mut::<8>().0.iter_mut().enumerate() {
                let from = used + half * n;
                self.vocoder.encode(&mut self.pending[from..from + n], bytes);
            }
            used += 2 * n;
            if let Some(previous) = self.held.replace(payload) {
                self.stream_frame(previous, false, out);
            }
        }
        self.pending.drain(..used);
    }

    fn feed(&mut self, speech: &[f32], speech_rate: u32, out: &mut Vec<f32>) {
        let audio = self.rate.push(speech, speech_rate);
        self.pending.extend(audio.into_iter().map(to_i16));
        self.encode(out);
    }
}

impl VoiceModulator for Modulator {
    fn sample_rate(&self) -> u32 {
        RATE
    }

    fn modulate(&mut self, speech: &[f32], speech_rate: u32, out: &mut Vec<f32>) {
        if speech.is_empty() {
            return;
        }
        if !self.started {
            self.start(out);
        }
        self.speech_rate = speech_rate;
        self.feed(speech, speech_rate, out);
    }

    fn finish(&mut self, out: &mut Vec<f32>) {
        if !self.started {
            return;
        }
        let tail = vec![0.0; self.speech_rate as usize / 50];
        self.feed(&tail, self.speech_rate, out);
        let frame = 2 * self.vocoder.samples;
        let remainder = self.pending.len() % frame;
        if remainder != 0 {
            self.pending.resize(self.pending.len() + frame - remainder, 0);
            self.encode(out);
        }
        if let Some(last) = self.held.take() {
            self.stream_frame(last, true, out);
        }
        let mut end = [0i8; FRAME_SYMBOLS];
        let mut count = 0;
        // SAFETY: writes one frame of 192 symbols.
        unsafe { ffi::gen_eot_i8(end.as_mut_ptr(), &mut count) };
        self.symbols(&end, out);
        // Let the filter ring out.
        for _ in 0..self.filter.len() {
            self.shape(0.0, out);
        }
        self.started = false;
        self.frame_number = 0;
        self.rate.reset();
    }
}

/// Fits `samples = gain * pattern + offset` and returns gain, offset and the
/// mean squared error in symbol units. `None` when the gain is not positive.
fn fit(samples: &[f32], pattern: &[f32]) -> Option<(f32, f32, f32)> {
    let n = pattern.len() as f32;
    let mean_x = samples.iter().sum::<f32>() / n;
    let mean_p = pattern.iter().sum::<f32>() / n;
    let (mut xp, mut pp) = (0.0, 0.0);
    for (x, p) in samples.iter().zip(pattern) {
        xp += (x - mean_x) * (p - mean_p);
        pp += (p - mean_p) * (p - mean_p);
    }
    let gain = xp / pp;
    if gain.is_nan() || gain <= 1e-5 {
        return None;
    }
    let offset = mean_x - gain * mean_p;
    let error = samples.iter().zip(pattern).map(|(x, p)| ((x - offset) / gain - p).powi(2)).sum::<f32>() / n;
    Some((gain, offset, error))
}

/// One frame's symbols scaled to -3, -1, +1, +3, and their mean squared error.
struct Sliced {
    symbols: [f32; FRAME_SYMBOLS],
    error: f32,
}

impl Sliced {
    /// The level and offset are estimated from the whole frame.
    fn new(raw: &[f32; FRAME_SYMBOLS]) -> Option<Self> {
        let n = FRAME_SYMBOLS as f32;
        let mut offset = raw.iter().sum::<f32>() / n;
        // Randomised symbols average two units from the centre.
        let mut gain = raw.iter().map(|x| (x - offset).abs()).sum::<f32>() / n / 2.0;
        let nearest = |v: f32| (2.0 * (v / 2.0).floor() + 1.0).clamp(-3.0, 3.0);
        for _ in 0..3 {
            if gain.is_nan() || gain <= 1e-5 {
                return None;
            }
            let decided: [f32; FRAME_SYMBOLS] = std::array::from_fn(|i| nearest((raw[i] - offset) / gain));
            (gain, offset, _) = fit(raw, &decided)?;
        }
        let symbols: [f32; FRAME_SYMBOLS] = std::array::from_fn(|i| (raw[i] - offset) / gain);
        let error = symbols.iter().map(|&v| (v - nearest(v)).powi(2)).sum::<f32>() / n;
        Some(Self { symbols, error })
    }

    fn payload(&self) -> &[f32] {
        &self.symbols[8..]
    }
}

/// What the current transmission has told us.
#[derive(Default)]
struct Link {
    lsf: Option<Lsf>,
    lich: [u8; 30],
    have: u8,
    /// Set once the addresses have been reported.
    announced: bool,
}

enum Frame {
    Setup,
    Voice { last: bool },
}

struct Receiver {
    sign: f32,
    input_rate: u32,
    rate: ToRate,
    /// Filter history of the input.
    history: [f32; 81],
    /// Matched-filtered samples.
    filtered: Vec<f32>,
    /// Start of the next frame while locked, or the next position to search.
    at: usize,
    locked: bool,
    missed: u32,
    link: Link,
    half_rate: Vocoder,
    full_rate: Vocoder,
    speech: Speech,
    sink: Sink,
    /// Modulation error ratio and corrected bits of the last good frame.
    quality: Option<(f32, f32)>,
    seen_s: f64,
    report_at: f64,
}

impl Receiver {
    fn new(sign: f32, input_rate: u32, sink: Sink) -> Option<Self> {
        Some(Self {
            sign,
            input_rate,
            rate: ToRate::new(RATE, 6_000.0),
            history: [0.0; 81],
            filtered: Vec::new(),
            at: 0,
            locked: false,
            missed: 0,
            link: Link::default(),
            full_rate: Vocoder::new(ffi::CODEC2_MODE_3200)?,
            half_rate: Vocoder::new(ffi::CODEC2_MODE_1600)?,
            speech: Speech::default(),
            sink,
            quality: None,
            seen_s: 0.0,
            report_at: 0.0,
        })
    }

    fn feed(&mut self, samples: &[f32], at_s: f64) {
        for v in self.rate.push(samples, self.input_rate) {
            self.history.copy_within(1.., 0);
            self.history[80] = v * self.sign;
            let out = self.history.iter().zip(taps()).map(|(s, t)| s * t).sum();
            self.filtered.push(out);
        }
        self.search(at_s);
        // Keep a little before `at` for timing adjustment.
        let used = self.at.saturating_sub(2 * SPS).min(self.filtered.len());
        self.filtered.drain(..used);
        self.at -= used;
    }

    fn symbols<const N: usize>(&self, start: usize) -> [f32; N] {
        std::array::from_fn(|i| self.filtered[start + i * SPS])
    }

    /// The best sampling instant for the frame near `start`.
    fn align(&self, from: usize, to: usize) -> Option<(usize, Sliced)> {
        (from..=to)
            .filter_map(|n| Sliced::new(&self.symbols(n)).map(|s| (n, s)))
            .min_by(|a, b| a.1.error.total_cmp(&b.1.error))
    }

    fn search(&mut self, at_s: f64) {
        // A frame plus the range of timing offsets tried.
        while self.at + FRAME + SPS < self.filtered.len() {
            if self.locked {
                self.follow(at_s);
            } else {
                self.acquire(at_s);
            }
        }
    }

    fn acquire(&mut self, at_s: f64) {
        let sync: [f32; 8] = self.symbols(self.at);
        let found = [&LSF_SYNC, &STREAM_SYNC]
            .into_iter()
            .find(|pattern| fit(&sync, *pattern).is_some_and(|f| f.2 < SYNC_ERROR));
        let Some(pattern) = found else {
            self.at += 1;
            return;
        };
        if let Some((start, sliced)) = self.align(self.at, self.at + SPS - 1) {
            if let Some(frame) = self.decode(&sliced, pattern == &LSF_SYNC, at_s) {
                self.locked = true;
                self.missed = 0;
                self.at = start + FRAME;
                self.after(frame);
                return;
            }
        }
        self.at += 1;
    }

    fn follow(&mut self, at_s: f64) {
        // Sound card clocks differ by far less than three samples a frame.
        let from = self.at.saturating_sub(3);
        let Some((start, sliced)) = self.align(from, self.at + 3) else {
            self.miss(self.at);
            return;
        };
        let sync: [f32; 8] = std::array::from_fn(|i| sliced.symbols[i]);
        let matches = |pattern: &[f32; 8]| {
            sync.iter().zip(pattern).map(|(s, p)| (s - p).powi(2)).sum::<f32>() / 8.0 < 2.0 * SYNC_ERROR
        };
        if matches(&END_MARK) {
            self.drop_link();
            self.at = start + FRAME;
            return;
        }
        let is_setup = matches(&LSF_SYNC);
        if is_setup || matches(&STREAM_SYNC) {
            if let Some(frame) = self.decode(&sliced, is_setup, at_s) {
                self.missed = 0;
                self.at = start + FRAME;
                self.after(frame);
                return;
            }
        }
        self.miss(self.at);
    }

    fn after(&mut self, frame: Frame) {
        if matches!(frame, Frame::Voice { last: true }) {
            self.drop_link();
        }
    }

    fn miss(&mut self, at: usize) {
        self.missed += 1;
        if self.missed >= MAX_MISSED {
            self.drop_link();
        }
        self.at = at + FRAME;
    }

    fn drop_link(&mut self) {
        self.locked = false;
        self.missed = 0;
        self.link = Link::default();
        self.quality = None;
    }

    fn decode(&mut self, sliced: &Sliced, setup: bool, at_s: f64) -> Option<Frame> {
        let payload = sliced.payload().as_ptr();
        let mer = 10.0 * (5.0 / sliced.error.max(1e-4)).log10();
        if setup {
            let mut lsf: Lsf = [0; 30];
            // SAFETY: a 30-byte LSF and 184 symbols.
            let metric = unsafe { ffi::sdv_m17_decode_lsf(lsf.as_mut_ptr(), payload) };
            let bits = metric as f32 / PER_BIT;
            // SAFETY: the CRC reads the 30 bytes given.
            if bits > MAX_LSF_BITS || unsafe { ffi::CRC_M17(lsf.as_ptr(), 30) } != 0 {
                return None;
            }
            self.quality = Some((mer, bits));
            self.learn(lsf, at_s);
            return Some(Frame::Setup);
        }
        let (mut data, mut lich) = ([0u8; 16], [0u8; 5]);
        let (mut number, mut count) = (0u16, 0xFFu8);
        // SAFETY: outputs have the sizes the decoder documents.
        let metric = unsafe {
            ffi::sdv_m17_decode_stream(data.as_mut_ptr(), lich.as_mut_ptr(), &mut number, &mut count, payload)
        };
        let bits = metric as f32 / PER_BIT;
        // To lock on, the link information channel must decode as well.
        if bits > MAX_STREAM_BITS || (!self.locked && count > 5) {
            return None;
        }
        self.quality = Some((mer, bits));
        if count <= 5 && self.link.lsf.is_none() {
            let at = usize::from(count) * 5;
            self.link.lich[at..at + 5].copy_from_slice(&lich);
            self.link.have |= 1 << count;
            // SAFETY: the CRC reads the 30 bytes given.
            if self.link.have == 0x3F && unsafe { ffi::CRC_M17(self.link.lich.as_ptr(), 30) } == 0 {
                let lsf = self.link.lich;
                self.learn(lsf, at_s);
            }
        }
        self.voice(&data);
        Some(Frame::Voice { last: number & 0x8000 != 0 })
    }

    fn learn(&mut self, lsf: Lsf, at_s: f64) {
        self.link.lsf = Some(lsf);
        if std::mem::replace(&mut self.link.announced, true) {
            return;
        }
        let kind = u16::from_be_bytes([lsf[12], lsf[13]]);
        let content = if encrypted(kind) {
            "encrypted, not decoded"
        } else if kind & 1 == 0 {
            "packet data"
        } else if (kind >> 1) & 3 == 1 {
            "data stream"
        } else {
            "voice"
        };
        let text = format!(
            "M17 {content}: {} to {} (CAN {})\n",
            callsign_text(&lsf[6..12]),
            callsign_text(&lsf[0..6]),
            (kind >> 7) & 15,
        );
        self.sink.emit(at_s, Output::Text { text });
    }

    /// Speech is decoded only once the link setup says what the bytes are.
    fn voice(&mut self, data: &[u8; 16]) {
        let Some(lsf) = self.link.lsf else { return };
        let kind = u16::from_be_bytes([lsf[12], lsf[13]]);
        if encrypted(kind) || kind & 1 == 0 {
            return;
        }
        match (kind >> 1) & 3 {
            // Two 20 ms frames of codec2 3200.
            2 => {
                for bytes in data.as_chunks::<8>().0.iter() {
                    let mut pcm = vec![0i16; self.full_rate.samples];
                    self.full_rate.decode(bytes, &mut pcm);
                    self.speech.push(&pcm);
                }
            }
            // One 40 ms frame of codec2 1600, then data.
            3 => {
                let mut pcm = vec![0i16; self.half_rate.samples];
                self.half_rate.decode(&data[..8], &mut pcm);
                self.speech.push(&pcm);
            }
            _ => {}
        }
    }

    fn report(&self, at_s: f64) {
        let unknown = || "unavailable".to_string();
        let address = |range: std::ops::Range<usize>| {
            self.link.lsf.map_or_else(unknown, |lsf| callsign_text(&lsf[range]))
        };
        let fields = vec![
            Field { label: "Sync".into(), value: if self.locked { "yes" } else { "no" }.into() },
            Field { label: "Source".into(), value: address(6..12) },
            Field { label: "Destination".into(), value: address(0..6) },
            Field {
                label: "Modulation error ratio".into(),
                value: self.quality.map_or_else(unknown, |q| format!("{:.0} dB", q.0)),
            },
            Field {
                label: "Corrected bits".into(),
                value: self.quality.map_or_else(unknown, |q| format!("{:.0}", q.1)),
            },
        ];
        self.sink.emit(at_s, Output::Measurements { fields });
    }
}

fn encrypted(kind: u16) -> bool {
    (kind >> 3) & 3 != 0
}

impl ModeSession for Receiver {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        self.seen_s = start_s + samples.len() as f64 / f64::from(self.input_rate);
        self.feed(samples, start_s);
        if self.seen_s >= self.report_at {
            self.report_at = self.seen_s + REPORT_S;
            self.report(start_s);
        }
    }

    fn set_analysis_frequency(&mut self, _hz: f64) {}

    fn source_ended(&mut self, at_s: f64) {
        let silence = vec![0.0; self.input_rate as usize / 10];
        self.feed(&silence, at_s);
    }

    fn gap(&mut self) {
        self.rate.reset();
        self.history = [0.0; 81];
        self.filtered.clear();
        self.at = 0;
        self.drop_link();
    }

    fn take_audio(&mut self, out: &mut Vec<f32>) -> Option<u32> {
        self.speech.take(out)
    }
}
