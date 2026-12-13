//! FreeDV through the codec2 library: HF digital voice over a sideband radio.

use crate::audio::{from_i16, to_i16, Speech, ToRate, LEAD_S};
use crate::{callsign_from_settings, ffi};
use shackstack_domain::module::*;
use std::collections::{BTreeMap, VecDeque};
use std::ffi::{c_char, c_void};

/// Modem and speech rate of every mode offered here.
const RATE: u32 = 8_000;
const SQUELCH: &str = "squelch_db";
const REPORT_S: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Submode {
    D1600,
    D700C,
    D700D,
    D700E,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sideband {
    Usb,
    Lsb,
}

impl Submode {
    pub const ALL: [Self; 4] = [Self::D700D, Self::D700E, Self::D1600, Self::D700C];

    fn name(self) -> &'static str {
        match self {
            Self::D1600 => "1600",
            Self::D700C => "700C",
            Self::D700D => "700D",
            Self::D700E => "700E",
        }
    }

    fn api_mode(self) -> std::ffi::c_int {
        match self {
            Self::D1600 => ffi::FREEDV_MODE_1600,
            Self::D700C => ffi::FREEDV_MODE_700C,
            Self::D700D => ffi::FREEDV_MODE_700D,
            Self::D700E => ffi::FREEDV_MODE_700E,
        }
    }

    /// Audio passband of the modem signal in hertz.
    pub fn audio_band(self) -> (f64, f64) {
        match self {
            Self::D1600 => (800.0, 2_200.0),
            Self::D700C => (600.0, 2_400.0),
            Self::D700D => (800.0, 2_200.0),
            Self::D700E => (650.0, 2_350.0),
        }
    }

    /// Below this estimated SNR in decibels, decoded speech is muted.
    fn default_squelch_db(self) -> f64 {
        match self {
            Self::D1600 => 2.0,
            Self::D700C => 0.0,
            Self::D700D => -2.0,
            Self::D700E => 0.0,
        }
    }

    /// 700C has no text channel.
    fn has_text(self) -> bool {
        self != Self::D700C
    }
}

pub struct FreeDvProvider(pub Submode, pub Sideband);

impl ModeProvider for FreeDvProvider {
    fn manifest(&self) -> ModuleManifest {
        let Self(mode, sideband) = *self;
        let (suffix, label, radio) = match sideband {
            Sideband::Usb => ("usb", "USB", "data-usb"),
            Sideband::Lsb => ("lsb", "LSB", "data-lsb"),
        };
        let mut manifest = ModuleManifest::receive(
            &format!("shackstack.mode.freedv-{}-{suffix}", mode.name().to_ascii_lowercase()),
            &format!("FreeDV {} ({label})", mode.name()),
            "Digital voice",
            "HF digital voice (codec2). Turn off speech processing and use a wide, flat audio path.",
            ViewKind::Measurements,
        );
        manifest.capabilities.extend(["transmit".into(), "digital_voice".into()]);
        manifest.settings.push(SettingSpec {
            key: SQUELCH.into(),
            label: "Squelch SNR (dB)".into(),
            min: -5.0,
            max: 15.0,
            default: mode.default_squelch_db(),
        });
        // Customary FreeDV calling frequencies.
        let dials: &[u64] = match sideband {
            Sideband::Usb => &[14_236_000, 14_240_000, 18_118_000, 21_313_000, 24_933_000, 28_330_000],
            Sideband::Lsb => &[1_997_000, 3_625_000, 3_643_000, 3_693_000, 7_177_000],
        };
        manifest.tuned(radio, dials)
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        if config.sample_rate < RATE {
            return Err(ModuleError("FreeDV needs audio sampled at 8 kHz or more.".into()));
        }
        let squelch = config.setting(SQUELCH, self.0.default_squelch_db()) as f32;
        Ok(Box::new(Receiver::new(self.0, squelch, config.sample_rate, sink)?))
    }

    fn voice_modulator(&self, settings: &BTreeMap<String, f64>) -> Option<Box<dyn VoiceModulator>> {
        let call = callsign_from_settings(settings).filter(|_| self.0.has_text());
        Some(Box::new(Modulator::new(self.0, call)?))
    }

    fn voice_band(&self) -> Option<(f64, f64)> {
        let (low, high) = self.0.audio_band();
        Some(match self.1 {
            Sideband::Usb => (low, high),
            Sideband::Lsb => (-high, -low),
        })
    }
}

/// An open codec2 FreeDV instance.
struct Modem(*mut ffi::FreeDv);

// SAFETY: owned by one value; the library keeps its state in the instance.
unsafe impl Send for Modem {}

impl Modem {
    fn open(mode: Submode) -> Option<Self> {
        // SAFETY: plain constructor; null is checked.
        let raw = unsafe { ffi::freedv_open(mode.api_mode()) };
        if raw.is_null() {
            return None;
        }
        let modem = Self(raw);
        // SAFETY: `raw` is live. The rates are what the rest of this module assumes.
        let rates =
            unsafe { (ffi::freedv_get_speech_sample_rate(raw), ffi::freedv_get_modem_sample_rate(raw)) };
        (rates == (RATE as i32, RATE as i32)).then_some(modem)
    }
}

