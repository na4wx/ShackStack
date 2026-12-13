//! Voice: plays operator-recorded messages. The radio does the modulation; this
//! module only conditions the audio and says where the signal will land.

use shackstack_domain::module::*;
use shackstack_dsp::resample;
use std::collections::BTreeMap;

const TX_RATE: u32 = 12_000;
/// Audio passed to the radio stops here.
const CUTOFF_HZ: f64 = 2_900.0;
const PEAK: f32 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Emission {
    Usb,
    Lsb,
    Am,
    Fm,
}

impl Emission {
    fn parts(self) -> (&'static str, &'static str, (f64, f64)) {
        // Lowest and highest occupied frequency relative to the dial.
        match self {
            Self::Usb => ("usb", "Voice (USB)", (0.0, 3_000.0)),
            Self::Lsb => ("lsb", "Voice (LSB)", (-3_000.0, 0.0)),
            Self::Am => ("am", "Voice (AM)", (-3_000.0, 3_000.0)),
            Self::Fm => ("fm", "Voice (FM)", (-8_000.0, 8_000.0)),
        }
    }
}

pub struct VoiceProvider(pub Emission);

impl ModeProvider for VoiceProvider {
    fn manifest(&self) -> ModuleManifest {
        let (id, name, _) = self.0.parts();
        let mut manifest = ModuleManifest::receive(
            &format!("shackstack.mode.{id}"),
            name,
            "Voice",
            "Shows audio level and sends recorded voice messages. Set the radio to the same mode.",
            ViewKind::Measurements,
        );
        manifest.capabilities.extend(["transmit".into(), "voice_clips".into()]);
        // Common North American calling and net frequencies.
        let dials: &[u64] = match self.0 {
            Emission::Usb => &[
                14_285_000,
                18_130_000,
                21_285_000,
                24_950_000,
                28_385_000,
                50_125_000,
                144_200_000,
                432_100_000,
            ],
            Emission::Lsb => &[1_910_000, 3_885_000, 7_200_000],
            Emission::Am => &[1_885_000, 3_885_000, 7_290_000, 14_286_000, 29_000_000],
            Emission::Fm => &[29_600_000, 52_525_000, 146_520_000, 446_000_000],
        };
        manifest.tuned(id, dials)
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        let every = config.sample_rate as usize / 2;
        Ok(Box::new(Level { sink, every, count: 0, sum: 0.0, peak: 0.0 }))
    }

    fn voice_band(&self) -> Option<(f64, f64)> {
        Some(self.0.parts().2)
    }

    fn prepare_clip(&self, name: &str, samples: &[f32], rate: u32) -> Result<Prepared, ModuleError> {
        if rate < 8_000 {
            return Err(ModuleError("Voice messages must be recorded at 8 kHz or more.".into()));
        }
        let mut audio = resample(samples, rate, TX_RATE, CUTOFF_HZ);
        let peak = audio.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        if peak < 0.01 {
            return Err(ModuleError("That recording is silent.".into()));
        }
        audio.iter_mut().for_each(|v| *v *= PEAK / peak);
        let occupied = self.0.parts().2;
        Ok(Prepared {
            message: format!("voice: {name}"),
            samples: audio,
            sample_rate: TX_RATE,
            slot_s: None,
            start_offset_s: 0.0,
            bandwidth_hz: occupied.1 - occupied.0,
            occupied_hz: Some(occupied),
        })
    }

    fn prepare(
        &self,
        _message: &str,
        _audio_hz: f64,
        _sample_rate: u32,
        _settings: &BTreeMap<String, f64>,
    ) -> Result<Prepared, ModuleError> {
        Err(ModuleError("Choose a recorded voice message to send.".into()))
    }
}

struct Level {
    sink: Sink,
    every: usize,
    count: usize,
    sum: f64,
    peak: f32,
}

impl ModeSession for Level {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        for &v in samples.iter().filter(|v| v.is_finite()) {
            self.sum += f64::from(v * v);
            self.peak = self.peak.max(v.abs());
            self.count += 1;
            if self.count >= self.every {
                let db = |x: f64| format!("{:.0} dBFS", 20.0 * x.max(1e-6).log10());
                let fields = vec![
                    Field { label: "Audio RMS".into(), value: db((self.sum / self.count as f64).sqrt()) },
                    Field { label: "Audio peak".into(), value: db(f64::from(self.peak)) },
                ];
                self.sink.emit(start_s, Output::Measurements { fields });
                (self.count, self.sum, self.peak) = (0, 0.0, 0.0);
            }
        }
    }

    fn gap(&mut self) {
        (self.count, self.sum, self.peak) = (0, 0.0, 0.0);
    }

    fn set_analysis_frequency(&mut self, _hz: f64) {}

    fn source_ended(&mut self, _at_s: f64) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f64, rate: u32) -> Vec<f32> {
        (0..rate)
            .map(|i| (std::f64::consts::TAU * hz * f64::from(i) / f64::from(rate)).sin() as f32)
            .collect()
    }

    fn rms(v: &[f32]) -> f32 {
        (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt()
    }

    #[test]
    fn speech_band_passes_and_higher_audio_is_removed() {
        let low = resample(&tone(1_000.0, 48_000), 48_000, TX_RATE, CUTOFF_HZ);
        assert_eq!(low.len(), 12_000);
        assert!((rms(&low[500..11_500]) - 0.707).abs() < 0.02);
        let high = resample(&tone(9_000.0, 48_000), 48_000, TX_RATE, CUTOFF_HZ);
        assert!(rms(&high[500..11_500]) < 0.01, "would alias into the voice band");
    }

    #[test]
    fn silence_is_refused_and_lsb_sits_below_the_dial() {
        let voice = VoiceProvider(Emission::Lsb);
        assert!(voice.prepare_clip("quiet", &[0.0; 8_000], 8_000).is_err());
        let sent = voice.prepare_clip("cq", &tone(700.0, 8_000), 8_000).unwrap();
        assert_eq!(sent.occupied_hz, Some((-3_000.0, 0.0)));
    }
}
