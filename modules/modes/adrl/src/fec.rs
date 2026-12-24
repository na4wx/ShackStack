//! Error correction: the K=7, rate 1/2 convolutional code (generators 133 and
//! 171 octal, as in many published systems), punctured to 2/3 or 3/4, with
//! soft-decision Viterbi decoding. CRCs and bit scrambling.

const G: [u32; 2] = [0o133, 0o171];
const STATES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rate {
    Half,
    TwoThirds,
    ThreeQuarters,
}

impl Rate {
    /// Which bits of the rate 1/2 stream are sent.
    fn pattern(self) -> &'static [bool] {
        match self {
            Rate::Half => &[true, true],
            Rate::TwoThirds => &[true, true, true, false],
            Rate::ThreeQuarters => &[true, true, false, true, true, false],
        }
    }

    /// Coded bits sent for `bytes` of data, including the tail.
    pub fn coded_len(self, bytes: usize) -> usize {
        let pattern = self.pattern();
        let mother = (bytes * 8 + 6) * 2;
        let kept = pattern.iter().filter(|&&k| k).count();
        mother / pattern.len() * kept + pattern[..mother % pattern.len()].iter().filter(|&&k| k).count()
    }
}

fn parity(v: u32) -> u8 {
    (v.count_ones() & 1) as u8
}

/// Encodes `data`, most significant bit first, and returns bits (0 or 1).
pub fn encode(data: &[u8], rate: Rate) -> Vec<u8> {
    let pattern = rate.pattern();
    let mut state = 0u32;
    let mut at = 0;
    let mut out = Vec::with_capacity(rate.coded_len(data.len()));
    let bits = data.iter().flat_map(|&b| (0..8).rev().map(move |i| (b >> i) & 1));
    for bit in bits.chain([0u8; 6]) {
        let register = (u32::from(bit) << 6) | state;
        for g in G {
            if pattern[at % pattern.len()] {
                out.push(parity(register & g));
            }
            at += 1;
        }
        state = register >> 1;
    }
    out
}

/// Decodes `bytes` of data from soft bits: positive means 0 was sent, negative
/// means 1, and the size is the confidence.
pub fn decode(soft: &[f32], bytes: usize, rate: Rate) -> Vec<u8> {
    let pattern = rate.pattern();
    let steps = bytes * 8 + 6;
    let mut next = 0;
    let mut at = 0;
    let mut metric = [f32::NEG_INFINITY; STATES];
    metric[0] = 0.0;
    let mut choices = vec![0u64; steps];
    for choice in &mut choices {
        let mut pair = [0f32; 2];
        for value in &mut pair {
            if pattern[at % pattern.len()] {
                *value = soft.get(next).copied().unwrap_or(0.0);
                next += 1;
            }
            at += 1;
        }
        let mut new = [f32::NEG_INFINITY; STATES];
        for (state, &m) in metric.iter().enumerate() {
            if m == f32::NEG_INFINITY {
                continue;
            }
            for bit in 0..2u32 {
                let register = (bit << 6) | state as u32;
                let mut gain = m;
                for (g, value) in G.iter().zip(pair) {
                    gain += if parity(register & g) == 0 { value } else { -value };
                }
                let to = (register >> 1) as usize;
                if gain > new[to] {
                    new[to] = gain;
                    // The bit that falls out of the register identifies the path taken.
                    *choice = (*choice & !(1 << to)) | (u64::from(state as u32 & 1) << to);
                }
            }
        }
        metric = new;
    }
    let mut state = 0usize;
    let mut bits = vec![0u8; steps];
    for step in (0..steps).rev() {
        bits[step] = (state >> 5) as u8;
        let dropped = (choices[step] >> state) & 1;
        state = ((state << 1) & (STATES - 1)) | dropped as usize;
    }
    bits[..bytes * 8].chunks(8).map(|c| c.iter().fold(0, |v, &b| (v << 1) | b)).collect()
}

/// A fixed pseudo-random sequence. Scrambling only evens out the signal; the
/// sequence is published here and hides nothing.
pub struct Sequence(u32);

impl Sequence {
    pub fn new(seed: u32) -> Self {
        Self(seed | 1)
    }

    pub fn word(&mut self) -> u32 {
        // xorshift32
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    pub fn bit(&mut self) -> u8 {
        (self.word() >> 7) as u8 & 1
    }
}

/// The order in which `len` coded bits are sent, so that a fade damages bits
/// that are far apart in the code.
pub fn interleave_order(len: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..len).collect();
    let mut random = Sequence::new(0x5348_4e31 ^ len as u32);
    for i in (1..len).rev() {
        order.swap(i, random.word() as usize % (i + 1));
    }
    order
}

/// CRC-16/CCITT-FALSE.
pub fn crc16(data: &[u8]) -> u16 {
    data.iter().fold(0xFFFF, |crc, &b| {
        (0..8)
            .fold(crc ^ (u16::from(b) << 8), |c, _| if c & 0x8000 != 0 { (c << 1) ^ 0x1021 } else { c << 1 })
    })
}

/// CRC-32 (IEEE).
pub fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |crc, &b| {
        (0..8).fold(crc ^ u32::from(b), |c, _| if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rate_round_trips_and_corrects_errors() {
        let data: Vec<u8> = (0..137u32).map(|i| (i * 37 + 11) as u8).collect();
        for rate in [Rate::Half, Rate::TwoThirds, Rate::ThreeQuarters] {
            let coded = encode(&data, rate);
            assert_eq!(coded.len(), rate.coded_len(data.len()));
            let mut soft: Vec<f32> = coded.iter().map(|&b| 1.0 - 2.0 * f32::from(b)).collect();
            // One wrong bit in forty.
            soft.iter_mut().skip(3).step_by(40).for_each(|v| *v = -*v);
            assert_eq!(decode(&soft, data.len(), rate), data, "{rate:?}");
        }
        assert_eq!(crc16(b"123456789"), 0x29B1);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
