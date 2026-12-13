//! RTTY: ITA2, one start bit, five data bits, 1.5 stop bits, AFSK. The mark
//! tone is the selected frequency and space is `shift` above it, unless reversed.

use shackstack_domain::module::*;
use std::f64::consts::TAU;

const LTRS: u8 = 0x1F;
const FIGS: u8 = 0x1B;
/// ITA2 by code value: (letters, figures). US figures variant.
const TABLE: [(char, char); 32] = [
    ('\0', '\0'),
    ('E', '3'),
    ('\n', '\n'),
    ('A', '-'),
    (' ', ' '),
    ('S', '\''),
    ('I', '8'),
    ('U', '7'),
    ('\r', '\r'),
    ('D', '$'),
    ('R', '4'),
    ('J', '\x07'),
    ('N', ','),
    ('F', '!'),
    ('C', ':'),
    ('K', '('),
    ('T', '5'),
    ('Z', '"'),
    ('L', ')'),
    ('W', '2'),
    ('H', '#'),
    ('Y', '6'),
    ('P', '0'),
    ('Q', '1'),
    ('O', '9'),
    ('B', '?'),
    ('G', '&'),
    ('\0', '\0'),
    ('M', '.'),
    ('X', '/'),
    ('V', ';'),
    ('\0', '\0'),
];

pub fn encode(text: &str) -> Option<Vec<u8>> {
    let mut codes = vec![LTRS, LTRS];
    let mut figures = false;
    for c in text.chars().map(|c| c.to_ascii_uppercase()) {
        if c == ' ' || c == '\n' {
            codes.push(if c == ' ' { 4 } else { 2 });
            continue;
        }
        let (value, need) = (1..31u8).find_map(|v| {
            let (l, f) = TABLE[usize::from(v)];
            (v != LTRS && v != FIGS).then_some(())?;
            if l == c {
                Some((v, false))
            } else {
                (f == c).then_some((v, true))
            }
        })?;
        if need != figures {
            figures = need;
            codes.push(if figures { FIGS } else { LTRS });
        }
        codes.push(value);
        // Receivers that unshift on space need the figures shift repeated.
    }
    codes.push(4);
    Some(codes)
}

pub fn synthesize(text: &str, mark_hz: f64, shift: f64, baud: f64, rate: u32) -> Option<Vec<f32>> {
    let per = f64::from(rate) / baud;
    // (is mark, length in bits)
    let mut cells: Vec<(bool, f64)> = vec![(true, 8.0)];
    let mut figures = false;
    for code in encode(text)? {
        figures = match code {
            FIGS => true,
            LTRS => false,
            _ => figures,
        };
        cells.push((false, 1.0));
        cells.extend((0..5).map(|b| (code >> b & 1 == 1, 1.0)));
        cells.push((true, 1.5));
        // Unshift-on-space: restate the figures shift after a space.
        if code == 4 && figures {
            cells.push((false, 1.0));
            cells.extend((0..5).map(|b| (FIGS >> b & 1 == 1, 1.0)));
            cells.push((true, 1.5));
        }
    }
    cells.push((true, 8.0));
    let mut out = Vec::new();
    let (mut phase, mut edge) = (0.0f64, 0.0f64);
    for (mark, length) in cells {
        edge += length * per;
        let hz = if mark { mark_hz } else { mark_hz + shift };
        while (out.len() as f64) < edge {
            phase = (phase + TAU * hz / f64::from(rate)) % TAU;
            out.push((0.5 * phase.sin()) as f32);
        }
    }
    Some(out)
}

/// Sliding one-bit integrator at a tone.
struct Tone {
    history: Vec<(f64, f64)>,
    at: usize,
    sum: (f64, f64),
    phase: f64,
}

impl Tone {
    fn new(len: usize) -> Self {
        Self { history: vec![(0.0, 0.0); len.max(1)], at: 0, sum: (0.0, 0.0), phase: 0.0 }
    }

    fn push(&mut self, s: f64, step: f64) -> f64 {
        self.phase = (self.phase + step) % TAU;
        let v = (s * self.phase.cos(), s * self.phase.sin());
        let old = std::mem::replace(&mut self.history[self.at], v);
        self.at = (self.at + 1) % self.history.len();
        self.sum = (self.sum.0 + v.0 - old.0, self.sum.1 + v.1 - old.1);
        self.sum.0.hypot(self.sum.1) * 2.0 / self.history.len() as f64
    }
}

pub struct RttySession {
    rate: f64,
    per: f64,
    mark_hz: f64,
    shift: f64,
    reverse: bool,
    squelch: f64,
    sink: Sink,
    mark: Tone,
    space: Tone,
    /// Samples into the current character, if inside one.
    position: Option<f64>,
    bits: u8,
    next_bit: u32,
    previous_mark: bool,
    figures: bool,
}

impl RttySession {
    pub fn new(config: &SessionConfig, baud: f64, sink: Sink) -> Self {
        let rate = f64::from(config.sample_rate);
        let per = rate / baud;
        Self {
            rate,
            per,
            mark_hz: config.analysis_hz,
            shift: config.setting("shift", 170.0),
            reverse: config.setting("reverse", 0.0) > 0.5,
            squelch: config.setting("squelch", 0.02),
            sink,
            mark: Tone::new(per as usize),
            space: Tone::new(per as usize),
            position: None,
            bits: 0,
            next_bit: 0,
            previous_mark: true,
            figures: false,
        }
    }

    fn character(&mut self, code: u8, at_s: f64) {
        match code {
            LTRS => self.figures = false,
            FIGS => self.figures = true,
            _ => {
                let (l, f) = TABLE[usize::from(code & 31)];
                let c = if self.figures { f } else { l };
                if code == 4 {
                    self.figures = false;
                }
                if c != '\0' && c != '\r' && c != '\x07' {
                    self.sink.emit(at_s, Output::Text { text: c.to_string() });
                }
            }
        }
    }
}

impl ModeSession for RttySession {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        let mark_step = TAU * self.mark_hz / self.rate;
        let space_step = TAU * (self.mark_hz + self.shift) / self.rate;
        for (k, &s) in samples.iter().enumerate() {
            let mut m = self.mark.push(f64::from(s), mark_step);
            let mut p = self.space.push(f64::from(s), space_step);
            if self.reverse {
                std::mem::swap(&mut m, &mut p);
            }
            let is_mark = m >= p;
            let strong = m.max(p) > self.squelch;
            match self.position {
                None => {
                    // The integrator lags half a bit, so this is mid-transition of a start bit.
                    if strong && self.previous_mark && !is_mark {
                        self.position = Some(0.0);
                        self.bits = 0;
                        self.next_bit = 0;
                    }
                }
                Some(position) => {
                    let position = position + 1.0;
                    self.position = Some(position);
                    // Sample each cell where the integrator covers it exactly.
                    let target = (f64::from(self.next_bit) + 0.5) * self.per;
                    if position >= target {
                        match self.next_bit {
                            0 if is_mark => self.position = None, // noise, not a start bit
                            0 => {}
                            1..=5 => self.bits |= u8::from(is_mark) << (self.next_bit - 1),
                            _ => {
                                if is_mark && strong {
                                    self.character(self.bits, start_s + k as f64 / self.rate);
                                }
                                self.position = None;
                            }
                        }
                        self.next_bit += 1;
                    }
                }
            }
            self.previous_mark = is_mark;
        }
    }

    fn set_analysis_frequency(&mut self, hz: f64) {
        self.mark_hz = hz;
        self.gap();
    }

    fn gap(&mut self) {
        self.position = None;
        self.figures = false;
        self.previous_mark = true;
    }
}
