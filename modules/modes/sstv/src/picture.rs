//! One picture being received: find each line's sync pulse, fit a straight line
//! through them (which removes the slant of a mismatched sound card), and read the
//! pixels against that fit. When the picture ends, every row is read again with the
//! fit over all of them.

use crate::colour::to_rgb;
use crate::modes::*;
use crate::vis::{Window, MAX_OFFSET_HZ};
use shackstack_domain::module::{base64, Output};

/// Sync pulses needed before the line rate is measured rather than assumed.
const FIT_AFTER: usize = 4;
/// Largest sound card error followed.
const MAX_SLANT: f64 = 0.01;
/// A manually started picture ends after this many lines without a sync pulse.
const LOST_LINES: u32 = 10;

/// How much `from..` looks like a sync pulse of `len` samples: 1 for a perfect
/// one, with higher tones on both sides.
fn sync_score(w: Window, from: f64, len: f64, offset: f64) -> f64 {
    let low = |a: f64, b: f64| {
        let s = w.slice(a, b);
        let sum: f64 = s.iter().map(|&v| ((1400.0 - (f64::from(v) - offset)) / 100.0).clamp(0.0, 1.0)).sum();
        sum / s.len().max(1) as f64
    };
    low(from, from + len) - (low(from - len, from) + low(from + len, from + 2.0 * len)) / 2.0
}

