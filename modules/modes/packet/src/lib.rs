//! AX.25 packet with APRS payloads: 1200 baud AFSK (Bell 202) on FM, 300 baud
//! FSK on HF, and 9600 baud G3RUH over flat FM data audio.

pub mod ax25;
mod compose;
mod g3ruh;
mod hdlc;
mod hf;

use ax25::{Aprs, Frame};
pub use compose::{acknowledgement, compose};
pub use g3ruh::{synthesize_9600, G3ruhDemodulator, G3RUH_MIN_RATE};
use hdlc::Deframer;
pub use hf::{synthesize_300, HfDemodulator, HF_CENTRE};
use shackstack_domain::module::*;
use std::f64::consts::TAU;

const BAUD: f64 = 1200.0;
const MARK: f64 = 1200.0;
const SPACE: f64 = 2200.0;

/// Emits what a received frame means: the monitor line, and a message if it is one.
pub fn outputs(frame: &Frame) -> Vec<Output> {
    let mut out = vec![Output::Text { text: format!("{}\n", ax25::monitor(frame)) }];
    match ax25::aprs_frame(frame) {
        Some(Aprs::Message { to, body, id }) => out.push(Output::Message {
            from: frame.source.clone(),
            to,
            body,
            transport: "APRS".into(),
            number: id,
        }),
        Some(Aprs::Position { lat, lon, .. }) => {
            out.push(Output::Position { station: frame.source.clone(), lat, lon })
        }
        // Acknowledgements stay on the monitor; they are not inbox messages.
        Some(Aprs::Ack { .. } | Aprs::Reject { .. }) | None => {}
    }
    out
}

pub fn synthesize(body: &[u8], rate: u32) -> Vec<f32> {
    let per = f64::from(rate) / BAUD;
    let mut out = Vec::new();
    let (mut phase, mut mark) = (0.0f64, true);
    for (n, bit) in hdlc::bits(body, 40).iter().enumerate() {
        // NRZI: a zero changes tone.
        if *bit == 0 {
            mark = !mark;
        }
        let hz = if mark { MARK } else { SPACE };
        while (out.len() as f64) < (n + 1) as f64 * per {
            phase = (phase + TAU * hz / f64::from(rate)) % TAU;
            out.push((0.5 * phase.sin()) as f32);
        }
    }
    out
}

/// Demodulates and deframes a sample stream.
pub struct Demodulator {
    rate: f64,
    history: Vec<f32>,
    at: usize,
    n: u64,
    /// Clock recovery position within a bit, 0..1.
    clock: f64,
    level: bool,
    last_sampled: bool,
    deframer: Deframer,
}

impl Demodulator {
    pub fn new(rate: u32) -> Self {
        let window = (f64::from(rate) / BAUD).round() as usize;
        Self {
            rate: f64::from(rate),
            history: vec![0.0; window.max(1)],
            at: 0,
            n: 0,
            clock: 0.0,
            level: true,
            last_sampled: true,
            deframer: Deframer::default(),
        }
    }

    fn energy(&self, hz: f64) -> f64 {
        let (mut i, mut q) = (0.0, 0.0);
        let len = self.history.len();
        for k in 0..len {
            let s = f64::from(self.history[(self.at + k) % len]);
            let p = TAU * hz * k as f64 / self.rate;
            i += s * p.cos();
            q += s * p.sin();
        }
        i * i + q * q
    }

    /// Returns a frame body (check sequence verified and removed).
    pub fn push(&mut self, sample: f32) -> Option<Vec<u8>> {
        self.history[self.at] = sample;
        self.at = (self.at + 1) % self.history.len();
        self.n += 1;
        let level = self.energy(MARK) >= self.energy(SPACE);
        self.clock += BAUD / self.rate;
        if level != self.level {
            // Transitions belong half a bit away from the sampling instant.
            self.clock -= (self.clock - 0.5) * 0.3;
            self.level = level;
        }
        // Sample mid-bit.
        if self.clock < 1.0 {
            return None;
        }
        self.clock -= 1.0;
        let bit = u8::from(level == self.last_sampled);
        self.last_sampled = level;
        self.deframer.bit(bit)
    }
}

/// Every packet speed, for registration.
pub fn providers() -> Vec<Box<dyn ModeProvider>> {
    vec![Box::new(PacketProvider), Box::new(Packet300Provider), Box::new(Packet9600Provider)]
}

/// 1200 baud AFSK.
pub struct PacketProvider;
/// 300 baud HF packet.
pub struct Packet300Provider;
/// 9600 baud G3RUH.
pub struct Packet9600Provider;

enum Modem {
    Vhf(Demodulator),
    Hf(HfDemodulator),
    Data(G3ruhDemodulator),
}

impl Modem {
    fn push(&mut self, sample: f32) -> Option<Vec<u8>> {
        match self {
            Modem::Vhf(d) => d.push(sample),
            Modem::Hf(d) => d.push(sample),
            Modem::Data(d) => d.push(sample),
        }
    }
}

#[derive(Clone, Copy)]
enum Speed {
    Vhf,
    Hf,
    Data,
}

struct Session {
    speed: Speed,
    modem: Modem,
    rate: u32,
    centre: f64,
    sink: Sink,
}

impl Session {
    fn modem(speed: Speed, rate: u32, centre: f64) -> Modem {
        match speed {
            Speed::Vhf => Modem::Vhf(Demodulator::new(rate)),
            Speed::Hf => Modem::Hf(HfDemodulator::new(rate, centre)),
            Speed::Data => Modem::Data(G3ruhDemodulator::new(rate)),
        }
    }

