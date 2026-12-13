//! fldigi's receive-only measuring modes, ported from its sources (GPL-3.0-or-later,
//! Dave Freese W1HKJ and authors; wwv/wwv.cxx, wwv/analysis.cxx and fmt/fmt.cxx
//! at the commit in VENDORED.md). The signal processing is followed; fldigi's
//! windows, log files and clock handling are not, and a figure is shown only
//! while there is a carrier to measure.

use crate::base64;
use shackstack_domain::module::*;
use shackstack_dsp::Resampler;
use std::collections::{BTreeMap, VecDeque};
use std::f64::consts::{PI, TAU};

const RATE: u32 = 8000;
/// Samples in one transform: about a second.
const WINDOW: usize = 8192;
/// A carrier counts when it stands this far above the middle of the bins around it.
const PRESENT: f64 = 6.0;

/// Peak amplitude of the sinusoid at `hz` in `audio`, through a Blackman window.
fn amplitude(audio: &[f64], window: &[f64], hz: f64) -> f64 {
    let (sin, cos) = (TAU * hz / f64::from(RATE)).sin_cos();
    let (mut c, mut s) = (1.0f64, 0.0f64);
    let (mut re, mut im, mut sum) = (0.0, 0.0, 0.0);
    for (&x, &w) in audio.iter().zip(window) {
        re += w * x * c;
        im += w * x * s;
        sum += w;
        (c, s) = (c * cos - s * sin, s * cos + c * sin);
    }
    2.0 * re.hypot(im) / sum
}

fn blackman(n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| {
            let x = i as f64 / (n - 1) as f64;
            0.42 - 0.5 * (TAU * x).cos() + 0.08 * (2.0 * TAU * x).cos()
        })
        .collect()
}

/// Whether `level` at `hz` is a carrier and not just the noise there.
fn present(audio: &[f64], window: &[f64], hz: f64, level: f64) -> bool {
    let mut around: Vec<f64> = (0..12)
        .flat_map(|k| {
            let away = 8.0 + 3.0 * f64::from(k);
            [hz - away, hz + away]
        })
        .map(|f| amplitude(audio, window, f))
        .collect();
    around.sort_by(f64::total_cmp);
    level > 1e-5 && level > PRESENT * around[around.len() / 2]
}

/// The strongest carrier within `range` of `near`: fldigi's two-bin estimator,
/// started from a coarse search.
fn carrier(audio: &[f64], window: &[f64], near: f64, range: f64) -> Option<(f64, f64)> {
    let steps = (range * 2.0).ceil() as i32;
    let mut hz = (-steps..=steps)
        .map(|k| near + f64::from(k) * 0.5)
        .map(|f| (f, amplitude(audio, window, f)))
        .max_by(|a, b| a.1.total_cmp(&b.1))?
        .0;
    let n = audio.len() as f64;
    let bin = f64::from(RATE) / n;
    let slope = (PI / (2.0 * n)).tan();
    // Under a wide window each step goes only part of the way, so repeat.
    for _ in 0..40 {
        let low = amplitude(audio, window, hz - 0.5 * bin);
        let high = amplitude(audio, window, hz + 0.5 * bin);
        if low + high <= 0.0 {
            return None;
        }
        let step = f64::from(RATE) / PI * ((high - low) / (high + low) * slope).atan();
        hz += step;
        if step.abs() < 1e-4 {
            break;
        }
    }
    let level = amplitude(audio, window, hz);
    ((hz - near).abs() <= range + 0.5 && present(audio, window, hz, level)).then_some((hz, level))
}

fn decibels(level: f64) -> String {
    format!("{:.1} dBFS", 20.0 * level.max(1e-6).log10())
}

fn field(label: &str, value: String) -> Field {
    Field { label: label.into(), value }
}

const UNAVAILABLE: &str = "unavailable";

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Kind {
    Wwv,
    Analysis,
    Fmt,
}

pub(crate) struct Measure(pub Kind);