fn find_sync(w: Window, expected: f64, reach: f64, len: f64, offset: f64) -> Option<f64> {
    let reach = reach.round() as i64;
    let (at, score) = (-reach..=reach)
        .map(|d| {
            let at = expected + d as f64;
            (at, sync_score(w, at, len, offset))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    (score > 0.5).then_some(at)
}

/// For a start without a header: looks for four sync pulses a line apart, the
/// first within one line of `from`. Returns where the first line starts and the
/// mistuning.
pub fn acquire(w: Window, mode: &Mode, from: f64) -> Option<(f64, f64)> {
    let period = mode.line_ms() * w.ms;
    let (sync_at, sync_len) = mode.sync_ms();
    let len = sync_len * w.ms;
    // Running count of samples low enough to be sync.
    let origin = (from - len).max(w.base as f64);
    let region = w.slice(origin, from + 4.0 * period + 3.0 * len);
    let mut sums = Vec::with_capacity(region.len() + 1);
    let mut total = 0.0;
    sums.push(0.0);
    for &v in region {
        total += ((1400.0 - f64::from(v)) / 100.0).clamp(0.0, 1.0);
        sums.push(total);
    }
    let low = |a: f64, b: f64| {
        let index = |v: f64| ((v - origin).round().max(0.0) as usize).min(region.len());
        (sums[index(b)] - sums[index(a)]) / (b - a).max(1.0)
    };
    let score = |p: f64| {
        (0..4)
            .map(|k| {
                let at = p + f64::from(k) * period;
                low(at, at + len) - (low(at - len, at) + low(at + len, at + 2.0 * len)) / 2.0
            })
            .sum::<f64>()
            / 4.0
    };
    let (at, best) = (0..period as usize)
        .map(|i| {
            let p = from + i as f64;
            (p, score(p))
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    if best <= 0.5 {
        return None;
    }
    let offset = (0..4)
        .filter_map(|k| {
            let start = at + f64::from(k) * period;
            w.mean(start + 0.2 * len, start + 0.8 * len)
        })
        .sum::<f64>()
        / 4.0
        - SYNC_HZ;
    let mut start = at - sync_at * w.ms;
    while start < w.base as f64 {
        start += period;
    }
    // A Robot 36 picture must begin on an R-Y line, whose separator is low.
    if mode.family == Family::Robot36 {
        let separator = start + (9.0 + 3.0 + mode.scan_ms) * w.ms;
        if w.mean(separator + w.ms, separator + 3.5 * w.ms)? - offset > CENTRE_HZ {
            start += period;
        }
    }
    Some((start, offset.clamp(-MAX_OFFSET_HZ, MAX_OFFSET_HZ)))
}

/// The scans of one transmitted line.
struct Line {
    scans: Vec<(Channel, Vec<f64>)>,
}

impl Line {
    fn get(&self, channel: Channel, x: usize) -> f64 {
        self.scans.iter().find(|s| s.0 == channel).map_or(0.0, |s| s.1[x])
    }
}

pub struct Receiver {
    pub mode: &'static Mode,
    image: u32,
    offset: f64,
    manual: bool,
    /// Nominal start of the first line.
    origin: f64,
    /// Samples per millisecond.
    ms: f64,
    next: u32,
    /// Line number and measured sync position.
    syncs: Vec<(u32, f64)>,
    /// Line start and line length used when each line was last read.
    used: Vec<(f64, f64)>,
    missed: u32,
    /// The R-Y line of a Robot 36 pair, waiting for its partner.
    held: Option<Line>,
    finished: bool,
}

impl Receiver {
    pub fn new(mode: &'static Mode, image: u32, origin: f64, offset: f64, manual: bool, ms: f64) -> Self {
        Self {
            mode,
            image,
            offset,
            manual,
            origin,
            ms,
            next: 0,
            syncs: Vec::new(),
            used: Vec::new(),
            missed: 0,
            held: None,
            finished: false,
        }
    }

    pub fn finished(&self) -> bool {
        self.finished
    }

    /// Oldest sample the final pass will need.
    pub fn keep_from(&self) -> f64 {
        self.origin - 100.0 * self.ms
    }

    /// Start of line `n` and the length of a line, from the sync pulses so far.
    fn fit(&self) -> (f64, f64) {
        let nominal = self.mode.line_ms() * self.ms;
        let sync_at = self.mode.sync_ms().0 * self.ms;
        let median = |period: f64, points: &[(u32, f64)]| {
            let mut starts: Vec<f64> = points.iter().map(|&(n, p)| p - f64::from(n) * period).collect();
            starts.sort_by(f64::total_cmp);
            starts.get(starts.len() / 2).map(|s| s - sync_at * period / nominal)
        };
        if self.syncs.len() < FIT_AFTER {
            return (median(nominal, &self.syncs).unwrap_or(self.origin), nominal);
        }
        let mut points = self.syncs.clone();
        let mut slope = nominal;
        // Least squares, then once more without the outliers.
        for _ in 0..2 {
            let count = points.len() as f64;
            let mx = points.iter().map(|p| f64::from(p.0)).sum::<f64>() / count;
            let my = points.iter().map(|p| p.1).sum::<f64>() / count;
            let sxx: f64 = points.iter().map(|p| (f64::from(p.0) - mx).powi(2)).sum();
            let sxy: f64 = points.iter().map(|p| (f64::from(p.0) - mx) * (p.1 - my)).sum();
            if sxx <= 0.0 {
                break;
            }
            slope = (sxy / sxx).clamp(nominal * (1.0 - MAX_SLANT), nominal * (1.0 + MAX_SLANT));
            let kept: Vec<(u32, f64)> = points
                .iter()
                .copied()
                .filter(|p| (p.1 - my - slope * (f64::from(p.0) - mx)).abs() < 1.0 * self.ms)
                .collect();
            if kept.len() < FIT_AFTER {
                break;
            }
            points = kept;
        }
        (median(slope, &points).unwrap_or(self.origin), slope)
    }

    fn read(&self, w: Window, line: u32, start: f64, length: f64) -> Line {
        let stretch = length / self.mode.line_ms();
        let width = self.mode.width as usize;
        let mut at = start;
        let mut scans = Vec::new();
        for (part, ms) in self.mode.parts(line) {
            let span = ms * stretch;
            if let Part::Scan(channel) = part {
                let pixel = span / width as f64;
                let values = (0..width)
                    .map(|x| {
                        let from = at + x as f64 * pixel;
                        // The middle of the pixel, clear of its neighbours' edges.
                        let hz = w.mean(from + 0.1 * pixel, from + 0.9 * pixel.max(1.25)).unwrap_or(0.0);
                        ((hz - self.offset - BLACK_HZ) * 255.0 / (WHITE_HZ - BLACK_HZ)).clamp(0.0, 255.0)
                    })
                    .collect();
                scans.push((channel, values));
            }
            at += span;
        }
        Line { scans }
    }

    /// Turns a line into picture rows.
    fn paint(&mut self, n: u32, line: Line, out: &mut Vec<Output>) {
        use Channel::*;
        let width = self.mode.width as usize;
        let mut row = |y: u32, pixel: &dyn Fn(usize) -> [u8; 3]| {
            let rgb: Vec<u8> = (0..width).flat_map(pixel).collect();
            out.push(Output::ImageRow {
                image: self.image,
                width: self.mode.width,
                height: self.mode.height,
                y,
                rgb: base64(&rgb),
            });
        };
        let yc =
            |l: &Line, luma: Channel, x: usize| to_rgb(l.get(luma, x), l.get(RedDiff, x), l.get(BlueDiff, x));
        match self.mode.family {
            Family::Martin | Family::Scottie => {
                row(n, &|x| [Red, Green, Blue].map(|c| line.get(c, x).round() as u8))
            }
            Family::Robot72 => row(n, &|x| yc(&line, Luma, x)),
            Family::Pd => {
                row(2 * n, &|x| yc(&line, Luma, x));
                row(2 * n + 1, &|x| yc(&line, LumaNext, x));
            }
            Family::Robot36 => {
                if n.is_multiple_of(2) {
                    self.held = Some(line);
                } else if let Some(first) = self.held.take() {
                    for (y, luma) in [(n - 1, &first), (n, &line)] {
                        row(y, &|x| to_rgb(luma.get(Luma, x), first.get(RedDiff, x), line.get(BlueDiff, x)));
                    }
                }
            }
        }
    }

    /// Reads every line that has fully arrived. `ended` means no more samples.
    pub fn advance(&mut self, w: Window, ended: bool, out: &mut Vec<Output>) {
        while !self.finished && self.next < self.mode.lines() {
            let n = self.next;
            let (start, period) = self.fit();
            let (sync_at, sync_len) = self.mode.sync_ms();
            let stretch = period / (self.mode.line_ms() * self.ms);
            let len = sync_len * self.ms;
            let nominal_sync = start + f64::from(n) * period + sync_at * self.ms * stretch;
            // Until the rate is known, predict from the last pulse seen.
            let expected = match self.syncs.last() {
                Some(&(m, at)) if self.syncs.len() < FIT_AFTER => at + f64::from(n - m) * period,
                _ => nominal_sync,
            };
            let reach = 5.0 * self.ms;
            let line_end = start + f64::from(n + 1) * period;
            let need = if ended {
                line_end - 3.0 * self.ms
            } else {
                line_end.max(expected + reach + 2.0 * len) + reach
            };
            if (w.end() as f64) < need {
                break;
            }
            match find_sync(w, expected, reach, len, self.offset) {
                Some(at) => {
                    self.syncs.push((n, at));
                    self.missed = 0;
                }
                None => self.missed += 1,
            }
            let (start, period) = self.fit();
            let at = start + f64::from(n) * period;
            let line = self.read(w, n, at, period);
            self.used.push((at, period));
            self.paint(n, line, out);
            self.next += 1;
            if self.manual && self.missed >= LOST_LINES {
                self.finish(w, out);
            }
        }
        if !self.finished && (self.next == self.mode.lines() || ended) {
            self.finish(w, out);
        }
    }

    /// Ends the picture, reading it again if the fit has moved since.
    pub fn finish(&mut self, w: Window, out: &mut Vec<Output>) {
        if std::mem::replace(&mut self.finished, true) {
            return;
        }
        let (start, period) = self.fit();
        let moved = self.used.iter().enumerate().any(|(n, &(at, length))| {
            (at - start - n as f64 * period).abs() > 0.1 * self.ms || (length - period).abs() > 0.1 * self.ms
        });
        if moved {
            self.held = None;
            for n in 0..self.next {
                let line = self.read(w, n, start + f64::from(n) * period, period);
                self.paint(n, line, out);
            }
        }
    }
}
