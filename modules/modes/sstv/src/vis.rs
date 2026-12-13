//! Finds the calibration header in the demodulated frequency.

use crate::modes::{CENTRE_HZ, SYNC_HZ};

/// Largest mistuning accepted, in hertz.
pub const MAX_OFFSET_HZ: f64 = 150.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Header {
    pub code: u8,
    /// Where the picture starts, in frequency samples from the start of the source.
    pub image_at: f64,
    /// How far the signal is mistuned.
    pub offset_hz: f64,
}

/// A stretch of frequency samples addressed from the start of the source.
#[derive(Clone, Copy)]
pub struct Window<'a> {
    pub freq: &'a [f32],
    pub base: u64,
    /// Samples per millisecond.
    pub ms: f64,
}

impl Window<'_> {
    pub fn end(&self) -> u64 {
        self.base + self.freq.len() as u64
    }

    pub fn slice(&self, from: f64, to: f64) -> &[f32] {
        let clamp = |v: f64| (v.round().max(self.base as f64) as u64 - self.base) as usize;
        let a = clamp(from).min(self.freq.len());
        &self.freq[a..clamp(to).clamp(a, self.freq.len())]
    }

    pub fn mean(&self, from: f64, to: f64) -> Option<f64> {
        let s = self.slice(from, to);
        (!s.is_empty()).then(|| s.iter().map(|&v| f64::from(v)).sum::<f64>() / s.len() as f64)
    }

    fn mean_ms(&self, at: f64, from: f64, to: f64) -> f64 {
        self.mean(at + from * self.ms, at + to * self.ms).unwrap_or(0.0)
    }

    /// Reads a header whose start bit begins at `at`. The second value is the
    /// misfit, lower being better.
    fn read(&self, at: f64) -> Option<(Header, f64)> {
        // Cheapest rejection first: the start bit.
        let start = self.mean_ms(at, 5.0, 25.0);
        if (start - SYNC_HZ).abs() > MAX_OFFSET_HZ + 60.0 {
            return None;
        }
        let leader = self.mean_ms(at, -200.0, -5.0);
        let offset = leader - CENTRE_HZ;
        if offset.abs() > MAX_OFFSET_HZ || (start - offset - SYNC_HZ).abs() > 60.0 {
            return None;
        }
        let stop = self.mean_ms(at, 275.0, 295.0) - offset;
        if (stop - SYNC_HZ).abs() > 60.0 {
            return None;
        }
        let mut misfit = (start - offset - SYNC_HZ).abs() + (stop - SYNC_HZ).abs();
        let mut word = 0u8;
        for i in 0..8 {
            let from = 30.0 + 30.0 * f64::from(i);
            let hz = self.mean_ms(at, from + 5.0, from + 25.0) - offset;
            let one = hz < SYNC_HZ;
            let error = (hz - if one { 1100.0 } else { 1300.0 }).abs();
            if error > 70.0 {
                return None;
            }
            misfit += error;
            word |= u8::from(one) << i;
        }
        if !word.count_ones().is_multiple_of(2) {
            return None;
        }
        let steady = self.slice(at - 200.0 * self.ms, at - 5.0 * self.ms);
        let near = steady.iter().filter(|&&v| (f64::from(v) - leader).abs() < 100.0).count();
        if near * 5 < steady.len() * 4 {
            return None;
        }
        Some((Header { code: word & 0x7F, image_at: at + 300.0 * self.ms, offset_hz: offset }, misfit))
    }

    /// The falling edge from leader to start bit nearest `at`.
    fn edge(&self, at: f64) -> f64 {
        let step = |p: f64| self.mean_ms(p, -10.0, 0.0) - self.mean_ms(p, 0.0, 10.0);
        let reach = (10.0 * self.ms) as i64;

        (-reach..=reach).map(|d| at + d as f64).max_by(|&a, &b| step(a).total_cmp(&step(b))).unwrap_or(at)
    }
}

#[derive(Default)]
pub struct Detector {
    /// Next start-bit position to try.
    next: f64,
}

impl Detector {
    pub fn next(&self) -> f64 {
        self.next
    }

    /// The next header whose start bit has been received in full, if any.
    pub fn scan(&mut self, w: Window) -> Option<Header> {
        self.next = self.next.max(w.base as f64 + 200.0 * w.ms);
        // 310 ms of signal after the candidate, plus the refinement's reach.
        while self.next + 330.0 * w.ms < w.end() as f64 {
            if w.read(self.next).is_some() {
                let best = (0..12)
                    .filter_map(|i| w.read(self.next + f64::from(i) * w.ms))
                    .min_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((mut header, _)) = best {
                    let at = header.image_at - 300.0 * w.ms;
                    header.image_at = w.edge(at) + 300.0 * w.ms;
                    self.next = header.image_at;
                    return Some(header);
                }
            }
            self.next += w.ms;
        }
        None
    }
}