const WWV_DIALS: [u64; 5] = [2_500_000, 5_000_000, 10_000_000, 15_000_000, 20_000_000];

impl ModeProvider for Measure {
    fn manifest(&self) -> ModuleManifest {
        match self.0 {
            Kind::Wwv => ModuleManifest::receive(
                "shackstack.mode.wwv",
                "WWV ticks",
                "Measurement",
                "fldigi's WWV display: one line a second of the 1000 Hz tick. A line that leans \
                 shows the sound card's clock error.",
                ViewKind::Picture,
            )
            .tuned("am", &WWV_DIALS),
            Kind::Analysis => ModuleManifest::receive(
                "shackstack.mode.freq-analysis",
                "Frequency analysis",
                "Measurement",
                "fldigi's analysis mode: the audio frequency of one steady carrier within 4 Hz of \
                 the chosen frequency, averaged over 4 seconds.",
                ViewKind::Measurements,
            ),
            Kind::Fmt => {
                let mut m = ModuleManifest::receive(
                    "shackstack.mode.fmt",
                    "Frequency measurement test",
                    "Measurement",
                    "fldigi's FMT estimator: the audio frequency of the carrier near the chosen \
                     frequency, and of a reference carrier if one is set, with the first corrected \
                     by the reference's error.",
                    ViewKind::Measurements,
                );
                m.settings = vec![
                    crate::setting(
                        "reference",
                        "Reference carrier (Hz of audio, 0 = none)",
                        0.0,
                        3500.0,
                        0.0,
                    ),
                    crate::setting("range", "Search each side (Hz)", 1.0, 20.0, 5.0),
                ];
                m
            }
        }
    }

    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        let resampler =
            Resampler::new(config.sample_rate, RATE, 0.45 * f64::from(RATE.min(config.sample_rate)));
        let setting = |key: &str, default: f64| config.settings.get(key).copied().unwrap_or(default);
        Ok(match self.0 {
            Kind::Wwv => Box::new(Wwv::new(resampler, sink)),
            kind => Box::new(Meter {
                kind,
                resampler,
                audio: VecDeque::new(),
                since: 0,
                center: config.analysis_hz,
                reference: setting("reference", 0.0),
                range: setting("range", 5.0).clamp(1.0, 20.0),
                window: blackman(WINDOW),
                sink,
            }),
        })
    }

    fn prepare(
        &self,
        _message: &str,
        _audio_hz: f64,
        _sample_rate: u32,
        _settings: &BTreeMap<String, f64>,
    ) -> Result<Prepared, ModuleError> {
        Err(ModuleError("This mode only receives.".into()))
    }
}

/// Analysis keeps 5 seconds, so that the filter has settled over the 4 it averages.
const ANALYSIS_KEEP: usize = 5 * RATE as usize;

struct Meter {
    kind: Kind,
    resampler: Resampler,
    audio: VecDeque<f64>,
    /// Samples since the last report.
    since: usize,
    center: f64,
    reference: f64,
    range: f64,
    window: Vec<f64>,
    sink: Sink,
}

