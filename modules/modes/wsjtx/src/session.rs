//! Gathers each UTC period and decodes it in the background, as soon as the
//! transmission in it can have ended.

use crate::helpers::{self, Work};
use crate::modes::{Kind, Mode};
use shackstack_domain::module::*;
use std::thread::JoinHandle;

const RATE: u32 = 12_000;

#[derive(Debug, PartialEq)]
pub struct Decode {
    pub snr_db: f32,
    pub dt_s: f32,
    pub freq_hz: f32,
    pub message: String,
}

/// A decode in progress: when to report it, the period's UTC, and the worker.
type Running = (f64, Option<String>, JoinHandle<Result<Vec<Decode>, ModuleError>>);

pub struct Session {
    mode: &'static Mode,
    rate: u32,
    origin: Option<f64>,
    center_hz: f64,
    period: i64,
    buffer: Vec<f32>,
    complete_from_start: bool,
    /// Decodes still running, oldest first, with the time to report them at.
    running: Vec<Running>,
    error: Option<String>,
    sink: Sink,
}

impl Session {
    pub fn new(mode: &'static Mode, config: &SessionConfig, sink: Sink) -> Result<Self, ModuleError> {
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
            error: None,
            sink,
        })
    }

    fn start_decode(&mut self, at_s: f64) {
        let kind = self.mode.kind;
        let enough = (kind.start_s() + kind.signal_s()).min(f64::from(kind.period_s())) * 0.8;
        if !self.complete_from_start || (self.buffer.len() as f64) < enough * f64::from(self.rate) {
            return;
        }
        let audio = std::mem::take(&mut self.buffer);
        let (rate, center) = (self.rate, self.center_hz);
        let utc = self.origin.map(|_| {
            let day = (self.period * i64::from(kind.period_s())).rem_euclid(86_400);
            format!("{:02}{:02}{:02}", day / 3600, day / 60 % 60, day % 60)
        });
        let worker = std::thread::spawn(move || decode(kind, &audio, rate, center));
        self.running.push((at_s, utc, worker));
    }

    /// Reports finished decodes; `wait` also waits for the unfinished ones.
    fn collect(&mut self, wait: bool) {
        while self.running.first().is_some_and(|(_, _, w)| wait || w.is_finished()) {
            let (at_s, utc, worker) = self.running.remove(0);
            match worker.join() {
                Ok(Ok(decodes)) => {
                    for d in decodes {
                        self.sink.emit(
                            at_s,
                            Output::Decode {
                                utc: utc.clone(),
                                dt_s: d.dt_s,
                                freq_hz: d.freq_hz,
                                score: 0,
                                snr_db: Some(d.snr_db),
                                caller: None,
                                message: d.message,
                            },
                        );
                    }
                }
                Ok(Err(e)) => self.error = Some(e.0),
                Err(_) => self.error = Some("The decoder thread failed.".into()),
            }
        }
    }
}

