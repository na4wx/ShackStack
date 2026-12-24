//! FT8 and FT4. Collects each UTC slot and decodes it with ft8_lib, and
//! generates transmit audio (which only the engine's coordinator may key).

mod ffi;
mod gfsk;
mod multipass;
mod sequence;
mod snr;

pub use ffi::{encode, Calls, Decode};
pub use gfsk::synthesize;
pub use multipass::decode;
pub use sequence::Sequence;
use shackstack_domain::module::*;
pub use snr::{estimate as estimate_snr, Floor};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Protocol {
    Ft8,
    Ft4,
}

struct Timing {
    slot_ms: i64,
    /// A slot entered later than this is discarded.
    late_s: f64,
    /// Audio needed to attempt a decode when the source ends mid-slot.
    min_at_end_s: f64,
    /// Subtracted from ft8_lib's time to report DT against the nominal 0.5 s start.
    /// Includes its one-symbol analysis delay (see tests/reference.rs).
    nominal_start_s: f32,
}

impl Protocol {
    fn timing(self) -> Timing {
        match self {
            Self::Ft8 => Timing { slot_ms: 15_000, late_s: 0.5, min_at_end_s: 12.6, nominal_start_s: 0.66 },
            Self::Ft4 => Timing { slot_ms: 7_500, late_s: 0.3, min_at_end_s: 5.1, nominal_start_s: 0.55 },
        }
    }

    fn ft4(self) -> bool {
        self == Self::Ft4
    }
}

pub struct FtxProvider(pub Protocol);

/// Contests whose exchange is the four-character grid, which the standard
/// message carries. Field Day, RTTY Roundup, EU VHF and WW Digi's other forms
/// use message types ft8_lib cannot pack or unpack.
const GRID_CONTESTS: [&str; 3] = ["ARRL-VHF-JAN", "ARRL-VHF-JUN", "ARRL-VHF-SEP"];

impl ModeProvider for FtxProvider {
    fn contest_exchange(
        &self,
        contest: &str,
        call: &str,
        grid: &str,
        partner: Option<&str>,
    ) -> Result<Box<dyn Exchange>, ModuleError> {
        if !GRID_CONTESTS.iter().any(|c| c.eq_ignore_ascii_case(contest)) {
            return Err(ModuleError(format!(
                "No FT8/FT4 sequence for {contest}: only grid-exchange contests (ARRL VHF) can be sent."
            )));
        }
        if grid.trim().len() < 4 {
            return Err(ModuleError("Set your grid locator first; it is the exchange.".into()));
        }
        Sequence::contest(call, grid, partner)
            .map(|s| Box::new(s) as Box<dyn Exchange>)
            .ok_or_else(|| ModuleError("Set your callsign first.".into()))
    }

    fn exchange(&self, call: &str, grid: &str, partner: Option<&str>) -> Option<Box<dyn Exchange>> {
        Sequence::new(call, grid, partner).map(|s| Box::new(s) as Box<dyn Exchange>)
    }

    /// Measured with ft8_lib on noise from -12 to +10 dB: nearly all decode with 3 s (FT8) or 1.25 s
    /// (FT4) missing, some up to this, none beyond it.
    fn late_start_s(&self) -> f64 {
        match self.0 {
            Protocol::Ft8 => 5.0,
            Protocol::Ft4 => 2.0,
        }
    }

    fn manifest(&self) -> ModuleManifest {
        let (id, name, description) = match self.0 {
            Protocol::Ft8 => ("shackstack.mode.ft8", "FT8", "15 s slots, 200-3000 Hz."),
            Protocol::Ft4 => {
                ("shackstack.mode.ft4", "FT4", "7.5 s slots, 200-3000 Hz. Not independently verified.")
            }
        };
        let mut manifest = ModuleManifest::receive(id, name, "Weak signal", description, ViewKind::Decodes);
        manifest.capabilities.extend(["transmit".into(), "slotted".into(), "exchange".into()]);
        manifest.period_s = Some(self.0.timing().slot_ms as f64 / 1000.0);
        let dials: &[u64] = match self.0 {
            Protocol::Ft8 => &[
                1_840_000,
                3_573_000,
                5_357_000,
                7_074_000,
                10_136_000,
                14_074_000,
                18_100_000,
                21_074_000,
                24_915_000,
                28_074_000,
                50_313_000,
                144_174_000,
            ],
            Protocol::Ft4 => &[
                3_575_000, 7_047_500, 10_140_000, 14_080_000, 18_104_000, 21_140_000, 24_919_000, 28_180_000,
                50_318_000,
            ],
        };
        manifest.tuned("data-usb", dials)
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        Ok(Box::new(Session {
            protocol: self.0,
            rate: config.sample_rate,
            origin: config.utc_origin_s,
            calls: Calls::new(),
            slot: 0,
            buffer: Vec::new(),
            complete_from_start: false,
            sink,
        }))
    }

