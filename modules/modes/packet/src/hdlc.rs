//! HDLC framing: bit stuffing, flags and the frame check sequence.

use crate::ax25;

const FLAG: u8 = 0x7E;

/// The line bits (before NRZI) of one frame between `lead` opening flags and
/// three closing ones. `body` excludes the check sequence.
pub(crate) fn bits(body: &[u8], lead: usize) -> Vec<u8> {
    let mut bits: Vec<u8> = Vec::new();
    let flag = |bits: &mut Vec<u8>| bits.extend((0..8).map(|i| FLAG >> i & 1));
    for _ in 0..lead {
        flag(&mut bits);
    }
    let check = ax25::crc(body).to_le_bytes();
    let mut ones = 0;
    for &byte in body.iter().chain(&check) {
        for i in 0..8 {
            let bit = byte >> i & 1;
            bits.push(bit);
            ones = if bit == 1 { ones + 1 } else { 0 };
            if ones == 5 {
                bits.push(0);
                ones = 0;
            }
        }
    }
    for _ in 0..3 {
        flag(&mut bits);
    }
    bits
}

/// Collects NRZI-decoded bits into check-sequence-verified frame bodies.
#[derive(Default)]
pub(crate) struct Deframer {
    ones: u32,
    byte: u8,
    bit_count: u32,
    frame: Vec<u8>,
}

impl Deframer {
    pub(crate) fn bit(&mut self, bit: u8) -> Option<Vec<u8>> {
        if bit == 1 {
            self.ones += 1;
            if self.ones > 6 {
                self.frame.clear(); // abort or idle
                self.bit_count = 0;
                return None;
            }
        } else {
            let run = std::mem::replace(&mut self.ones, 0);
            if run == 6 {
                // Flag: the last 7 bits pushed belong to it.
                let complete = self.bit_count == 7;
                let frame = std::mem::take(&mut self.frame);
                self.bit_count = 0;
                if complete && frame.len() >= 17 {
                    let (body, check) = frame.split_at(frame.len() - 2);
                    if ax25::crc(body).to_le_bytes() == check {
                        return Some(body.to_vec());
                    }
                }
                return None;
            }
            if run == 5 {
                return None; // stuffed bit
            }
        }
        self.byte = (self.byte >> 1) | (bit << 7);
        self.bit_count += 1;
        if self.bit_count == 8 {
            self.bit_count = 0;
            if self.frame.len() < 400 {
                self.frame.push(self.byte);
            } else {
                self.frame.clear();
            }
        }
        None
    }
}