impl ModeSession for Session {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        self.collect(false);
        let rate = i64::from(self.rate);
        let length = i64::from(self.mode.kind.period_s()) * rate;
        let early = (self.mode.kind.decode_after_s() * rate as f64).round() as i64;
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
            // Once only for a period: what follows is gathered and dropped.
            if offset + n as i64 >= early {
                self.start_decode(start_s + (samples.len() - rest.len()) as f64 / rate as f64);
                self.complete_from_start = false;
            }
            if offset + n as i64 == length {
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

/// To 12 kHz 16-bit, which every WSJT-X decoder expects. Sound-card rates are
/// well above the decoders' band, so a short windowed-sinc filter serves.
fn to_12k(audio: &[f32], rate: u32) -> Vec<i16> {
    let step = f64::from(rate) / f64::from(RATE);
    let cutoff = (0.45 * f64::from(RATE.min(rate))) / f64::from(rate);
    let half = 8.0 / (2.0 * cutoff);
    let count = (audio.len() as f64 / step) as usize;
    let sample = |v: f64| (v * 32_000.0).clamp(-32_768.0, 32_767.0) as i16;
    if rate == RATE {
        return audio.iter().map(|&v| sample(f64::from(v))).collect();
    }
    (0..count)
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

fn wav(samples: &[i16]) -> Vec<u8> {
    let bytes = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(bytes as usize + 44);
    out.extend(b"RIFF");
    out.extend((bytes + 36).to_le_bytes());
    out.extend(b"WAVEfmt ");
    for v in [16u32, 0x0001_0001, RATE, RATE * 2, 0x0010_0002] {
        out.extend(v.to_le_bytes());
    }
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    out
}

pub fn decode(kind: Kind, audio: &[f32], rate: u32, center_hz: f64) -> Result<Vec<Decode>, ModuleError> {
    let work = Work::new()?;
    let dir = work.0.to_string_lossy().into_owned();
    let mut samples = to_12k(audio, rate);
    // The decoders read a whole period; silence fills what was not captured.
    samples.resize((kind.period_s() * RATE) as usize, 0);
    let io = |e: std::io::Error| ModuleError(format!("WSJT-X helper: {e}"));
    // The file name carries a time, which the decoders read back.
    let file = "000000_0000.wav";
    let center = format!("{:.0}", center_hz.clamp(200.0, 4000.0));
    let out = match kind {
        Kind::Msk144 => {
            let raw: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
            std::fs::write(work.0.join("period.raw"), raw).map_err(io)?;
            helpers::run("shackstack-msk144", &["period.raw", &dir], &work.0)?
        }
        Kind::Wspr => {
            std::fs::write(work.0.join(file), wav(&samples)).map_err(io)?;
            helpers::run("shackstack-wsprd", &["-a", &dir, "-f", "14.0956", file], &work.0)?
        }
        _ => {
            std::fs::write(work.0.join(file), wav(&samples)).map_err(io)?;
            let period = kind.period_s().to_string();
            let mut args = vec!["-a", &dir, "-t", &dir, "-p", &period, "-d", "3", "-f", &center];
            let letters = ["A", "B", "C", "D", "E", "F", "G"];
            match kind {
                Kind::Jt65(sub) => args.extend(["--jt65", "-b", letters[sub as usize]]),
                Kind::Jt9 => args.extend(["--jt9", "-L", "200", "-H", "4000"]),
                Kind::Jt4(sub) => args.extend(["--jt4", "-b", letters[sub as usize], "-F", "200"]),
                Kind::Q65 { submode, .. } => {
                    args.extend(["--q65", "-b", letters[submode as usize], "-F", "1000"])
                }
                Kind::Fst4 { .. } => args.extend(["--fst4", "-F", "200"]),
                Kind::Fst4w { .. } => args.extend(["--fst4w", "-F", "200"]),
                Kind::Msk144 | Kind::Wspr => unreachable!("handled above"),
            }
            args.push(file);
            helpers::run("shackstack-jt9", &args, &work.0)?
        }
    };
    Ok(out.lines().filter_map(|line| parse(kind, line)).collect())
}

/// One line of decoder output. WSJT-X's columns are time, SNR, DT, frequency,
/// a mode mark (or, for WSPR, the drift), then the message.
fn parse(kind: Kind, line: &str) -> Option<Decode> {
    let mut words = line.split_whitespace();
    let time = words.next()?;
    if !(4..=6).contains(&time.len()) || !time.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let snr_db = words.next()?.parse().ok()?;
    let dt_s = words.next()?.parse().ok()?;
    let mut freq_hz: f32 = words.next()?.parse().ok()?;
    if kind == Kind::Wspr {
        // Reported in MHz against the dial given above.
        freq_hz = ((f64::from(freq_hz) - 14.0956) * 1e6).round() as f32;
    }
    words.next()?;
    let message = words.collect::<Vec<_>>();
    // Trailing decoder notes (such as "q0" or "a2") are not part of the message.
    let note = |w: &&str| w.len() <= 3 && w.starts_with(['q', 'a', 'f', 'd']);
    let end = message.len() - message.iter().rev().take_while(|w| note(w)).count();
    let message = message[..end].join(" ");
    (!message.is_empty()).then_some(Decode { snr_db, dt_s, freq_hz, message })
}