/// fldigi's analysis mode: mixed to zero, filtered to 4 Hz, the frequency taken
/// from the turn between successive samples over 4 seconds.
fn analyse(audio: &[f64], center: f64) -> Option<(f64, f64)> {
    const SHRINK: usize = 40;
    const SHORT_RATE: f64 = RATE as f64 / SHRINK as f64;
    let step = TAU * center / f64::from(RATE);
    let low: Vec<(f64, f64)> = audio
        .as_chunks::<SHRINK>()
        .0
        .iter()
        .enumerate()
        .map(|(n, block)| {
            block.iter().enumerate().fold((0.0, 0.0), |(re, im), (i, &x)| {
                let (s, c) = (step * (n * SHRINK + i) as f64).sin_cos();
                (re + x * c / SHRINK as f64, im - x * s / SHRINK as f64)
            })
        })
        .collect();
    let taps: Vec<f64> = {
        let n = 201;
        let w = 2.0 * 4.4 / SHORT_RATE;
        let mut taps: Vec<f64> = (0..n)
            .map(|i| {
                let t = i as f64 - 100.0;
                let sinc = if t == 0.0 { w } else { (PI * w * t).sin() / (PI * t) };
                sinc * (0.54 - 0.46 * (TAU * i as f64 / (n - 1) as f64).cos())
            })
            .collect();
        let sum: f64 = taps.iter().sum();
        taps.iter_mut().for_each(|v| *v /= sum);
        taps
    };
    let filtered: Vec<(f64, f64)> = low
        .windows(taps.len())
        .map(|w| w.iter().zip(&taps).fold((0.0, 0.0), |(re, im), (z, t)| (re + z.0 * t, im + z.1 * t)))
        .collect();
    let (mut re, mut im, mut level) = (0.0, 0.0, 0.0);
    for pair in filtered.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        re += a.0 * b.0 + a.1 * b.1;
        im += a.0 * b.1 - a.1 * b.0;
        level += b.0.hypot(b.1);
    }
    let count = filtered.len().checked_sub(1).filter(|&n| n > 0)?;
    Some((im.atan2(re) * SHORT_RATE / TAU, 2.0 * level / count as f64))
}

impl Meter {
    fn report(&mut self, at_s: f64) {
        let audio = self.audio.make_contiguous();
        let fields = if self.kind == Kind::Analysis {
            let latest = &audio[audio.len() - WINDOW..];
            let found = analyse(audio, self.center).filter(|&(offset, _)| {
                let hz = self.center + offset;
                offset.abs() <= 4.0 && present(latest, &self.window, hz, amplitude(latest, &self.window, hz))
            });
            let show = |f: &dyn Fn((f64, f64)) -> String| found.map_or(UNAVAILABLE.into(), f);
            vec![
                field("Frequency", show(&|(o, _)| format!("{:.3} Hz", self.center + o))),
                field("Offset", show(&|(o, _)| format!("{o:+.3} Hz"))),
                field("Level", show(&|(_, l)| decibels(l))),
            ]
        } else {
            let latest = &audio[audio.len() - WINDOW..];
            let unknown = carrier(latest, &self.window, self.center, self.range);
            let show = |found: Option<(f64, f64)>| {
                (
                    found.map_or(UNAVAILABLE.into(), |(hz, _)| format!("{hz:.3} Hz")),
                    found.map_or(UNAVAILABLE.into(), |(_, l)| decibels(l)),
                )
            };
            let (hz, level) = show(unknown);
            let mut fields = vec![field("Unknown", hz), field("Unknown level", level)];
            if self.reference > 0.0 {
                let reference = carrier(latest, &self.window, self.reference, self.range);
                let (hz, level) = show(reference);
                let corrected = unknown.zip(reference).map_or(UNAVAILABLE.into(), |((u, _), (r, _))| {
                    format!("{:.3} Hz", u - (r - self.reference))
                });
                fields.extend([
                    field("Reference", hz),
                    field("Reference level", level),
                    field("Corrected unknown", corrected),
                ]);
            }
            fields
        };
        self.sink.emit(at_s, Output::Measurements { fields });
    }
}

impl ModeSession for Meter {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        let keep = if self.kind == Kind::Analysis { ANALYSIS_KEEP } else { WINDOW };
        for v in self.resampler.push(samples) {
            self.audio.push_back(f64::from(v));
            if self.audio.len() > keep {
                self.audio.pop_front();
            }
            self.since += 1;
            if self.since >= RATE as usize && self.audio.len() == keep {
                self.since = 0;
                self.report(start_s);
            }
        }
    }

    fn set_analysis_frequency(&mut self, hz: f64) {
        if hz != self.center {
            self.center = hz;
            self.audio.clear();
        }
    }

    fn gap(&mut self) {
        self.audio.clear();
    }
}

/// Columns of a WWV line, one a millisecond.
const COLUMNS: usize = 1000;
/// Lines in one picture.
const LINES: u32 = 120;

