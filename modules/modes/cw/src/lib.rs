//! CW (Morse) practice decoder: single-bin DFT envelope, adaptive threshold,
//! adaptive dit length. Intended for clean to moderately noisy signals.

mod keyer;

use shackstack_domain::module::*;
use std::collections::BTreeMap;

pub use keyer::synthesize;

const DEFAULT_WPM: f64 = 20.0;

const HOP_S: f64 = 0.005;
const WINDOW_S: f64 = 0.012;
/// Envelope amplitude below which nothing is keyed (about -30 dBFS).
const SQUELCH: f32 = 0.03;
/// Marks longer than this are carriers, not keying.
const MAX_MARK_S: f64 = 0.8;

pub struct CwProvider;

impl ModeProvider for CwProvider {
    fn manifest(&self) -> ModuleManifest {
        let mut manifest = ModuleManifest::receive(
            "shackstack.mode.cw",
            "CW",
            "Analog and CW",
            "Morse at the selected audio tone. Receive copies about 12-35 WPM.",
            ViewKind::Transcript,
        );
        manifest.capabilities.push("transmit".into());
        manifest.capabilities.push("hand_key".into());
        manifest.settings.push(SettingSpec {
            key: "wpm".into(),
            label: "Send speed (WPM)".into(),
            min: 5.0,
            max: 40.0,
            default: DEFAULT_WPM,
        });
        // Tones are picked well below the top of a voice passband.
        manifest.scope_hz = 1_500;
        // The CW sent from here is an audio tone, so the radio is on data USB.
        manifest.tuned(
            "data-usb",
            &[3_560_000, 7_030_000, 10_106_000, 14_060_000, 18_086_000, 21_060_000, 24_906_000, 28_060_000],
        )
    }

    fn prepare(
        &self,
        message: &str,
        audio_hz: f64,
        sample_rate: u32,
        settings: &BTreeMap<String, f64>,
    ) -> Result<Prepared, ModuleError> {
        if !(300.0..=1500.0).contains(&audio_hz) {
            return Err(ModuleError("The CW tone must be 300-1500 Hz.".into()));
        }
        if message.len() > 500 {
            return Err(ModuleError("Send 1-500 characters.".into()));
        }
        let wpm = settings.get("wpm").copied().unwrap_or(DEFAULT_WPM).clamp(5.0, 40.0);
        let samples = keyer::synthesize(message, audio_hz, wpm, sample_rate)
            .ok_or_else(|| ModuleError("Nothing to send, or a character has no Morse code.".into()))?;
        Ok(Prepared {
            message: message.to_uppercase(),
            samples,
            sample_rate,
            slot_s: None,
            start_offset_s: 0.0,
            bandwidth_hz: 150.0,
            occupied_hz: None,
        })
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        Ok(Box::new(CwSession::new(config, sink)))
    }
}

struct CwSession {
    rate: f64,
    tone: f64,
    sink: Sink,
    buffer: Vec<f32>,
    /// Source time of `buffer[0]`.
    buffer_start: f64,
    peak: f32,
    on: bool,
    pending: u8,
    run_s: f64,
    dit_s: f64,
    symbol: String,
    word_open: bool,
}

impl CwSession {
    fn new(config: SessionConfig, sink: Sink) -> Self {
        Self {
            rate: f64::from(config.sample_rate),
            tone: config.analysis_hz,
            sink,
            buffer: Vec::new(),
            buffer_start: 0.0,
            peak: 0.0,
            on: false,
            pending: 0,
            run_s: 0.0,
            dit_s: 0.06,
            symbol: String::new(),
            word_open: false,
        }
    }

    fn amplitude(&self, window: &[f32]) -> f32 {
        let w = std::f64::consts::TAU * self.tone / self.rate;
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for (i, &s) in window.iter().enumerate() {
            let phase = w * i as f64;
            re += f64::from(s) * phase.cos();
            im += f64::from(s) * phase.sin();
        }
        (2.0 * (re * re + im * im).sqrt() / window.len() as f64) as f32
    }

    fn step(&mut self, level: f32, at_s: f64) {
        self.peak = level.max(self.peak * 0.998);
        let threshold = (self.peak * if self.on { 0.4 } else { 0.55 }).max(SQUELCH);
        // Debounce: a change must hold for two hops.
        if (level > threshold) != self.on {
            self.pending += 1;
        } else {
            self.run_s += HOP_S * f64::from(self.pending + 1);
            self.pending = 0;
        }
        if self.pending >= 2 {
            if self.on {
                self.end_mark(self.run_s);
            }
            self.on = !self.on;
            self.run_s = HOP_S * f64::from(self.pending);
            self.pending = 0;
        }
        if !self.on {
            if !self.symbol.is_empty() && self.run_s > 2.0 * self.dit_s {
                let text = decode(&self.symbol).to_string();
                self.sink.emit(at_s, Output::Text { text });
                self.symbol.clear();
                self.word_open = true;
            }
            if self.word_open && self.run_s > 5.0 * self.dit_s {
                self.sink.emit(at_s, Output::Text { text: " ".into() });
                self.word_open = false;
            }
        }
    }

