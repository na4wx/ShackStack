//! ARDOP through the ardopcf modem (MIT, vendored unmodified): FEC broadcast
//! receive and transmit as a mode, and ARQ connections as [`arq::ArqLink`].

pub mod arq;
mod link;
mod modem;
mod resample;

pub use modem::RATE;
use modem::{to_i16, Event, Modem, Owner, BLOCK};
use resample::Resampler;
use shackstack_domain::module::*;
use std::collections::BTreeMap;

/// The audio center of every ARDOP signal.
const CENTRE_HZ: f64 = 1500.0;
/// Longest FEC transmission this mode will prepare.
const MAX_SECONDS: f64 = 120.0;
const MAX_BYTES: usize = 2_000;

/// Frame types by bandwidth, from most robust to fastest.
const FRAMES: [(u32, [&str; 3]); 4] = [
    (200, ["4FSK.200.50S", "4PSK.200.100", "16QAM.200.100"]),
    (500, ["4FSK.500.100", "4PSK.500.100", "16QAM.500.100"]),
    (1000, ["4PSK.1000.100", "8PSK.1000.100", "16QAM.1000.100"]),
    (2000, ["4PSK.2000.100", "8PSK.2000.100", "16QAM.2000.100"]),
];

pub struct ArdopProvider;

struct Session {
    serial: u64,
    resampler: Resampler,
    pending: Vec<f32>,
    rate: u32,
    fault: Option<String>,
    sink: Sink,
}

/// What a received item looks like in the transcript.
fn line(event: Event) -> Option<String> {
    let Event::Data { tag, bytes } = event else { return None };
    let text = || String::from_utf8_lossy(&bytes).into_owned();
    match &tag {
        b"FEC" => Some(text()),
        b"IDF" => Some(format!("\n[ARDOP {}]\n", text().trim_end_matches(':'))),
        // A connect request overheard.
        b"ARQ" => Some(format!("\n[ARDOP {}]\n", text().trim())),
        // The bytes of a failed frame are not shown: they are not what was sent.
        b"ERR" => Some("\n[ARDOP: a frame was heard but could not be decoded]\n".into()),
        _ => None,
    }
}

impl ModeSession for Session {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        self.resampler.push(samples, &mut self.pending);
        let mut modem = modem::lock();
        if modem.owner != Owner::Receiver(self.serial) {
            self.fault = Some("The ARDOP modem was taken over by another session.".into());
            self.pending.clear();
            return;
        }
        let mut done = 0;
        while self.pending.len() - done >= BLOCK {
            let block: Vec<i16> = self.pending[done..done + BLOCK].iter().map(|&s| to_i16(s)).collect();
            done += BLOCK;
            modem.receive(&block, false);
            // Receive only: anything the protocol would answer with is dropped.
            modem.transmitted();
            for text in modem.events().into_iter().filter_map(line) {
                let at = start_s + done as f64 / f64::from(RATE);
                self.sink.emit(
                    at.min(start_s + samples.len() as f64 / f64::from(self.rate)),
                    Output::Text { text },
                );
            }
        }
        self.pending.drain(..done);
    }

    fn set_analysis_frequency(&mut self, _hz: f64) {}

    fn source_ended(&mut self, at_s: f64) {
        // The modem needs a little audio past a frame to finish it.
        let silence = vec![0.0; self.rate as usize];
        self.process(&silence, at_s);
    }

    fn gap(&mut self) {
        self.pending.clear();
        let mut modem = modem::lock();
        if modem.owner == Owner::Receiver(self.serial) {
            modem.reset(false);
        }
    }

    fn fault(&self) -> Option<String> {
        self.fault.clone()
    }

    fn close(&mut self) {
        let mut modem = modem::lock();
        if modem.owner == Owner::Receiver(self.serial) {
            modem.owner = Owner::Nobody;
        }
    }
}

fn claim_receiver(modem: &mut Modem) -> Result<u64, ModuleError> {
    if matches!(modem.owner, Owner::Link(_)) {
        return Err(ModuleError("The ARDOP modem is in use by an ARQ connection.".into()));
    }
    let serial = modem.next_serial();
    modem.owner = Owner::Receiver(serial);
    modem.reset(false);
    Ok(serial)
}

fn setting(settings: &BTreeMap<String, f64>, key: &str, default: f64) -> f64 {
    settings.get(key).copied().filter(|v| v.is_finite()).unwrap_or(default)
}

