//! Error correction for data blocks: a low-density parity-check code of the
//! repeat-accumulate kind, built by the published recipe below for any block
//! size, and decoded from soft bits.
//!
//! The data bits are sent as they are, followed by the parity bits. Parity bit
//! `j` is parity bit `j - 1` plus the data bits that check `j` covers, so the
//! encoder is one pass. Which data bits a check covers comes from the fixed
//! pseudo-random sequence, avoiding pairs that would weaken the code.

use crate::fec::Sequence;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Rate {
    Half,
    TwoThirds,
    ThreeQuarters,
}

/// Checks that cover one data bit; every few bits, one is covered by more.
const HEAVY: usize = 8;
const LIGHT: usize = 3;
const TRIES: usize = 400;
const ROUNDS: usize = 40;
/// Min-sum overstates its confidence; this brings it back.
const SCALE: f32 = 0.8;

impl Rate {
    fn checks(self, bits: usize) -> usize {
        match self {
            Rate::Half => bits,
            Rate::TwoThirds => bits.div_ceil(2),
            Rate::ThreeQuarters => bits.div_ceil(3),
        }
    }

    /// Bits sent for `bytes` of data.
    pub fn coded_len(self, bytes: usize) -> usize {
        bytes * 8 + self.checks(bytes * 8)
    }

    /// One data bit in this many is covered by [`HEAVY`] checks.
    fn heavy_every(self) -> usize {
        match self {
            Rate::Half => 4,
            Rate::TwoThirds => 5,
            Rate::ThreeQuarters => 6,
        }
    }
}

/// The data bits each check covers.
struct Code {
    covers: Vec<Vec<u32>>,
}

fn build(bits: usize, rate: Rate) -> Code {
    let checks = rate.checks(bits);
    let degree = |bit: usize| if bit.is_multiple_of(rate.heavy_every()) { HEAVY } else { LIGHT }.min(checks);
    let edges: usize = (0..bits).map(degree).sum();
    let most = edges.div_ceil(checks);
    let mut covers: Vec<Vec<u32>> = vec![Vec::new(); checks];
    let mut paired: HashSet<(usize, usize)> = HashSet::new();
    let mut random = Sequence::new(0x4144_524C ^ ((checks as u32) << 16) ^ bits as u32);
    let pair = |a: usize, b: usize| (a.min(b), a.max(b));
    for bit in 0..bits {
        let mut mine: Vec<usize> = Vec::new();
        while mine.len() < degree(bit) {
            let mut tries = 0;
            let check = loop {
                let check = random.word() as usize % checks;
                tries += 1;
                if mine.contains(&check) || (tries <= 2 * TRIES && covers[check].len() >= most) {
                    continue;
                }
                let clash = |&c: &usize| c.abs_diff(check) < 2 || paired.contains(&pair(c, check));
                if tries > TRIES || !mine.iter().any(clash) {
                    break check;
                }
            };
            for &other in &mine {
                paired.insert(pair(other, check));
            }
            covers[check].push(bit as u32);
            mine.push(check);
        }
    }
    Code { covers }
}

type Built = HashMap<(usize, Rate), Arc<Code>>;

/// Codes are built once for each size and kept.
fn code(bits: usize, rate: Rate) -> Arc<Code> {
    static BUILT: OnceLock<Mutex<Built>> = OnceLock::new();
    let mut built = BUILT.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner());
    built.entry((bits, rate)).or_insert_with(|| Arc::new(build(bits, rate))).clone()
}

/// Encodes `data`, most significant bit first, and returns bits (0 or 1).
pub fn encode(data: &[u8], rate: Rate) -> Vec<u8> {
    let mut out: Vec<u8> = data.iter().flat_map(|&b| (0..8).rev().map(move |i| (b >> i) & 1)).collect();
    let code = code(out.len(), rate);
    let mut last = 0;
    for covers in &code.covers {
        last = covers.iter().fold(last, |p, &bit| p ^ out[bit as usize]);
        out.push(last);
    }
    out
}