impl Drop for Modem {
    fn drop(&mut self) {
        // SAFETY: opened by freedv_open and closed once.
        unsafe { ffi::freedv_close(self.0) }
    }
}

/// Characters of the text channel, shared with the library's callbacks.
#[derive(Default)]
struct TextState {
    received: Vec<u8>,
    to_send: VecDeque<u8>,
    repeat: Vec<u8>,
}

unsafe extern "C" fn put_char(state: *mut c_void, c: c_char) {
    // SAFETY: `state` is the boxed TextState registered with this instance.
    let state = unsafe { &mut *state.cast::<TextState>() };
    if state.received.len() < 256 {
        state.received.push(c as u8);
    }
}

unsafe extern "C" fn next_char(state: *mut c_void) -> c_char {
    // SAFETY: as in `put_char`.
    let state = unsafe { &mut *state.cast::<TextState>() };
    if state.to_send.is_empty() {
        state.to_send.extend(state.repeat.iter().copied());
    }
    state.to_send.pop_front().unwrap_or(b'\r') as c_char
}

struct Receiver {
    mode: Submode,
    squelch: f32,
    modem: Modem,
    text: Box<TextState>,
    line: String,
    last_line: String,
    input_rate: u32,
    rate: ToRate,
    pending: Vec<i16>,
    speech: Speech,
    scratch: Vec<i16>,
    sink: Sink,
    synced: bool,
    snr_db: f32,
    seen_s: f64,
    report_at: f64,
}

impl Receiver {
    fn new(mode: Submode, squelch: f32, input_rate: u32, sink: Sink) -> Result<Self, ModuleError> {
        let failed = || ModuleError("The FreeDV modem could not start.".into());
        let modem = Modem::open(mode).ok_or_else(failed)?;
        let mut text = Box::<TextState>::default();
        // SAFETY: the instance is live; `text` is boxed and dropped after `modem`
        // is no longer used.
        let speech_max = unsafe {
            ffi::freedv_set_squelch_en(modem.0, true);
            ffi::freedv_set_snr_squelch_thresh(modem.0, squelch);
            if mode.has_text() {
                let state = std::ptr::from_mut::<TextState>(&mut text).cast();
                ffi::freedv_set_callback_txt(modem.0, Some(put_char), None, state);
            }
            ffi::freedv_get_n_max_speech_samples(modem.0) as usize
        };
        Ok(Self {
            mode,
            squelch,
            modem,
            text,
            line: String::new(),
            last_line: String::new(),
            input_rate,
            rate: ToRate::new(RATE, 3_600.0),
            pending: Vec::new(),
            speech: Speech::default(),
            scratch: vec![0; speech_max],
            sink,
            synced: false,
            snr_db: 0.0,
            seen_s: 0.0,
            report_at: 0.0,
        })
    }

    fn run(&mut self, at_s: f64) {
        let mut used = 0;
        loop {
            // SAFETY: live instance.
            let nin = unsafe { ffi::freedv_nin(self.modem.0) } as usize;
            if nin == 0 || self.pending.len() - used < nin {
                break;
            }
            let (mut sync, mut snr) = (0, 0.0f32);
            // SAFETY: the input holds `nin` samples and the output is sized to
            // the library's stated maximum.
            let produced = unsafe {
                let n = ffi::freedv_rx(
                    self.modem.0,
                    self.scratch.as_mut_ptr(),
                    self.pending[used..].as_mut_ptr(),
                );
                ffi::freedv_get_modem_stats(self.modem.0, &mut sync, &mut snr);
                n.max(0) as usize
            };
            used += nin;
            let was = self.synced;
            self.synced = sync != 0;
            self.snr_db = snr;
            self.speech.push(&self.scratch[..produced.min(self.scratch.len())]);
            self.take_text(at_s, was && !self.synced);
        }
        self.pending.drain(..used);
    }

    /// Text is unprotected on air, so it is kept only while the signal is good.
    fn take_text(&mut self, at_s: f64, lost: bool) {
        let good = self.synced && self.snr_db > self.squelch;
        for byte in std::mem::take(&mut self.text.received) {
            if !good {
                continue;
            }
            if byte == b'\r' || byte == b'\n' {
                self.end_line(at_s);
            } else if byte == b' ' || byte.is_ascii_graphic() {
                self.line.push(byte as char);
                if self.line.len() >= 80 {
                    self.end_line(at_s);
                }
            }
        }
        if lost {
            self.end_line(at_s);
            self.last_line.clear();
        }
    }

    fn end_line(&mut self, at_s: f64) {
        let line = std::mem::take(&mut self.line);
        let line = line.trim();
        if !line.is_empty() && line != self.last_line {
            self.last_line = line.to_string();
            let text = format!("FreeDV {} text: {line}\n", self.mode.name());
            self.sink.emit(at_s, Output::Text { text });
        }
    }