/// Splits an optional `de CALL[,GRID]:` prefix, which asks for an ID frame.
fn identification(message: &str) -> (Option<(&str, Option<&str>)>, &str) {
    let parsed = message.strip_prefix("de ").and_then(|rest| {
        let (station, text) = rest.split_once(':')?;
        let (call, grid) = match station.split_once(',') {
            Some((call, grid)) => (call.trim(), Some(grid.trim())),
            None => (station.trim(), None),
        };
        (!call.is_empty() && !call.contains(' ')).then_some((Some((call, grid)), text.trim_start()))
    });
    parsed.unwrap_or((None, message))
}

impl ModeProvider for ArdopProvider {
    fn manifest(&self) -> ModuleManifest {
        let mut m = ModuleManifest::receive(
            "shackstack.mode.ardop-fec",
            "ARDOP FEC",
            "ARDOP",
            "ARDOP broadcast frames on a 1500 Hz audio center. Start the text with \
             \"de CALL:\" to send an ARDOP ID frame first.",
            ViewKind::Transcript,
        );
        m.capabilities.extend(["transmit".into(), "link".into()]);
        m.max_cpu_ms_per_block = 100;
        let spec = |key: &str, label: &str, min, max, default| SettingSpec {
            key: key.into(),
            label: label.into(),
            min,
            max,
            default,
        };
        m.settings = vec![
            spec("bandwidth", "Bandwidth, Hz (200, 500, 1000, 2000)", 200.0, 2000.0, 500.0),
            spec("speed", "Speed (1 robust, 2 medium, 3 fast)", 1.0, 3.0, 1.0),
            spec("repeats", "Extra copies of each frame", 0.0, 5.0, 1.0),
        ];
        m.tuned("data-usb", &[3_586_000, 7_101_000, 14_103_000])
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        let serial = claim_receiver(&mut modem::lock())?;
        Ok(Box::new(Session {
            serial,
            resampler: Resampler::new(config.sample_rate, RATE),
            pending: Vec::new(),
            rate: config.sample_rate,
            fault: None,
            sink,
        }))
    }

    /// Audio is always made at 12 kHz around 1500 Hz, whatever is asked for.
    fn prepare(
        &self,
        message: &str,
        _audio_hz: f64,
        _sample_rate: u32,
        settings: &BTreeMap<String, f64>,
    ) -> Result<Prepared, ModuleError> {
        let fail = |text: &str| Err(ModuleError(text.into()));
        let (id, text) = identification(message);
        if text.is_empty() {
            return fail("Write the text to broadcast.");
        }
        if text.len() > MAX_BYTES {
            return fail("At most 2000 bytes in one ARDOP FEC transmission.");
        }
        let wanted = setting(settings, "bandwidth", 500.0);
        let (bandwidth, frames) = FRAMES
            .into_iter()
            .min_by(|a, b| (f64::from(a.0) - wanted).abs().total_cmp(&(f64::from(b.0) - wanted).abs()))
            .unwrap_or(FRAMES[1]);
        let speed = (setting(settings, "speed", 1.0).round() as usize).clamp(1, 3);
        let repeats = setting(settings, "repeats", 1.0).round().clamp(0.0, 5.0) as u32;
        let limit = (MAX_SECONDS * f64::from(RATE)) as usize;

        let mut modem = modem::lock();
        if matches!(modem.owner, Owner::Link(_)) {
            return fail("The ARDOP modem is in use by an ARQ connection.");
        }
        modem.reset(false);
        let mut samples = Vec::new();
        if let Some((call, grid)) = id {
            modem.command(&format!("MYCALL {call}")).map_err(ModuleError)?;
            if let Some(grid) = grid {
                modem.command(&format!("GRIDSQUARE {grid}")).map_err(ModuleError)?;
            }
            modem.id_frame();
            samples = modem.transmitted();
            samples.extend(std::iter::repeat_n(0.0, RATE as usize / 4));
        }
        let complete = modem.fec(text.as_bytes(), frames[speed - 1], repeats, limit);
        samples.extend(modem.transmitted());
        modem.reset(false);
        if !complete || samples.len() > limit {
            return fail("This would take more than 120 seconds; shorten it or raise the speed.");
        }
        Ok(Prepared {
            message: text.to_string(),
            samples,
            sample_rate: RATE,
            slot_s: None,
            start_offset_s: 0.0,
            bandwidth_hz: f64::from(bandwidth),
            occupied_hz: Some((
                CENTRE_HZ - f64::from(bandwidth) / 2.0,
                CENTRE_HZ + f64::from(bandwidth) / 2.0,
            )),
        })
    }

    fn open_link(
        &self,
        config: &shackstack_domain::operating::LinkConfig,
    ) -> Result<Box<dyn shackstack_domain::operating::Link>, ModuleError> {
        Ok(Box::new(link::Station::open(config).map_err(ModuleError)?))
    }

    fn max_transmit_s(&self) -> Option<f64> {
        Some(MAX_SECONDS)
    }
}
