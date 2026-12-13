//! WSJT-X's weak-signal modes (GPLv3). Audio is gathered a period at a time and
//! handed to WSJT-X's own decoder programs; its encoders supply the symbols sent.

mod helpers;
mod modes;
mod sequence;
mod session;
mod synth;

use shackstack_domain::module::*;
use std::collections::BTreeMap;

pub use modes::{Kind, Mode, MODES};

/// The station's ordinary transmit limit; longer protocols state their own.
const ORDINARY_LIMIT_S: f64 = 60.0;

pub struct WsjtxProvider(pub &'static Mode);

pub fn providers() -> Vec<Box<dyn ModeProvider>> {
    MODES.iter().map(|m| Box::new(WsjtxProvider(m)) as Box<dyn ModeProvider>).collect()
}

impl ModeProvider for WsjtxProvider {
    fn manifest(&self) -> ModuleManifest {
        let mode = self.0;
        let transmits = mode.kind.transmits();
        let note = if transmits { "" } else { " Receive only: a transmission exceeds the 300 s limit." };
        let description = format!("{} s periods, from WSJT-X.{note}", mode.kind.period_s());
        let id = format!("shackstack.mode.{}", mode.id);
        let mut m = ModuleManifest::receive(&id, mode.name, mode.family, &description, ViewKind::Decodes);
        m.capabilities.push("slotted".into());
        m.period_s = Some(f64::from(mode.kind.period_s()));
        if transmits {
            m.capabilities.push("transmit".into());
        }
        m.tuned("data-usb", mode.dials)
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
        let kind = self.0.kind;
        if !kind.transmits() {
            return Err(ModuleError("Transmissions in this mode exceed the 300 s limit.".into()));
        }
        synth::prepare(kind, message, audio_hz, sample_rate)
    }

    fn max_transmit_s(&self) -> Option<f64> {
        let signal = self.0.kind.signal_s();
        (self.0.kind.transmits() && signal > ORDINARY_LIMIT_S).then(|| (signal + 1.0).min(modes::CEILING_S))
    }

    fn exchange(&self, call: &str, grid: &str, partner: Option<&str>) -> Option<Box<dyn Exchange>> {
        let kind = self.0.kind;
        // WSPR and FST4W are beacons: nobody answers them.
        if !kind.transmits() || matches!(kind, Kind::Wspr | Kind::Fst4w { .. }) {
            return None;
        }
        let long_form = matches!(kind, Kind::Q65 { .. } | Kind::Fst4 { .. } | Kind::Msk144);
        let sequence = sequence::Sequence::new(long_form, call, grid, partner)?;
        Some(Box::new(sequence))
    }
}

#[cfg(test)]
mod tests;