    fn open(speed: Speed, config: &SessionConfig, sink: Sink) -> Box<dyn ModeSession> {
        let rate = config.sample_rate;
        let centre = hf_centre(config.analysis_hz);
        Box::new(Session { speed, modem: Self::modem(speed, rate, centre), rate, centre, sink })
    }
}

fn hf_centre(hz: f64) -> f64 {
    if (400.0..=3_000.0).contains(&hz) {
        hz
    } else {
        HF_CENTRE
    }
}

impl ModeSession for Session {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        for (k, &s) in samples.iter().enumerate() {
            let Some(body) = self.modem.push(s) else { continue };
            let Some(frame) = ax25::parse(&body) else { continue };
            for output in outputs(&frame) {
                self.sink.emit(start_s + k as f64 / f64::from(self.rate), output);
            }
        }
    }

    fn set_analysis_frequency(&mut self, hz: f64) {
        let centre = hf_centre(hz);
        if matches!(self.speed, Speed::Hf) && centre != self.centre {
            self.centre = centre;
            self.modem = Self::modem(self.speed, self.rate, centre);
        }
    }

    fn gap(&mut self) {
        self.modem = Self::modem(self.speed, self.rate, self.centre);
    }
}

fn manifest(id: &str, name: &str, description: &str) -> ModuleManifest {
    let mut m = ModuleManifest::receive(id, name, "Packet", description, ViewKind::Transcript);
    // Numbered APRS messages can be acknowledged in these modes.
    m.capabilities.extend(["transmit".into(), "aprs".into()]);
    m
}

/// Builds the frame `message` asks for and the audio `modulate` makes of it.
fn prepared(
    message: &str,
    path: &[&str],
    sample_rate: u32,
    bandwidth_hz: f64,
    occupied_hz: Option<(f64, f64)>,
    modulate: impl FnOnce(&[u8], u32) -> Vec<f32>,
) -> Result<Prepared, ModuleError> {
    let frame = compose(message, path)?;
    let body = ax25::encode(&frame)
        .ok_or_else(|| ModuleError("A callsign or path entry is not a valid AX.25 address.".into()))?;
    Ok(Prepared {
        message: ax25::monitor(&frame),
        samples: modulate(&body, sample_rate),
        sample_rate,
        slot_s: None,
        start_offset_s: 0.0,
        bandwidth_hz,
        occupied_hz,
    })
}

type Settings = std::collections::BTreeMap<String, f64>;

impl ModeProvider for PacketProvider {
    fn manifest(&self) -> ModuleManifest {
        // North American APRS and the usual 2 m alternates.
        manifest(
            "shackstack.mode.packet1200",
            "Packet 1200 / APRS",
            "AFSK 1200 AX.25 UI frames with APRS positions and messages.",
        )
        .tuned("data-fm", &[144_390_000, 145_010_000, 145_825_000])
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        Ok(Session::open(Speed::Vhf, &config, sink))
    }

    /// `message` is `SOURCE>DEST[,PATH]:info`, or an APRS message written as
    /// `SOURCE @ADDRESSEE text`.
    fn prepare(
        &self,
        message: &str,
        _audio_hz: f64,
        sample_rate: u32,
        _settings: &Settings,
    ) -> Result<Prepared, ModuleError> {
        prepared(message, &["WIDE1-1", "WIDE2-1"], sample_rate, SPACE - MARK + BAUD, None, synthesize)
    }
}

impl ModeProvider for Packet300Provider {
    fn manifest(&self) -> ModuleManifest {
        manifest(
            "shackstack.mode.packet300",
            "Packet 300 HF",
            "300 baud, 200 Hz shift AX.25 on SSB, centered on the selected audio frequency \
             (1700 Hz is usual).",
        )
        .tuned("data-usb", &[10_147_600, 14_105_000])
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        Ok(Session::open(Speed::Hf, &config, sink))
    }

    fn prepare(
        &self,
        message: &str,
        audio_hz: f64,
        sample_rate: u32,
        _settings: &Settings,
    ) -> Result<Prepared, ModuleError> {
        let centre = hf_centre(audio_hz);
        // `audio_hz` is the centre of the pair of tones.
        let width = hf::SHIFT + hf::BAUD;
        let band = Some((centre - width / 2.0, centre + width / 2.0));
        prepared(message, &[], sample_rate, width, band, |body, rate| synthesize_300(body, rate, centre))
    }
}

impl ModeProvider for Packet9600Provider {
    fn manifest(&self) -> ModuleManifest {
        let mut wide = manifest(
            "shackstack.mode.packet9600",
            "Packet 9600 G3RUH",
            "9600 baud AX.25. Needs flat FM data audio (discriminator out, direct modulator in) \
             sampled at 48 kHz; microphone and speaker audio will not work.",
        );
        // Flat data audio runs far above a voice passband.
        wide.scope_hz = 10_000;
        wide.tuned("data-fm", &[145_825_000])
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        if config.sample_rate < G3RUH_MIN_RATE {
            return Err(ModuleError(format!(
                "9600 baud needs flat data audio sampled at 38400 Hz or more; this source is {} Hz.",
                config.sample_rate
            )));
        }
        Ok(Session::open(Speed::Data, &config, sink))
    }

    /// The audio is made at 48 kHz when the requested rate is too low to carry it.
    fn prepare(
        &self,
        message: &str,
        _audio_hz: f64,
        sample_rate: u32,
        _settings: &Settings,
    ) -> Result<Prepared, ModuleError> {
        let rate = if sample_rate < G3RUH_MIN_RATE { 48_000 } else { sample_rate };
        // An FM carrier's width around the dial, not an audio offset from it.
        prepared(message, &[], rate, g3ruh::BAUD, Some((-10_000.0, 10_000.0)), synthesize_9600)
    }
}
