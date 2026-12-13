//! Decode, remove what was decoded, and decode the remainder again, so that
//! weaker stations hidden under stronger ones can be heard.

use crate::ffi::{decode_once, Calls, Decode};
use crate::gfsk;

/// Each further pass runs only if the one before it found something new.
const PASSES: usize = 4;

pub fn decode(samples: &[f32], sample_rate: u32, ft4: bool, calls: &mut Calls) -> Option<Vec<Decode>> {
    let mut all = decode_once(samples, sample_rate, ft4, calls)?;
    if all.is_empty() {
        return Some(all);
    }
    // The decoder clamps hostile input; subtraction must work on the same audio.
    let mut residual: Vec<f32> =
        samples.iter().map(|&v| if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 }).collect();
    let mut newest = 0;
    for _ in 1..PASSES {
        for d in &all[newest..] {
            subtract(&mut residual, sample_rate, ft4, d);
        }
        newest = all.len();
        for d in decode_once(&residual, sample_rate, ft4, calls)? {
            // As within one pass, a text is reported once per slot: a second
            // copy elsewhere is far more often an image than a second station.
            if !all.iter().any(|k| k.message == d.message) {
                all.push(d);
            }
        }
        if all.len() == newest {
            break;
        }
    }
    Some(all)
}

/// A unit-amplitude copy of a transmission as cosine and sine.
struct Reference {
    cos: Vec<f32>,
    sin: Vec<f32>,
}

impl Reference {
    fn new(tones: &[u8], ft4: bool, hz: f64, rate: u32) -> Self {
        let (cos, sin) = gfsk::quadrature(tones, ft4, hz, rate);
        Self { cos, sin }
    }

    /// The received audio mixed with this reference, summed over `len`-sample
    /// pieces, for a transmission starting at `start`.
    fn mix(&self, audio: &[f32], start: isize, len: usize) -> Vec<(f64, f64)> {
        let pieces = self.cos.chunks(len).zip(self.sin.chunks(len));
        let mix = |(k, (cos, sin)): (usize, (&[f32], &[f32]))| {
            let first = start + (k * len) as isize;
            let skip = (-first).clamp(0, cos.len() as isize) as usize;
            let from = (first + skip as isize).clamp(0, audio.len() as isize) as usize;
            let (i, q) = dot(&audio[from..], &cos[skip..], &sin[skip..]);
            (f64::from(i), f64::from(q))
        };
        pieces.enumerate().map(mix).collect()
    }
}

/// Both correlations over the shortest of the three slices, in lanes the
/// compiler can vectorise.
fn dot(audio: &[f32], cos: &[f32], sin: &[f32]) -> (f32, f32) {
    const LANES: usize = 8;
    let n = audio.len().min(cos.len()).min(sin.len());
    let (mut i, mut q) = ([0.0f32; LANES], [0.0f32; LANES]);
    let chunks = audio[..n].as_chunks::<LANES>().0.iter().zip(cos[..n].as_chunks::<LANES>().0.iter());
    for ((a, c), s) in chunks.zip(sin[..n].as_chunks::<LANES>().0.iter()) {
        for k in 0..LANES {
            i[k] += a[k] * c[k];
            q[k] += a[k] * s[k];
        }
    }
    let (mut i, mut q) = (i.iter().sum::<f32>(), q.iter().sum::<f32>());
    for k in n - n % LANES..n {
        i += audio[k] * cos[k];
        q += audio[k] * sin[k];
    }
    (i, q)
}

/// Energy explained when `pieces` are added coherently in groups of `group`,
/// after shifting the reference by `shift` radians per piece. Adding the groups
/// by energy keeps slow fading and drift from cancelling.
fn energy(pieces: &[(f64, f64)], group: usize, shift: f64) -> f64 {
    let mut total = 0.0;
    for (g, chunk) in pieces.chunks(group).enumerate() {
        let (mut i, mut q) = (0.0, 0.0);
        for (k, &(c, s)) in chunk.iter().enumerate() {
            let (sin, cos) = (shift * (g * group + k) as f64).sin_cos();
            i += c * cos - s * sin;
            q += c * sin + s * cos;
        }
        total += i * i + q * q;
    }
    total
}

