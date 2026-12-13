//! Gathers each UTC period at 12 kHz, decodes it in the background and joins
//! the frames into messages.

use crate::assembly::Assembler;
use crate::ffi::{self, Raw};
use crate::submode::{Submode, LOW_QUALITY};
use crate::varicode::{self, Content, LAST};
use shackstack_domain::module::*;
use std::thread::JoinHandle;

const RATE: u32 = 12_000;
/// The audio range searched.
const LOW_HZ: i32 = 200;
const HIGH_HZ: i32 = 4000;

/// A decode in progress: when to report it, the period's start on the source
/// clock, its UTC, and the worker.
type Running = (f64, f64, Option<String>, JoinHandle<Result<Vec<Raw>, String>>);

pub struct Session {
    mode: &'static Submode,
    rate: u32,
    origin: Option<f64>,
    center_hz: f64,
    period: i64,
    buffer: Vec<f32>,
    complete_from_start: bool,
    running: Vec<Running>,
    assembler: Assembler,
    error: Option<String>,
    sink: Sink,
}

impl Session {
    pub fn new(mode: &'static Submode, config: &SessionConfig, sink: Sink) -> Result<Self, ModuleError> {
        if config.sample_rate == 0 {
            return Err(ModuleError("No sample rate.".into()));
        }
        Ok(Self {
            mode,
            rate: config.sample_rate,
            origin: config.utc_origin_s,
            center_hz: config.analysis_hz,
            period: 0,
            buffer: Vec::new(),
            complete_from_start: false,
            running: Vec::new(),
            assembler: Assembler::new(f64::from(mode.period_s), mode.tolerance_hz),
            error: None,
            sink,
        })
    }

    fn start_decode(&mut self, at_s: f64) {
        let mode = self.mode;
        let enough = (mode.delay_s + mode.signal_s()) * 0.8;
        if !self.complete_from_start || (self.buffer.len() as f64) < enough * f64::from(self.rate) {
            return;
        }
        let audio = std::mem::take(&mut self.buffer);
        let (rate, near) = (self.rate, self.center_hz as i32);
        let start = self.period as f64 * f64::from(mode.period_s);
        let utc = self.origin.map(|_| {
            let day = (self.period * i64::from(mode.period_s)).rem_euclid(86_400);
            format!("{:02}{:02}{:02}", day / 3600, day / 60 % 60, day % 60)
        });
        let worker = std::thread::spawn(move || {
            let mut samples = to_12k(&audio, rate);
            samples.resize((mode.period_s * RATE) as usize, 0);
            // Pure silence has no noise floor to measure against.
            if samples.iter().all(|&s| s == 0) {
                return Ok(Vec::new());
            }
            ffi::decode(mode.number, &samples, LOW_HZ, HIGH_HZ, near)
        });
        self.running.push((at_s, start, utc, worker));
    }

    /// Reports finished decodes; `wait` also waits for the unfinished ones.
    fn collect(&mut self, wait: bool) {
        while self.running.first().is_some_and(|r| wait || r.3.is_finished()) {
            let (at_s, start, utc, worker) = self.running.remove(0);
            match worker.join() {
                Ok(Ok(mut found)) => {
                    found.sort_by(|a, b| a.freq_hz.total_cmp(&b.freq_hz));
                    for raw in found {
                        self.report(at_s, start, utc.clone(), &raw);
                    }
                }
                Ok(Err(e)) => self.error = Some(format!("JS8 decoder: {e}")),
                Err(_) => self.error = Some("The decoder thread failed.".into()),
            }
        }
    }

