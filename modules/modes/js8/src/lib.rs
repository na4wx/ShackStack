//! JS8, from JS8Call (GPLv3): its decoder and encoder compiled from the vendored
//! C++, and its message protocol ported to Rust.
//!
//! # What the operator types
//!
//! `prepare` is not given the operator's callsign, so every line starts with it
//! and a colon, as JS8Call prints it: `MYCALL: rest`. The rest follows
//! JS8Call's own syntax (letters are sent in upper case):
//!
//! | Line after `N0CALL:` | Sent as |
//! |---|---|
//! | `CQ CQ CQ AA00` (also `CQ`, `CQ DX`, `CQ QRP`, `CQ FD`, ...) | CQ |
//! | `HB AA00` or `@HB HEARTBEAT AA00` or `@ALLCALL HB` | heartbeat |
//! | `K1ABC SNR?` / `GRID?` / `INFO?` / `STATUS?` / `HEARING?` / `AGN?` | query |
//! | `K1ABC SNR -05` / `GRID AA00` / `INFO text` / `STATUS text` | answer |
//! | `K1ABC ACK` / `NACK` / `RR` / `QSL` / `73` / `SK` / `FB` / `YES` / `NO` | short reply |
//! | `@ALLCALL words` or `@GROUP words` | to a group |
//! | `K1ABC words` | free text to a station |
//! | `words` | free text; the callsign is sent with it |
//! | `K1ABC>K2XYZ words` | relay through K1ABC |
//! | `K1ABC MSG words` | message for K1ABC's inbox |
//! | `K1ABC MSG TO:K2XYZ words` | store at K1ABC for K2XYZ |
//! | `K1ABC QUERY MSGS` / `QUERY MSG 3` | collect stored messages |
//! | `@ALLCALL QUERY CALL K2XYZ?` | ask who can reach K2XYZ |
//!
//! Long lines are split into frames, one per period, up to 300 s in all.

mod assembly;
mod ffi;
mod jsc;
mod session;
mod station;
mod submode;
mod synth;
mod varicode;

use shackstack_domain::module::*;
use std::collections::BTreeMap;

pub use submode::{Submode, SUBMODES};

/// The usual dial frequencies, from JS8Call's frequency list.
const DIALS: [u64; 11] = [
    1_842_000,
    3_578_000,
    7_078_000,
    10_130_000,
    14_078_000,
    18_104_000,
    21_078_000,
    24_922_000,
    28_078_000,
    50_318_000,
    144_178_000,
];

pub struct Js8Provider(pub &'static Submode);

pub fn providers() -> Vec<Box<dyn ModeProvider>> {
    SUBMODES.iter().map(|m| Box::new(Js8Provider(m)) as Box<dyn ModeProvider>).collect()
}

impl ModeProvider for Js8Provider {
    fn manifest(&self) -> ModuleManifest {
        let mode = self.0;
        let description = format!(
            "Keyboard messaging in {} s periods, from JS8Call. Type your callsign, a colon, then the message.{}",
            mode.period_s, mode.note
        );
        let id = format!("shackstack.mode.{}", mode.id);
        let mut m = ModuleManifest::receive(&id, mode.name, "JS8", &description, ViewKind::Decodes);
        m.capabilities.extend(["slotted".into(), "transmit".into(), "auto_reply".into()]);
        m.period_s = Some(f64::from(mode.period_s));
        m.tuned("data-usb", &DIALS)
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        Ok(Box::new(session::Session::new(self.0, &config, sink)?))
    }

    fn prepare(
        &self,
        message: &str,
        audio_hz: f64,
        sample_rate: u32,
        _settings: &BTreeMap<String, f64>,
    ) -> Result<Prepared, ModuleError> {
        synth::prepare(self.0, message, audio_hz, sample_rate)
    }

    fn assistant(&self) -> Option<Box<dyn shackstack_domain::operating::Assistant>> {
        Some(Box::new(station::Station::default()))
    }

    fn max_transmit_s(&self) -> Option<f64> {
        Some(synth::MAX_TRANSMIT_S)
    }
}

#[cfg(test)]
mod tests;