/// Decodes `bytes` of data from soft bits: positive means 0 was sent, negative
/// means 1, and the size is the confidence. The caller checks the result.
pub fn decode(soft: &[f32], bytes: usize, rate: Rate) -> Vec<u8> {
    let bits = bytes * 8;
    let code = code(bits, rate);
    let mut belief = soft.to_vec();
    belief.resize(bits + code.covers.len(), 0.0);
    // Each check's bits: the data it covers, its own parity and the one before.
    let rows: Vec<Vec<usize>> = code
        .covers
        .iter()
        .enumerate()
        .map(|(j, covers)| {
            let mut row: Vec<usize> = covers.iter().map(|&b| b as usize).collect();
            row.push(bits + j);
            if j > 0 {
                row.push(bits + j - 1);
            }
            row
        })
        .collect();
    let mut told: Vec<Vec<f32>> = rows.iter().map(|r| vec![0.0; r.len()]).collect();
    for _ in 0..ROUNDS {
        let mut satisfied = true;
        for (row, told) in rows.iter().zip(&mut told) {
            let (mut least, mut second, mut at, mut odd) = (f32::INFINITY, f32::INFINITY, 0, false);
            let mut parity = false;
            for (i, (&bit, told)) in row.iter().zip(told.iter_mut()).enumerate() {
                parity ^= belief[bit] < 0.0;
                let value = belief[bit] - *told;
                belief[bit] = value;
                odd ^= value < 0.0;
                let size = value.abs();
                if size < least {
                    (second, least, at) = (least, size, i);
                } else if size < second {
                    second = size;
                }
            }
            satisfied &= !parity;
            for (i, (&bit, told)) in row.iter().zip(told.iter_mut()).enumerate() {
                let size = SCALE * if i == at { second } else { least };
                let negative = odd ^ (belief[bit] < 0.0);
                *told = if negative { -size } else { size };
                belief[bit] += *told;
            }
        }
        if satisfied {
            break;
        }
    }
    belief[..bits].chunks(8).map(|c| c.iter().fold(0, |v, &b| (v << 1) | u8::from(b < 0.0))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noisy(coded: &[u8], db: f32, random: &mut Sequence) -> Vec<f32> {
        let sigma = 10f32.powf(-db / 20.0) / 2f32.sqrt();
        coded
            .iter()
            .map(|&b| {
                let unit = |r: &mut Sequence| (r.word() as f64 + 1.0) as f32 / 4_294_967_300.0;
                let (a, t) = (unit(random).max(1e-12), unit(random));
                let g = (-2.0 * a.ln()).sqrt() * (std::f32::consts::TAU * t).cos();
                1.0 - 2.0 * f32::from(b) + sigma * g
            })
            .collect()
    }

    const RATES: [Rate; 3] = [Rate::Half, Rate::TwoThirds, Rate::ThreeQuarters];

    #[test]
    fn every_size_and_rate_comes_back() {
        for rate in RATES {
            for bytes in [6, 7, 20, 45, 134, 204] {
                let data: Vec<u8> = (0..bytes).map(|i| (i * 37 + 11) as u8).collect();
                let coded = encode(&data, rate);
                assert_eq!(coded.len(), rate.coded_len(bytes));
                let soft: Vec<f32> = coded.iter().map(|&b| 1.0 - 2.0 * f32::from(b)).collect();
                assert_eq!(decode(&soft, bytes, rate), data, "{rate:?} {bytes}");
            }
        }
    }

    #[test]
    fn blocks_survive_heavy_noise() {
        let mut random = Sequence::new(77);
        for (rate, db) in RATES.into_iter().zip([0.0, 2.0, 3.0]) {
            let lost = (0..40u32)
                .filter(|i| {
                    let data: Vec<u8> = (0..134u32).map(|b| (b * 31 + i * 7) as u8).collect();
                    decode(&noisy(&encode(&data, rate), db, &mut random), 134, rate) != data
                })
                .count();
            assert!(lost <= 1, "{rate:?} at {db} dB: {lost} of 40 lost");
        }
    }
}