/// wwv.cxx: the 1000 Hz tick mixed to zero, filtered to 200 Hz, one sample a
/// millisecond, each second scaled to its own strongest.
struct Wwv {
    resampler: Resampler,
    taps: Vec<f64>,
    mixed: VecDeque<(f64, f64)>,
    count: u64,
    smooth: VecDeque<f64>,
    line: Vec<f64>,
    y: u32,
    image: u32,
    sink: Sink,
}

impl Wwv {
    fn new(resampler: Resampler, sink: Sink) -> Self {
        let n = 257;
        let w = 2.0 * 100.0 / f64::from(RATE);
        let mut taps: Vec<f64> = (0..n)
            .map(|i| {
                let t = i as f64 - 128.0;
                let sinc = if t == 0.0 { w } else { (PI * w * t).sin() / (PI * t) };
                sinc * (0.54 - 0.46 * (TAU * i as f64 / (n - 1) as f64).cos())
            })
            .collect();
        let sum: f64 = taps.iter().sum();
        taps.iter_mut().for_each(|v| *v /= sum);
        Self {
            resampler,
            taps,
            mixed: VecDeque::new(),
            count: 0,
            smooth: VecDeque::new(),
            line: Vec::with_capacity(COLUMNS),
            y: 0,
            image: 1,
            sink,
        }
    }
}