    fn report(&mut self, at_s: f64, start: f64, utc: Option<String>, raw: &Raw) {
        let Some(content) = varicode::unpack(&raw.frame, raw.bits) else { return };
        let message = self.assembler.frame(start, raw.freq_hz, raw.bits, &content);
        let doubtful = raw.quality < LOW_QUALITY;
        let row = |message: String, caller: Option<String>| Output::Decode {
            utc: utc.clone(),
            dt_s: raw.dt_s,
            freq_hz: raw.freq_hz,
            score: 0,
            snr_db: Some(raw.snr_db as f32),
            caller,
            message,
        };
        let mut text = content.text().trim_end().to_string();
        if raw.bits & LAST != 0 {
            text.push_str(" ♢");
        }
        if doubtful {
            text = format!("[{text}]");
        }
        let caller = match &content {
            Content::Beacon { call, .. } if !doubtful => Some(call.clone()),
            _ => None,
        };
        self.sink.emit(at_s, row(text, caller));
        if doubtful {
            return;
        }
        let position = |station: &str, grid: &str| {
            if let Some((lat, lon)) = varicode::grid_centre(grid) {
                self.sink.emit(at_s, Output::Position { station: station.to_string(), lat, lon });
            }
        };
        if let Content::Beacon { call, grid, cq } = &content {
            position(call, grid);
            // A heartbeat stands alone; the station may acknowledge it.
            if cq.is_none() {
                self.sink.emit(
                    at_s,
                    Output::Message {
                        from: call.clone(),
                        to: "@HB".into(),
                        body: format!("HEARTBEAT {grid}").trim_end().to_string(),
                        transport: "js8".into(),
                        number: None,
                    },
                );
            }
        }
        let Some(m) = message else { return };
        if let Some(rest) = m.body.strip_prefix("GRID ") {
            position(&m.from, rest.get(..4).unwrap_or(""));
        }
        if m.frames > 1 {
            self.sink.emit(at_s, row(format!("{} ♢", m.line), None));
        }
        if !m.to.is_empty() {
            self.sink.emit(
                at_s,
                Output::Message {
                    from: m.from,
                    to: m.to,
                    body: m.body,
                    transport: "js8".into(),
                    number: None,
                },
            );
        }
    }
}

impl ModeSession for Session {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        self.collect(false);
        let rate = i64::from(self.rate);
        let length = i64::from(self.mode.period_s) * rate;
        let mut index = ((self.origin.unwrap_or(0.0) + start_s) * rate as f64).round() as i64;
        let mut rest = samples;
        while !rest.is_empty() {
            let period = index.div_euclid(length);
            let offset = index.rem_euclid(length);
            if period != self.period || self.buffer.is_empty() {
                self.start_decode(start_s);
                self.period = period;
                self.buffer.clear();
                // A period joined more than half a second late is not decoded.
                self.complete_from_start = offset <= rate / 2;
                if self.complete_from_start {
                    self.buffer.resize(offset as usize, 0.0);
                }
            }
            let n = ((length - offset) as usize).min(rest.len());
            self.buffer.extend_from_slice(&rest[..n]);
            rest = &rest[n..];
            index += n as i64;
            if offset + n as i64 == length {
                self.start_decode(start_s + (samples.len() - rest.len()) as f64 / rate as f64);
                self.complete_from_start = false;
                self.buffer.clear();
            }
        }
    }

    fn set_analysis_frequency(&mut self, hz: f64) {
        self.center_hz = hz;
    }

    fn source_ended(&mut self, at_s: f64) {
        self.start_decode(at_s);
        self.complete_from_start = false;
        self.collect(true);
    }

    fn gap(&mut self) {
        self.buffer.clear();
        self.complete_from_start = false;
    }

    fn fault(&self) -> Option<String> {
        self.error.clone()
    }
}

/// To 12 kHz 16-bit with a windowed-sinc filter.
fn to_12k(audio: &[f32], rate: u32) -> Vec<i16> {
    let sample = |v: f64| (v * 32_000.0).clamp(-32_768.0, 32_767.0) as i16;
    if rate == RATE {
        return audio.iter().map(|&v| sample(f64::from(v))).collect();
    }
    let step = f64::from(rate) / f64::from(RATE);
    let cutoff = 0.45 * f64::from(RATE.min(rate)) / f64::from(rate);
    let half = 8.0 / (2.0 * cutoff);
    (0..(audio.len() as f64 / step) as usize)
        .map(|n| {
            let t = n as f64 * step;
            let first = (t - half).ceil().max(0.0) as usize;
            let last = ((t + half) as usize).min(audio.len().saturating_sub(1));
            let mut sum = 0.0;
            for (k, &v) in audio.iter().enumerate().take(last + 1).skip(first) {
                let x = k as f64 - t;
                let a = std::f64::consts::TAU * cutoff * x;
                let sinc = if a.abs() < 1e-9 { 1.0 } else { a.sin() / a };
                let window = 0.5 + 0.5 * (std::f64::consts::PI * x / half).cos();
                sum += f64::from(v) * 2.0 * cutoff * sinc * window;
            }
            sample(sum)
        })
        .collect()
}
