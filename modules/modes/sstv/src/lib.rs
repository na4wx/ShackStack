//! Slow-scan television: Martin, Scottie, Robot and PD, written from the timings
//! in the Dayton paper (see `modes`). Audio only; nothing here keys a radio.

mod colour;
pub mod demod;
pub mod encode;
pub mod modes;
mod picture;
mod session;
pub mod vis;

use shackstack_domain::module::*;

pub use modes::{Mode, MODES};

/// The station's ordinary transmit limit, less room for the key-up lead.
const ORDINARY_S: f64 = 55.0;
/// The hard ceiling a module may ask for.
const CEILING_S: f64 = 300.0;
/// Picture transmissions are rendered at this rate.
const TX_RATE: u32 = 48_000;
/// Black to sync and white: what the signal occupies in the audio passband.
const BAND_HZ: (f64, f64) = (1100.0, 2300.0);
/// Calling and activity frequencies above 10 MHz, where SSTV uses upper sideband.
const DIALS: [u64; 4] = [14_230_000, 14_233_000, 21_340_000, 28_680_000];

/// `None` receives whatever mode the header names.
pub struct SstvProvider(pub Option<&'static Mode>);

pub fn providers() -> Vec<Box<dyn ModeProvider>> {
    std::iter::once(None)
        .chain(MODES.iter().map(Some))
        .map(|m| Box::new(SstvProvider(m)) as Box<dyn ModeProvider>)
        .collect()
}

impl ModeProvider for SstvProvider {
    fn manifest(&self) -> ModuleManifest {
        let (id, name, description) = match self.0 {
            None => (
                "shackstack.mode.sstv-auto".to_string(),
                "SSTV auto".to_string(),
                "Slow-scan television; the mode is taken from each picture's header.".to_string(),
            ),
            Some(m) => (
                format!("shackstack.mode.sstv-{}", m.id),
                format!("SSTV {}", m.name),
                format!("{}x{} pictures, {:.0} s.", m.width, m.height, m.transmit_s()),
            ),
        };
        let mut manifest = ModuleManifest::receive(&id, &name, "SSTV", &description, ViewKind::Picture);
        if self.0.is_some() {
            manifest.capabilities.push("image_send".into());
            manifest.settings.push(SettingSpec {
                key: "manual".into(),
                label: "Start without header (1 = now)".into(),
                min: 0.0,
                max: 1.0,
                default: 0.0,
            });
        }
        manifest.tuned("usb", &DIALS)
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        if config.sample_rate < 8_000 {
            return Err(ModuleError("SSTV needs audio sampled at 8 kHz or more.".into()));
        }
        let manual = self.0.filter(|_| config.setting("manual", 0.0) >= 0.5);
        Ok(Box::new(session::Session::new(self.0, manual, config.sample_rate, sink)))
    }

    fn max_transmit_s(&self) -> Option<f64> {
        let seconds = self.0?.transmit_s();
        (seconds > ORDINARY_S).then(|| (seconds + 5.0).ceil().min(CEILING_S))
    }

    fn prepare_image(&self, picture: &Picture) -> Result<Prepared, ModuleError> {
        let mode = self.0.ok_or_else(|| ModuleError("Choose an SSTV mode to send in.".into()))?;
        let rgb = encode::scale(picture, mode.width, mode.height)?;
        Ok(Prepared {
            message: format!("SSTV {} picture", mode.name),
            samples: encode::audio(mode, &rgb, TX_RATE),
            sample_rate: TX_RATE,
            slot_s: None,
            start_offset_s: 0.0,
            bandwidth_hz: BAND_HZ.1 - BAND_HZ.0,
            occupied_hz: Some(BAND_HZ),
        })
    }
}

#[cfg(test)]
mod tests;
