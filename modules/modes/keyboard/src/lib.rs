//! Keyboard modes: BPSK at five speeds and RTTY at three.

pub mod psk;
pub mod rtty;
mod varicode;

use shackstack_domain::module::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Variant {
    Psk31,
    Psk63,
    Psk125,
    Psk250,
    Psk500,
    Rtty45,
    Rtty50,
    Rtty75,
}

impl Variant {
    pub const ALL: [Self; 8] = [
        Self::Psk31,
        Self::Psk63,
        Self::Psk125,
        Self::Psk250,
        Self::Psk500,
        Self::Rtty45,
        Self::Rtty50,
        Self::Rtty75,
    ];

    fn baud(self) -> f64 {
        match self {
            Self::Psk31 => 31.25,
            Self::Psk63 => 62.5,
            Self::Psk125 => 125.0,
            Self::Psk250 => 250.0,
            Self::Psk500 => 500.0,
            Self::Rtty45 => 45.45,
            Self::Rtty50 => 50.0,
            Self::Rtty75 => 75.0,
        }
    }

    fn name(self) -> (&'static str, &'static str) {
        match self {
            Self::Psk31 => ("psk31", "PSK31"),
            Self::Psk63 => ("psk63", "PSK63"),
            Self::Psk125 => ("psk125", "PSK125"),
            Self::Psk250 => ("psk250", "PSK250"),
            Self::Psk500 => ("psk500", "PSK500"),
            Self::Rtty45 => ("rtty45", "RTTY 45"),
            Self::Rtty50 => ("rtty50", "RTTY 50"),
            Self::Rtty75 => ("rtty75", "RTTY 75"),
        }
    }

    fn is_rtty(self) -> bool {
        matches!(self, Self::Rtty45 | Self::Rtty50 | Self::Rtty75)
    }
}

pub struct KeyboardProvider(pub Variant);

fn setting(key: &str, label: &str, min: f64, max: f64, default: f64) -> SettingSpec {
    SettingSpec { key: key.into(), label: label.into(), min, max, default }
}

impl ModeProvider for KeyboardProvider {
    fn manifest(&self) -> ModuleManifest {
        let (short, name) = self.0.name();
        let id = format!("shackstack.mode.{short}");
        let (description, settings) = if self.0.is_rtty() {
            (
                "Tune to the mark (lower) tone.",
                vec![
                    setting("shift", "Shift Hz", 85.0, 850.0, 170.0),
                    setting("reverse", "Reverse (0/1)", 0.0, 1.0, 0.0),
                    setting("squelch", "Squelch (level)", 0.0, 0.5, 0.02),
                ],
            )
        } else {
            let squelch = setting("squelch", "Squelch (0 open - 0.9)", 0.0, 0.9, 0.5);
            ("BPSK with AFC. Tune to the signal center.", vec![squelch])
        };
        let mut m = ModuleManifest::receive(&id, name, "Keyboard", description, ViewKind::Transcript);
        m.capabilities.push("transmit".into());
        m.settings = settings;
        // Lower sideband puts the mark tone on the higher radio frequency, as RTTY expects.
        if self.0.is_rtty() {
            m.tuned("data-lsb", &[3_590_000, 7_045_000, 14_085_000, 21_085_000, 28_085_000])
        } else {
            m.tuned(
                "data-usb",
                &[
                    3_580_000, 7_070_000, 10_142_000, 14_070_000, 18_100_000, 21_070_000, 24_920_000,
                    28_120_000,
                ],
            )
        }
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        Ok(if self.0.is_rtty() {
            Box::new(rtty::RttySession::new(&config, self.0.baud(), sink))
        } else {
            Box::new(psk::PskSession::new(&config, self.0.baud(), sink))
        })
    }

    fn prepare(
        &self,
        message: &str,
        audio_hz: f64,
        sample_rate: u32,
        settings: &std::collections::BTreeMap<String, f64>,
    ) -> Result<Prepared, ModuleError> {
        if !(200.0..=2700.0).contains(&audio_hz) {
            return Err(ModuleError("Transmit audio frequency must be 200-2700 Hz.".into()));
        }
        if message.trim().is_empty() || message.len() > 500 {
            return Err(ModuleError("Send 1-500 characters.".into()));
        }
        let baud = self.0.baud();
        let (samples, bandwidth_hz) = if self.0.is_rtty() {
            let shift = settings.get("shift").copied().unwrap_or(170.0).clamp(85.0, 850.0);
            // Reversed sends mark on the upper tone, as the receiver then expects.
            let (mark, shift) = match settings.get("reverse") {
                Some(&r) if r > 0.5 => (audio_hz + shift, -shift),
                _ => (audio_hz, shift),
            };
            (
                rtty::synthesize(message, mark, shift, baud, sample_rate),
                250.0_f64.max(shift.abs() + 2.0 * baud),
            )
        } else {
            (psk::synthesize(message, audio_hz, baud, sample_rate), 2.0 * baud)
        };
        Ok(Prepared {
            message: message.to_string(),
            samples: samples
                .ok_or_else(|| ModuleError("The text has characters this mode cannot send.".into()))?,
            sample_rate,
            slot_s: None,
            start_offset_s: 0.0,
            bandwidth_hz,
            occupied_hz: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::mpsc::sync_channel;

    const TEXT: &str = "CQ CQ DE N0CALL N0CALL 599 K";

    fn round_trip(variant: Variant, rate: u32, settings: BTreeMap<String, f64>) -> String {
        let provider = KeyboardProvider(variant);
        let sent = provider.prepare(TEXT, 1500.0, rate, &settings).unwrap();
        let (tx, rx) = sync_channel(4096);
        let mut config = SessionConfig::new(rate, 1500.0);
        config.settings = settings;
        let mut session = provider.create(config, Sink::new(0, tx)).unwrap();
        session.process(&sent.samples, 0.0);
        session.process(&vec![0.0; rate as usize], sent.samples.len() as f64 / f64::from(rate));
        let text = rx.try_iter().filter_map(|t| match t.output {
            Output::Text { text } => Some(text),
            _ => None,
        });
        text.collect()
    }

    /// Our own receiver on our own transmit audio: self-consistency, not interoperability.
    #[test]
    fn every_variant_reads_what_it_sends() {
        for variant in Variant::ALL {
            for rate in [12_000, 44_100, 48_000] {
                let got = round_trip(variant, rate, BTreeMap::new());
                assert!(got.contains(TEXT), "{variant:?} at {rate}: {got:?}");
            }
        }
    }

    #[test]
    fn rtty_sends_with_the_chosen_shift_and_polarity() {
        for (shift, reverse) in [(425.0, 0.0), (850.0, 0.0), (170.0, 1.0)] {
            let settings = BTreeMap::from([("shift".into(), shift), ("reverse".into(), reverse)]);
            let got = round_trip(Variant::Rtty45, 12_000, settings);
            assert!(got.contains(TEXT), "shift {shift} reverse {reverse}: {got:?}");
        }
    }
}
