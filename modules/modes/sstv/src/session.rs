//! Feeds the demodulator, watches for headers, and drives the picture in progress.

use crate::demod::Demodulator;
use crate::modes::{by_vis, Mode};
use crate::picture::{acquire, Receiver};
use crate::vis::{Detector, Header, Window};
use shackstack_domain::module::{ModeSession, Output, Sink};

pub struct Session {
    /// The one mode this session accepts; `None` accepts any.
    only: Option<&'static Mode>,
    /// Still looking for sync pulses to start without a header: mode and search position.
    manual: Option<(&'static Mode, f64)>,
    sample_rate: u32,
    demodulator: Demodulator,
    detector: Detector,
    freq: Vec<f32>,
    base: u64,
    ms: f64,
    receiver: Option<Receiver>,
    images: u32,
    time_s: f64,
    sink: Sink,
}

fn emit(sink: &Sink, at_s: f64, outputs: &mut Vec<Output>) {
    for output in outputs.drain(..) {
        sink.emit(at_s, output);
    }
}

impl Session {
    pub fn new(
        only: Option<&'static Mode>,
        manual: Option<&'static Mode>,
        sample_rate: u32,
        sink: Sink,
    ) -> Self {
        let demodulator = Demodulator::new(sample_rate);
        let ms = demodulator.output_rate() / 1000.0;
        Self {
            only,
            manual: manual.map(|m| (m, 0.0)),
            sample_rate,
            demodulator,
            detector: Detector::default(),
            freq: Vec::new(),
            base: 0,
            ms,
            receiver: None,
            images: 0,
            time_s: 0.0,
            sink,
        }
    }

    fn start(&mut self, mode: &'static Mode, origin: f64, offset: f64, manual: bool, how: &str) {
        self.images += 1;
        let text = format!("SSTV {}, {}x{}, {how}\n", mode.name, mode.width, mode.height);
        self.sink.emit(self.time_s, Output::Text { text });
        self.receiver = Some(Receiver::new(mode, self.images, origin, offset, manual, self.ms));
    }

    fn run(&mut self, ended: bool) {
        let mut outputs = Vec::new();
        loop {
            let w = Window { freq: &self.freq, base: self.base, ms: self.ms };
            let header = self.detector.scan(w);
            let known = header.and_then(|h: Header| {
                let mode = by_vis(h.code).filter(|m| self.only.is_none_or(|o| o.vis == m.vis))?;
                Some((mode, h))
            });
            // A header ends whatever was being received before it.
            let limit = known.map_or(self.freq.len(), |(_, h)| {
                ((h.image_at as u64).saturating_sub(self.base) as usize).min(self.freq.len())
            });
            if let Some(receiver) = self.receiver.as_mut() {
                let w = Window { freq: &self.freq[..limit], base: self.base, ms: self.ms };
                receiver.advance(w, ended || known.is_some(), &mut outputs);
                emit(&self.sink, self.time_s, &mut outputs);
                if receiver.finished() {
                    self.receiver = None;
                }
            }
            if let Some((mode, h)) = known {
                self.manual = None;
                let origin = h.image_at + mode.lead_ms() * self.ms;
                self.start(mode, origin, h.offset_hz, false, &format!("VIS {}", h.code));
            }
            if header.is_none() {
                break;
            }
        }
        self.search_manual();
        if let Some(receiver) = self.receiver.as_mut() {
            let w = Window { freq: &self.freq, base: self.base, ms: self.ms };
            receiver.advance(w, ended, &mut outputs);
            emit(&self.sink, self.time_s, &mut outputs);
            if receiver.finished() {
                self.receiver = None;
            }
        }
        self.trim();
    }

    fn search_manual(&mut self) {
        while let Some((mode, from)) = self.manual {
            let period = mode.line_ms() * self.ms;
            let w = Window { freq: &self.freq, base: self.base, ms: self.ms };
            // Four lines, and one more for the search and a skipped first line.
            if (w.end() as f64) < from + 6.0 * period {
                break;
            }
            match acquire(w, mode, from) {
                Some((origin, offset)) => {
                    self.manual = None;
                    self.start(mode, origin, offset, true, "started without a header");
                }
                None => self.manual = Some((mode, from + period)),
            }
        }
    }

    /// Drops frequency samples nothing can still ask for.
    fn trim(&mut self) {
        let end = self.base as f64 + self.freq.len() as f64;
        let mut keep = self.detector.next().min(end) - 250.0 * self.ms;
        if let Some(receiver) = &self.receiver {
            keep = keep.min(receiver.keep_from());
        }
        if let Some((_, from)) = self.manual {
            keep = keep.min(from - 100.0 * self.ms);
        }
        let drop = (keep.max(0.0) as u64).saturating_sub(self.base) as usize;
        // In batches, so the buffer is not shifted on every block.
        if drop as f64 > 1000.0 * self.ms {
            self.freq.drain(..drop.min(self.freq.len()));
            self.base += drop as u64;
        }
    }
}

impl ModeSession for Session {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        self.time_s = start_s + samples.len() as f64 / f64::from(self.sample_rate);
        self.demodulator.push(samples, &mut self.freq);
        self.run(false);
    }

    fn set_analysis_frequency(&mut self, _hz: f64) {}

    fn source_ended(&mut self, at_s: f64) {
        self.time_s = at_s;
        // Flush the filter so the last line is complete.
        let silence = vec![0.0; self.demodulator.delay()];
        self.demodulator.push(&silence, &mut self.freq);
        self.run(true);
    }

    fn gap(&mut self) {
        self.demodulator = Demodulator::new(self.sample_rate);
        self.detector = Detector::default();
        self.freq.clear();
        self.base = 0;
        self.receiver = None;
        if let Some((_, from)) = self.manual.as_mut() {
            *from = 0.0;
        }
    }
}