    fn end_mark(&mut self, duration: f64) {
        if duration > MAX_MARK_S {
            self.symbol.clear();
            return;
        }
        if duration < 0.015 {
            return;
        }
        let dah = duration > 2.0 * self.dit_s;
        let unit = if dah { duration / 3.0 } else { duration };
        self.dit_s = (0.75 * self.dit_s + 0.25 * unit).clamp(0.03, 0.12);
        if self.symbol.len() < 8 {
            self.symbol.push(if dah { '-' } else { '.' });
        }
    }

    fn reset(&mut self) {
        self.buffer.clear();
        self.symbol.clear();
        self.on = false;
        self.pending = 0;
        self.run_s = 0.0;
        self.peak = 0.0;
        self.word_open = false;
    }
}

impl ModeSession for CwSession {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        if self.buffer.is_empty() {
            self.buffer_start = start_s;
        }
        self.buffer.extend_from_slice(samples);
        let window = (WINDOW_S * self.rate) as usize;
        let hop = (HOP_S * self.rate) as usize;
        let mut offset = 0;
        while offset + window <= self.buffer.len() {
            let level = self.amplitude(&self.buffer[offset..offset + window]);
            let at = self.buffer_start + (offset + window) as f64 / self.rate;
            self.step(level, at);
            offset += hop;
        }
        self.buffer.drain(..offset);
        self.buffer_start += offset as f64 / self.rate;
    }

    fn gap(&mut self) {
        self.reset();
    }

    fn set_analysis_frequency(&mut self, hz: f64) {
        self.tone = hz;
        self.reset();
    }
}

const TABLE: &[(&str, char)] = &[
    (".-", 'A'),
    ("-...", 'B'),
    ("-.-.", 'C'),
    ("-..", 'D'),
    (".", 'E'),
    ("..-.", 'F'),
    ("--.", 'G'),
    ("....", 'H'),
    ("..", 'I'),
    (".---", 'J'),
    ("-.-", 'K'),
    (".-..", 'L'),
    ("--", 'M'),
    ("-.", 'N'),
    ("---", 'O'),
    (".--.", 'P'),
    ("--.-", 'Q'),
    (".-.", 'R'),
    ("...", 'S'),
    ("-", 'T'),
    ("..-", 'U'),
    ("...-", 'V'),
    (".--", 'W'),
    ("-..-", 'X'),
    ("-.--", 'Y'),
    ("--..", 'Z'),
    ("-----", '0'),
    (".----", '1'),
    ("..---", '2'),
    ("...--", '3'),
    ("....-", '4'),
    (".....", '5'),
    ("-....", '6'),
    ("--...", '7'),
    ("---..", '8'),
    ("----.", '9'),
    (".-.-.-", '.'),
    ("--..--", ','),
    ("..--..", '?'),
    ("-..-.", '/'),
    ("-...-", '='),
];

fn decode(symbol: &str) -> char {
    TABLE.iter().find(|(s, _)| *s == symbol).map_or('*', |(_, c)| *c)
}

fn encode(c: char) -> Option<&'static str> {
    TABLE.iter().find(|(_, known)| *known == c).map(|(s, _)| *s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::sync_channel;

    #[test]
    fn what_is_sent_reads_back_at_several_speeds() {
        for wpm in [15.0, 20.0, 30.0] {
            let audio = synthesize("cq cq de n0call k cq cq de n0call k", 700.0, wpm, 12_000).unwrap();
            let (tx, rx) = sync_channel(1024);
            let config = SessionConfig::new(12_000, 700.0);
            let mut session = CwProvider.create(config, Sink::new(0, tx)).unwrap();
            session.process(&audio, 0.0);
            session.process(&[0.0; 12_000], audio.len() as f64 / 12_000.0);
            let text: String = rx
                .try_iter()
                .filter_map(|t| match t.output {
                    Output::Text { text } => Some(text),
                    _ => None,
                })
                .collect();
            // The decoder starts near 20 WPM and garbles the first letters of much
            // faster sending while it adapts, so only the second call is compared.
            assert!(text.trim().ends_with("CQ CQ DE N0CALL K"), "{wpm} WPM: {text}");
        }
        assert!(synthesize("a_b", 700.0, 20.0, 12_000).is_none());
    }
}