/// Removes one decoded transmission, following its slowly varying level and phase.
fn subtract(audio: &mut [f32], rate: u32, ft4: bool, d: &Decode) {
    let symbol_s: f64 = if ft4 { 0.048 } else { 0.16 };
    let symbol = (symbol_s * f64::from(rate)).round() as usize;
    // The reported time includes one symbol of analysis delay, and both time and
    // frequency are quantised, so search around them.
    let nominal = ((f64::from(d.time_s) - symbol_s) * f64::from(rate)).round() as isize;
    // Short pieces, so that a frequency offset is a phase step from one to the next.
    let piece = symbol / 8;
    let group = 16;
    let step = (symbol / 16) as isize;
    let at_reported = Reference::new(&d.tones, ft4, f64::from(d.freq_hz), rate);
    let fit_at = |r: &Reference, s: isize| energy(&r.mix(audio, s, piece), group, 0.0);
    let start = best((-4..=4).map(|k| nominal + k * 2 * step), |&s| fit_at(&at_reported, s));
    let pieces = at_reported.mix(audio, start, piece);
    let spacing = 1.0 / symbol_s;
    let piece_s = piece as f64 / f64::from(rate);
    let offset = best((-6..=6).map(|k| f64::from(k) * spacing / 24.0), |&hz| {
        energy(&pieces, group, std::f64::consts::TAU * hz * piece_s)
    });
    let reference = Reference::new(&d.tones, ft4, f64::from(d.freq_hz) + offset, rate);
    let start = best((-2..=2).map(|k| start + k * step / 2), |&s| fit_at(&reference, s));

    let n = reference.cos.len();
    let len = audio.len();
    let sample = move |i: usize| usize::try_from(start + i as isize).ok().filter(|&a| a < len);
    // Running sums of the mixed-down signal give a low-pass of the complex level.
    let mut sum_i = vec![0.0f64; n + 1];
    let mut sum_q = vec![0.0f64; n + 1];
    let mut count = vec![0u32; n + 1];
    for k in 0..n {
        let v = sample(k).map(|a| audio[a]);
        sum_i[k + 1] = sum_i[k] + f64::from(v.unwrap_or(0.0) * reference.cos[k]);
        sum_q[k + 1] = sum_q[k] + f64::from(v.unwrap_or(0.0) * reference.sin[k]);
        count[k + 1] = count[k] + u32::from(v.is_some());
    }
    let half = symbol * 3 / 8;
    for k in 0..n {
        let Some(a) = sample(k) else { continue };
        let (from, to) = (k.saturating_sub(half), (k + half).min(n));
        let weight = 2.0 / f64::from((count[to] - count[from]).max(1));
        let i = (sum_i[to] - sum_i[from]) * weight;
        let q = (sum_q[to] - sum_q[from]) * weight;
        audio[a] -= (i as f32) * reference.cos[k] + (q as f32) * reference.sin[k];
    }
}

fn best<T: Copy>(options: impl Iterator<Item = T>, score: impl Fn(&T) -> f64) -> T {
    let scored = options.map(|o| (score(&o), o));
    scored.max_by(|a, b| a.0.total_cmp(&b.0)).expect("at least one option").1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_weak_station_under_a_strong_one_is_recovered() {
        let rate = 12_000;
        let mut audio = vec![0.0f32; 15 * rate as usize];
        let mut state = 7u32;
        for v in &mut audio {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *v = ((state >> 16) as f32 / 65_536.0 - 0.5) * 0.02;
        }
        for (message, hz, level) in [("CQ N0ABC AA00", 1000.0, 0.5), ("CQ N0XYZ BB11", 1009.0, 0.04)] {
            let (_, tones) = crate::encode(message, false).unwrap();
            for (i, s) in gfsk::synthesize(&tones, false, hz, rate).iter().enumerate() {
                audio[rate as usize / 2 + i] += s * level;
            }
        }
        let texts = |found: Vec<Decode>| found.into_iter().map(|d| d.message).collect::<Vec<_>>();
        let single = texts(decode_once(&audio, rate, false, &mut Calls::new()).unwrap());
        let multi = texts(decode(&audio, rate, false, &mut Calls::new()).unwrap());
        assert_eq!(single, ["CQ N0ABC AA00"]);
        assert_eq!(multi, ["CQ N0ABC AA00", "CQ N0XYZ BB11"]);
    }

    /// Subtraction leaves residue; it must never turn into a message nobody sent.
    /// `cargo test --release -p shackstack-mode-ft8 -- --ignored crowded`
    #[test]
    #[ignore]
    fn crowded_slots_never_invent_a_message() {
        let rate = 12_000;
        let mut state = 1u32;
        let mut random = move || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 16) as f32 / 65_536.0
        };
        for ft4 in [false, true] {
            let (mut sent_total, mut heard, mut single) = (0, 0, 0);
            for slot in 0..300 {
                let mut audio = vec![0.0f32; if ft4 { 90_000 } else { 180_000 }];
                for v in &mut audio {
                    *v = (random() - 0.5) * 0.05;
                }
                let mut sent = Vec::new();
                for k in 0..20 {
                    let message = format!("CQ N{}X{} AA{:02}", k % 10, (b'A' + (slot % 26) as u8) as char, k);
                    let Some((text, tones)) = crate::encode(&message, ft4) else { continue };
                    let hz = 300.0 + f64::from(random()) * 2400.0;
                    let level = 0.002 * 30.0f32.powf(random());
                    let start = (rate as f32 * (0.3 + 0.4 * random())) as usize;
                    for (i, s) in gfsk::synthesize(&tones, ft4, hz, rate).iter().enumerate() {
                        if let Some(v) = audio.get_mut(start + i) {
                            *v += s * level;
                        }
                    }
                    sent.push(text);
                }
                let found = decode(&audio, rate, ft4, &mut Calls::new()).unwrap();
                for d in &found {
                    assert!(sent.contains(&d.message), "slot {slot}: invented {:?}", d.message);
                }
                sent_total += sent.len();
                heard += found.len();
                single += decode_once(&audio, rate, ft4, &mut Calls::new()).unwrap().len();
            }
            println!("ft4={ft4}: sent {sent_total}, one pass {single}, all passes {heard}");
        }
    }
}
