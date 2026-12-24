//! The mode: while the net is off it shows what is heard; switched on, the
//! engine drives a [`NetStation`].

use crate::driver::NetStation;
use crate::message;
use crate::modem::{Heard, Receiver, SAMPLE_RATE};
use crate::wire::{Body, Frame};
use shackstack_domain::module::*;
use shackstack_domain::net::NetDriver;
use shackstack_dsp::Resampler;

pub struct NetProvider;

struct Session {
    receiver: Receiver,
    resampler: Resampler,
    rate: u32,
    sink: Sink,
}

/// What a burst looks like in the monitor.
fn line(heard: &Heard) -> Option<String> {
    let frame = Frame::decode(heard.control.as_deref()?)?;
    let what = match &frame.body {
        Body::Call { .. } => "is looking for a net".into(),
        Body::Heartbeat(h) => format!("hosts a net of {}", h.members.count_ones()),
        Body::Data { author, to, total, .. } => {
            // A message that fits one transmission can be read here.
            let blocks: Option<Vec<Vec<u8>>> = heard
                .blocks
                .iter()
                .map(|b| b.as_ref().filter(|b| b.len() > 2).map(|b| b[2..].to_vec()))
                .collect();
            let whole = blocks.filter(|b| b.len() == usize::from(*total)).and_then(|b| message::unpack(&b));
            let words = whole
                .filter(|c| matches!(c.kind, message::Kind::Text | message::Kind::Bulletin) && to.is_empty())
                .map(|c| {
                    String::from_utf8_lossy(&c.data).chars().filter(|c| !c.is_control()).collect::<String>()
                });
            let to = if to.is_empty() { "all" } else { to };
            match words {
                Some(words) => format!("{author} to {to}: {words}"),
                None => format!("sends part of a message from {author} to {to}"),
            }
        }
        _ => return None,
    };
    Some(format!("{}: {what}\n", frame.call))
}

impl ModeSession for Session {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        let audio = if self.rate == SAMPLE_RATE { samples.to_vec() } else { self.resampler.push(samples) };
        let at = start_s + samples.len() as f64 / f64::from(self.rate.max(1));
        for heard in self.receiver.push(&audio) {
            if let Some(text) = line(&heard) {
                self.sink.emit(at, Output::Text { text });
            }
        }
    }

    fn set_analysis_frequency(&mut self, _hz: f64) {}

    fn source_ended(&mut self, at_s: f64) {
        let silence = vec![0.0; self.rate as usize];
        self.process(&silence, at_s);
    }

    fn gap(&mut self) {
        self.receiver = Receiver::new();
    }

    fn close(&mut self) {}
}

impl ModeProvider for NetProvider {
    fn manifest(&self) -> ModuleManifest {
        let mut m = ModuleManifest::receive(
            "shackstack.mode.adrl",
            "ADRL",
            "Data",
            "Chat, pictures and files with a group of stations",
            ViewKind::Net,
        );
        m.capabilities.extend(["transmit".into(), "net".into(), "fm_above_50mhz".into()]);
        m.scope_hz = 4_500;
        // Inside the segments where a data station may run under automatic control.
        m.tuned("data-usb", &[3_590_000, 7_101_000, 14_108_000, 21_092_000, 28_135_000])
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        Ok(Box::new(Session {
            receiver: Receiver::new(),
            resampler: Resampler::new(config.sample_rate, SAMPLE_RATE, 5_500.0),
            rate: config.sample_rate,
            sink,
        }))
    }

    fn open_net(&self, call: &str) -> Result<Box<dyn NetDriver>, ModuleError> {
        NetStation::new(call)
            .map(|s| Box::new(s) as Box<dyn NetDriver>)
            .ok_or_else(|| ModuleError("Set your callsign first.".into()))
    }

    fn prepare(
        &self,
        _message: &str,
        _audio_hz: f64,
        _sample_rate: u32,
        _settings: &std::collections::BTreeMap<String, f64>,
    ) -> Result<Prepared, ModuleError> {
        Err(ModuleError("Send from the net screen.".into()))
    }

    fn max_transmit_s(&self) -> Option<f64> {
        Some(40.0)
    }
}
