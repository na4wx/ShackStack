//! Advisory measurements of the strongest component near the selected tone.

pub mod classify;

use classify::{classify, Verdict, MIN_S, WINDOW_S};
use shackstack_domain::module::*;
use shackstack_dsp::{measure, SpectrumAnalyzer};

const SIZE: usize = 2048;
const SPAN_HZ: f64 = 60.0;

pub struct SignalInspectorProvider;

impl ModeProvider for SignalInspectorProvider {
    fn manifest(&self) -> ModuleManifest {
        ModuleManifest::receive(
            "shackstack.analysis.signal-inspector",
            "Signal inspector",
            "Analysis",
            "Peak, noise, SNR, width and a guess at the modulation near the selected tone. The guess is \
             advisory and tested on synthetic signals only.",
            ViewKind::Measurements,
        )
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        Ok(Box::new(Inspector {
            analyzer: SpectrumAnalyzer::new(SIZE),
            rate: config.sample_rate,
            target: config.analysis_hz,
            history: Vec::new(),
            since_report: 0,
            recent: Vec::new(),
            since_guess: 0,
            guess: None,
            sink,
        }))
    }
}

struct Inspector {
    analyzer: SpectrumAnalyzer,
    rate: u32,
    target: f64,
    history: Vec<f32>,
    since_report: usize,
    /// Longer stretch for the classifier.
    recent: Vec<f32>,
    since_guess: usize,
    guess: Option<Verdict>,
    sink: Sink,
}

impl ModeSession for Inspector {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        self.history.extend_from_slice(samples);
        let excess = self.history.len().saturating_sub(SIZE);
        self.history.drain(..excess);
        self.since_report += samples.len();
        self.listen(samples);
        if self.history.len() < SIZE || self.since_report < self.rate as usize / 5 {
            return;
        }
        self.since_report = 0;
        let spectrum = self.analyzer.dbfs_ending_at(&self.history, SIZE);
        let bin = self.rate as f32 / SIZE as f32;
        let Some(m) = measure(&spectrum, bin, self.target as f32, SPAN_HZ as f32) else { return };
        let snr = m.peak_dbfs - m.noise_dbfs;
        let present = snr > 25.0 && m.peak_dbfs > -70.0;
        let field = |label: &str, value: String| Field { label: label.into(), value };
        let or_none = |v: String| if present { v } else { "unavailable".into() };
        let fields = vec![
            field("Signal", if present { "present" } else { "none detected" }.into()),
            field("Peak frequency", or_none(format!("{:.1} Hz", m.peak_hz))),
            field("Peak level", format!("{:.1} dBFS", m.peak_dbfs)),
            field("Noise (median bin)", format!("{:.1} dBFS", m.noise_dbfs)),
            field("SNR (peak bin / median bin)", or_none(format!("{snr:.1} dB"))),
            field("Width at -26 dB", or_none(format!("{:.0} Hz", m.bandwidth_hz))),
            field("Likely modulation (advisory)", self.modulation()),
            field("Classifier tested on", "synthetic signals only, not off air".into()),
        ];
        let end = start_s + samples.len() as f64 / f64::from(self.rate);
        self.sink.emit(end, Output::Measurements { fields });
    }

    fn set_analysis_frequency(&mut self, hz: f64) {
        self.target = hz;
        self.forget();
    }

    fn gap(&mut self) {
        self.forget();
    }
}

impl Inspector {
    fn forget(&mut self) {
        self.history.clear();
        self.recent.clear();
        self.since_guess = 0;
        self.guess = None;
    }

    /// Judges the last few seconds, once a second.
    fn listen(&mut self, samples: &[f32]) {
        let rate = f64::from(self.rate);
        self.recent.extend_from_slice(samples);
        let excess = self.recent.len().saturating_sub((WINDOW_S * rate) as usize);
        self.recent.drain(..excess);
        self.since_guess += samples.len();
        if self.recent.len() >= (MIN_S * rate) as usize && self.since_guess >= self.rate as usize {
            self.since_guess = 0;
            self.guess = Some(classify(&self.recent, self.rate, self.target));
        }
    }

    fn modulation(&self) -> String {
        match self.guess {
            None => format!("unknown (needs {MIN_S:.0} s of audio)"),
            Some(Verdict { class: None, .. }) => "unknown".into(),
            Some(Verdict { class: Some(class), confidence }) => {
                format!("{}, rule fit {:.0}%", class.name(), confidence * 100.0)
            }
        }
    }
}