    fn prepare(
        &self,
        message: &str,
        audio_hz: f64,
        sample_rate: u32,
        _settings: &std::collections::BTreeMap<String, f64>,
    ) -> Result<Prepared, ModuleError> {
        if !(200.0..=2900.0).contains(&audio_hz) {
            return Err(ModuleError("Transmit audio frequency must be 200-2900 Hz.".into()));
        }
        let (canonical, tones) = encode(&message.to_ascii_uppercase(), self.0.ft4())
            .ok_or_else(|| ModuleError("That message cannot be sent in this mode.".into()))?;
        Ok(Prepared {
            message: canonical,
            samples: synthesize(&tones, self.0.ft4(), audio_hz, sample_rate),
            sample_rate,
            slot_s: Some(self.0.timing().slot_ms as f64 / 1000.0),
            start_offset_s: 0.5,
            bandwidth_hz: if self.0.ft4() { 90.0 } else { 50.0 },
            occupied_hz: None,
        })
    }
}

/// The calling station of a CQ: `CQ [modifier] CALL [GRID]`.
fn caller(message: &str) -> Option<String> {
    let mut words = message.split_whitespace();
    if words.next()? != "CQ" {
        return None;
    }
    words
        .take(2)
        .find(|w| {
            w.len() >= 3
                && w.bytes().any(|b| b.is_ascii_digit())
                && w.bytes().any(|b| b.is_ascii_alphabetic())
        })
        .map(String::from)
}

struct Session {
    protocol: Protocol,
    rate: u32,
    /// UTC of source time zero. Without it the source is assumed to start on a slot boundary.
    origin: Option<f64>,
    calls: Box<Calls>,
    slot: i64,
    buffer: Vec<f32>,
    complete_from_start: bool,
    sink: Sink,
}

impl Session {
    fn finish_slot(&mut self, at_s: f64) {
        if !self.complete_from_start || self.buffer.is_empty() {
            return;
        }
        let timing = self.protocol.timing();
        let Some(mut found) = decode(&self.buffer, self.rate, self.protocol.ft4(), &mut self.calls) else {
            let fields = vec![Field { label: "Decoder".into(), value: "unsupported sample rate".into() }];
            self.sink.emit(at_s, Output::Measurements { fields });
            return;
        };
        found.sort_by(|a, b| a.freq_hz.total_cmp(&b.freq_hz));
        let utc = self.origin.map(|_| {
            let day = (self.slot * timing.slot_ms / 1000).rem_euclid(86_400);
            format!("{:02}{:02}{:02}", day / 3600, day / 60 % 60, day % 60)
        });
        let floor = Floor::new(&self.buffer, self.rate, self.protocol.ft4());
        for d in found {
            self.sink.emit(
                at_s,
                Output::Decode {
                    utc: utc.clone(),
                    dt_s: d.time_s - timing.nominal_start_s,
                    freq_hz: d.freq_hz,
                    score: d.score,
                    snr_db: estimate_snr(&self.buffer, self.rate, self.protocol.ft4(), &d, &floor),
                    caller: caller(&d.message),
                    message: d.message,
                },
            );
        }
    }
}

impl ModeSession for Session {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        let timing = self.protocol.timing();
        let rate = i64::from(self.rate);
        let slot_len = timing.slot_ms * rate / 1000;
        let mut index = ((self.origin.unwrap_or(0.0) + start_s) * rate as f64).round() as i64;
        let mut rest = samples;
        while !rest.is_empty() {
            let slot = index.div_euclid(slot_len);
            let offset = index.rem_euclid(slot_len);
            if slot != self.slot || self.buffer.is_empty() {
                self.finish_slot(start_s);
                self.slot = slot;
                self.buffer.clear();
                self.complete_from_start = offset as f64 <= timing.late_s * rate as f64;
                // Keep the time axis anchored at the slot start.
                if self.complete_from_start {
                    self.buffer.resize(offset as usize, 0.0);
                }
            }
            let n = ((slot_len - offset) as usize).min(rest.len());
            self.buffer.extend_from_slice(&rest[..n]);
            rest = &rest[n..];
            index += n as i64;
            if offset + n as i64 == slot_len {
                let end = start_s + (samples.len() - rest.len()) as f64 / rate as f64;
                self.finish_slot(end);
                self.complete_from_start = false;
            }
        }
    }

    fn source_ended(&mut self, at_s: f64) {
        if self.buffer.len() as f64 >= self.protocol.timing().min_at_end_s * f64::from(self.rate) {
            self.finish_slot(at_s);
        }
        self.complete_from_start = false;
    }

    fn gap(&mut self) {
        self.buffer.clear();
        self.complete_from_start = false;
    }

    fn set_analysis_frequency(&mut self, _hz: f64) {}
}