    fn report(&self, at_s: f64) {
        let snr = if self.synced { format!("{:.0} dB", self.snr_db) } else { "unavailable".into() };
        let fields = vec![
            Field { label: "Sync".into(), value: if self.synced { "yes" } else { "no" }.into() },
            Field { label: "SNR".into(), value: snr },
        ];
        self.sink.emit(at_s, Output::Measurements { fields });
    }
}

impl ModeSession for Receiver {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        let audio = self.rate.push(samples, self.input_rate);
        self.pending.extend(audio.into_iter().map(to_i16));
        self.seen_s = start_s + samples.len() as f64 / f64::from(self.input_rate);
        self.run(start_s);
        if self.seen_s >= self.report_at {
            self.report_at = self.seen_s + REPORT_S;
            self.report(start_s);
        }
    }

    fn set_analysis_frequency(&mut self, _hz: f64) {}

    fn source_ended(&mut self, at_s: f64) {
        // Silence pushes the last modem frame out of the filters.
        let silence = vec![0.0; self.input_rate as usize / 2];
        let audio = self.rate.push(&silence, self.input_rate);
        self.pending.extend(audio.into_iter().map(to_i16));
        self.run(at_s);
        self.end_line(at_s);
    }

    fn gap(&mut self) {
        match Self::new(self.mode, self.squelch, self.input_rate, self.sink.clone()) {
            Ok(mut fresh) => {
                fresh.speech = std::mem::take(&mut self.speech);
                *self = fresh;
            }
            Err(_) => self.pending.clear(),
        }
    }

    fn take_audio(&mut self, out: &mut Vec<f32>) -> Option<u32> {
        self.speech.take(out)
    }
}

struct Modulator {
    modem: Modem,
    _text: Box<TextState>,
    rate: ToRate,
    speech_rate: u32,
    pending: Vec<i16>,
    speech_frame: usize,
    modem_frame: usize,
    started: bool,
}

// SAFETY: the text box is reached only through the modem owned by this value.
unsafe impl Send for Modulator {}

impl Modulator {
    fn new(mode: Submode, call: Option<String>) -> Option<Self> {
        let modem = Modem::open(mode)?;
        let mut text = Box::<TextState>::default();
        // SAFETY: live instance; `text` outlives every call that can use it.
        let (speech_frame, modem_frame) = unsafe {
            if let Some(call) = call {
                text.repeat = format!("{call}\r").into_bytes();
                let state = std::ptr::from_mut::<TextState>(&mut text).cast();
                ffi::freedv_set_callback_txt(modem.0, None, Some(next_char), state);
            }
            // Peak limiting and filtering as the FreeDV application uses them.
            if matches!(mode, Submode::D700D | Submode::D700E) {
                ffi::freedv_set_clip(modem.0, true);
                ffi::freedv_set_tx_bpf(modem.0, 1);
            }
            (
                ffi::freedv_get_n_speech_samples(modem.0) as usize,
                ffi::freedv_get_n_nom_modem_samples(modem.0) as usize,
            )
        };
        Some(Self {
            modem,
            _text: text,
            rate: ToRate::new(RATE, 3_600.0),
            speech_rate: RATE,
            pending: Vec::new(),
            speech_frame,
            modem_frame,
            started: false,
        })
    }

    fn frames(&mut self, out: &mut Vec<f32>) {
        let mut signal = vec![0i16; self.modem_frame];
        let mut used = 0;
        while self.pending.len() - used >= self.speech_frame {
            if !std::mem::replace(&mut self.started, true) {
                out.resize(out.len() + (LEAD_S * f64::from(RATE)) as usize, 0.0);
            }
            // SAFETY: one speech frame in, one nominal modem frame out, as the API states.
            unsafe {
                ffi::freedv_tx(self.modem.0, signal.as_mut_ptr(), self.pending[used..].as_mut_ptr());
            }
            used += self.speech_frame;
            out.extend(signal.iter().map(|&v| from_i16(v)));
        }
        self.pending.drain(..used);
    }
}

impl VoiceModulator for Modulator {
    fn sample_rate(&self) -> u32 {
        RATE
    }

    fn modulate(&mut self, speech: &[f32], speech_rate: u32, out: &mut Vec<f32>) {
        self.speech_rate = speech_rate;
        let audio = self.rate.push(speech, speech_rate);
        self.pending.extend(audio.into_iter().map(to_i16));
        self.frames(out);
    }

    fn finish(&mut self, out: &mut Vec<f32>) {
        let tail = vec![0.0; self.speech_rate as usize / 50];
        let audio = self.rate.push(&tail, self.speech_rate);
        self.pending.extend(audio.into_iter().map(to_i16));
        let remainder = self.pending.len() % self.speech_frame;
        if remainder != 0 {
            self.pending.resize(self.pending.len() + self.speech_frame - remainder, 0);
        }
        self.frames(out);
        self.rate.reset();
        self.started = false;
    }
}