impl ModeSession for Wwv {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        for v in self.resampler.push(samples) {
            // 1000 Hz at 8000 is eight samples a cycle.
            let (s, c) = (TAU * (self.count % 8) as f64 / 8.0).sin_cos();
            self.mixed.push_back((f64::from(v) * c, -f64::from(v) * s));
            if self.mixed.len() > self.taps.len() {
                self.mixed.pop_front();
            }
            self.count += 1;
            if !self.count.is_multiple_of(8) || self.mixed.len() < self.taps.len() {
                continue;
            }
            let (re, im) = self
                .mixed
                .iter()
                .zip(&self.taps)
                .fold((0.0, 0.0), |(re, im), (z, t)| (re + z.0 * t, im + z.1 * t));
            self.smooth.push_back(re.hypot(im));
            if self.smooth.len() > 16 {
                self.smooth.pop_front();
            }
            self.line.push(self.smooth.iter().sum::<f64>() / self.smooth.len() as f64);
            if self.line.len() < COLUMNS {
                continue;
            }
            let low = self.line.iter().copied().fold(f64::MAX, f64::min);
            let range = self.line.iter().copied().fold(0.0, f64::max) - low;
            let rgb: Vec<u8> = self
                .line
                .drain(..)
                .flat_map(|v| {
                    // Silence is black, not divided by nothing.
                    let g = if range > 1e-6 { (255.0 * (v - low) / range) as u8 } else { 0 };
                    [g, g, g]
                })
                .collect();
            self.sink.emit(
                start_s,
                Output::ImageRow {
                    image: self.image,
                    width: COLUMNS as u32,
                    height: LINES,
                    y: self.y,
                    rgb: base64(&rgb),
                },
            );
            self.y += 1;
            if self.y == LINES {
                self.y = 0;
                self.image += 1;
            }
        }
    }

    fn set_analysis_frequency(&mut self, _hz: f64) {}

    fn gap(&mut self) {
        self.mixed.clear();
        self.smooth.clear();
        self.line.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::sync_channel;

    /// Seeded noise of the given peak amplitude.
    fn noise(seed: u32, level: f64) -> impl FnMut() -> f64 {
        let mut seed = seed;
        move || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (f64::from(seed >> 16) / 32_768.0 - 1.0) * level
        }
    }

    fn run(kind: Kind, hz: f64, settings: &[(&str, f64)], audio: &[f32]) -> Vec<Output> {
        let (tx, rx) = sync_channel(1 << 16);
        let mut config = SessionConfig::new(12_000, hz);
        config.settings = settings.iter().map(|&(k, v)| (k.to_string(), v)).collect();
        let mut session = Measure(kind).create(config, Sink::new(0, tx)).unwrap();
        audio.chunks(4096).for_each(|block| session.process(block, 0.0));
        rx.try_iter().map(|t| t.output).collect()
    }

    fn tones(seed: u32, level: f64, seconds: usize, tones: &[(f64, f64)]) -> Vec<f32> {
        let mut hiss = noise(seed, level);
        (0..12_000 * seconds)
            .map(|i| {
                let t = i as f64 / 12_000.0;
                (tones.iter().map(|&(f, a)| a * (TAU * f * t).sin()).sum::<f64>() + hiss()) as f32
            })
            .collect()
    }

    fn last(outputs: &[Output]) -> BTreeMap<String, String> {
        let Some(Output::Measurements { fields }) = outputs.last() else { panic!("no measurement") };
        fields.iter().map(|f| (f.label.clone(), f.value.clone())).collect()
    }

    fn hz(fields: &BTreeMap<String, String>, label: &str) -> f64 {
        fields[label].trim_end_matches(" Hz").parse().unwrap_or_else(|_| panic!("{label}: {fields:?}"))
    }

    #[test]
    fn carriers_are_measured_to_a_few_millihertz() {
        for (seed, level, unknown, reference) in
            [(1, 0.01, 1501.234, 800.0), (7, 0.1, 1497.77, 799.4), (99, 0.3, 1503.05, 801.9)]
        {
            let audio = tones(seed, level, 8, &[(unknown, 0.3), (reference, 0.2)]);
            let got = last(&run(Kind::Fmt, 1500.0, &[("reference", 800.0)], &audio));
            println!("{seed}: {got:?}");
            assert!((hz(&got, "Unknown") - unknown).abs() < 0.01);
            assert!((hz(&got, "Reference") - reference).abs() < 0.01);
            assert!((hz(&got, "Corrected unknown") - (unknown - (reference - 800.0))).abs() < 0.05);
            let got = last(&run(Kind::Analysis, 1500.0, &[], &audio));
            println!("{seed}: {got:?}");
            assert!((hz(&got, "Frequency") - unknown).abs() < 0.03);
        }
    }

    #[test]
    fn noise_alone_is_not_a_frequency() {
        for seed in [1, 7, 99, 12345] {
            let audio = tones(seed, 0.3, 12, &[]);
            for kind in [Kind::Fmt, Kind::Analysis] {
                for output in run(kind, 1500.0, &[("reference", 800.0)], &audio) {
                    let Output::Measurements { fields } = output else { panic!("{output:?}") };
                    assert!(fields.iter().all(|f| f.value == UNAVAILABLE), "{seed} {kind:?}: {fields:?}");
                }
            }
        }
    }

    #[test]
    fn wwv_ticks_stand_in_one_column() {
        for seed in [1, 7, 99] {
            // A 25 ms tick each second, as fldigi's own generator makes it.
            let mut hiss = noise(seed, 0.05);
            let audio: Vec<f32> = (0..12_000 * 8)
                .map(|i| {
                    let t = i % 12_000;
                    let tick = if t < 300 { (TAU * 1000.0 * t as f64 / 12_000.0).sin() * 0.4 } else { 0.0 };
                    (tick + hiss()) as f32
                })
                .collect();
            let peaks: Vec<usize> = run(Kind::Wwv, 1500.0, &[], &audio)
                .into_iter()
                .map(|output| {
                    let Output::ImageRow { width, rgb, .. } = output else { panic!("{output:?}") };
                    assert_eq!(width, 1000);
                    let row = crate::tests::decode_base64(&rgb);
                    let bright: Vec<usize> = (0..1000).filter(|&x| row[x * 3] > 200).collect();
                    assert!(!bright.is_empty() && bright.len() < 60, "{bright:?}");
                    bright[0]
                })
                .collect();
            assert!(peaks.len() >= 7, "{peaks:?}");
            assert!(peaks.iter().all(|p| p.abs_diff(peaks[1]) <= 2), "{seed}: {peaks:?}");
        }
    }
}
