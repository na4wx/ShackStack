//! SDK sample: the smallest useful analysis module. It is deliberately not in
//! the built-in list; the engine tests register it to prove extensibility.

use shackstack_domain::module::*;

pub struct LevelProvider;

impl ModeProvider for LevelProvider {
    fn manifest(&self) -> ModuleManifest {
        ModuleManifest::receive(
            "example.analysis.level",
            "Level meter (example)",
            "Examples",
            "RMS level of each block.",
            ViewKind::Measurements,
        )
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        Ok(Box::new(Level { rate: config.sample_rate, sink }))
    }
}

struct Level {
    rate: u32,
    sink: Sink,
}

impl ModeSession for Level {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        if samples.is_empty() {
            return;
        }
        let rms = (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt();
        let value = format!("{:.1} dBFS", 20.0 * rms.max(1e-9).log10());
        let end = start_s + samples.len() as f64 / f64::from(self.rate);
        self.sink.emit(end, Output::Measurements { fields: vec![Field { label: "RMS".into(), value }] });
    }

    fn set_analysis_frequency(&mut self, _hz: f64) {}
}
