//! LZHUF as FBB and Winlink use it: LZSS over a 2048 byte window with adaptive
//! Huffman coding, after LZHUF.C by H. Okumura and H. Yoshizaki. The B2 form
//! prefixes a CRC-16 and the uncompressed length.

use crate::Error;

const N: usize = 2048;
const F: usize = 60;
const THRESHOLD: usize = 2;
const N_CHAR: usize = 256 - THRESHOLD + F;
const T: usize = N_CHAR * 2 - 1;
const ROOT: usize = T - 1;
const MAX_FREQ: u32 = 0x8000;

/// Code lengths of the upper six bits of a match position.
fn position_lengths() -> [u8; 64] {
    let mut lengths = [0; 64];
    let mut at = 0;
    for (length, count) in [(3, 1), (4, 3), (5, 8), (6, 12), (7, 24), (8, 16)] {
        lengths[at..at + count].fill(length);
        at += count;
    }
    lengths
}

/// The canonical code of each, left justified in eight bits.
fn position_codes() -> [u8; 64] {
    let mut codes = [0; 64];
    let mut next = 0u32;
    for (code, length) in codes.iter_mut().zip(position_lengths()) {
        *code = next as u8;
        next += 1 << (8 - length);
    }
    codes
}

/// The adaptive Huffman tree shared by the coder and the decoder.
struct Tree {
    freq: [u32; T + 1],
    parent: [usize; T + N_CHAR],
    child: [usize; T],
}

impl Tree {
    fn new() -> Self {
        let mut tree = Tree { freq: [0; T + 1], parent: [0; T + N_CHAR], child: [0; T] };
        for i in 0..N_CHAR {
            tree.freq[i] = 1;
            tree.child[i] = i + T;
            tree.parent[i + T] = i;
        }
        let mut i = 0;
        for j in N_CHAR..=ROOT {
            tree.freq[j] = tree.freq[i] + tree.freq[i + 1];
            tree.child[j] = i;
            tree.parent[i] = j;
            tree.parent[i + 1] = j;
            i += 2;
        }
        tree.freq[T] = 0xFFFF;
        tree
    }

    /// Halves all frequencies and rebuilds the tree.
    fn rebuild(&mut self) {
        let mut j = 0;
        for i in 0..T {
            if self.child[i] >= T {
                self.freq[j] = self.freq[i].div_ceil(2);
                self.child[j] = self.child[i];
                j += 1;
            }
        }
        let mut i = 0;
        for j in N_CHAR..T {
            let f = self.freq[i] + self.freq[i + 1];
            let mut k = j;
            while f < self.freq[k - 1] {
                k -= 1;
            }
            self.freq.copy_within(k..j, k + 1);
            self.freq[k] = f;
            self.child.copy_within(k..j, k + 1);
            self.child[k] = i;
            i += 2;
        }
        for i in 0..T {
            let k = self.child[i];
            self.parent[k] = i;
            if k < T {
                self.parent[k + 1] = i;
            }
        }
    }

    fn update(&mut self, symbol: usize) {
        if self.freq[ROOT] == MAX_FREQ {
            self.rebuild();
        }
        let mut c = self.parent[symbol + T];
        loop {
            self.freq[c] += 1;
            let k = self.freq[c];
            let mut l = c + 1;
            if k > self.freq[l] {
                while k > self.freq[l + 1] {
                    l += 1;
                }
                self.freq[c] = self.freq[l];
                self.freq[l] = k;
                let i = self.child[c];
                self.parent[i] = l;
                if i < T {
                    self.parent[i + 1] = l;
                }
                let j = self.child[l];
                self.child[l] = i;
                self.parent[j] = c;
                if j < T {
                    self.parent[j + 1] = c;
                }
                self.child[c] = j;
                c = l;
            }
            c = self.parent[c];
            if c == 0 {
                break;
            }
        }
    }
}

#[derive(Default)]
struct BitWriter {
    out: Vec<u8>,
    held: u8,
    count: u8,
}

impl BitWriter {
    fn put(&mut self, bit: bool) {
        self.held = self.held << 1 | u8::from(bit);
        self.count += 1;
        if self.count == 8 {
            self.out.push(self.held);
            self.count = 0;
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.count > 0 {
            self.out.push(self.held << (8 - self.count));
        }
        self.out
    }
}

struct BitReader<'a> {
    data: &'a [u8],
    at: usize,
    /// Zero bits supplied past the end.
    over: usize,
}

impl BitReader<'_> {
    fn bit(&mut self) -> usize {
        let bit = match self.data.get(self.at / 8) {
            Some(byte) => usize::from(byte >> (7 - self.at % 8) & 1),
            None => {
                self.over += 1;
                0
            }
        };
        self.at += 1;
        bit
    }
}

/// The LZHUF stream of `data`, without any header.
fn encode(data: &[u8]) -> Vec<u8> {
    let mut tree = Tree::new();
    let mut bits = BitWriter::default();
    let (codes, lengths) = (position_codes(), position_lengths());
    // The window starts full of spaces, which early matches may refer to.
    let start = N - F;
    let mut text = vec![b' '; start];
    text.extend_from_slice(data);

    // Hash chains of earlier positions that begin with the same three bytes.
    let key = |at: usize| {
        (usize::from(text[at]) << 8 ^ usize::from(text[at + 1]) << 4 ^ usize::from(text[at + 2])) & 0xFFFF
    };
    let mut head = vec![usize::MAX; 0x1_0000];
    let mut previous = vec![usize::MAX; text.len()];
    let mut indexed = 0;
    let mut at = start;
    while at < text.len() {
        while indexed < at {
            if indexed + 2 < text.len() {
                let k = key(indexed);
                previous[indexed] = head[k];
                head[k] = indexed;
            }
            indexed += 1;
        }
        let limit = F.min(text.len() - at);
        let (mut best, mut distance) = (0, 0);
        let mut candidate = if limit > THRESHOLD { head[key(at)] } else { usize::MAX };
        let mut tries = 256;
        while candidate != usize::MAX && at - candidate <= N - F && tries > 0 {
            let length = (0..limit).take_while(|&i| text[candidate + i] == text[at + i]).count();
            if length > best {
                (best, distance) = (length, at - candidate);
                if length == limit {
                    break;
                }
            }
            candidate = previous[candidate];
            tries -= 1;
        }
        let symbol = if best > THRESHOLD { 255 - THRESHOLD + best } else { usize::from(text[at]) };

        let mut path = Vec::new();
        let mut node = tree.parent[symbol + T];
        while node != ROOT {
            path.push(node & 1 == 1);
            node = tree.parent[node];
        }
        path.into_iter().rev().for_each(|bit| bits.put(bit));
        tree.update(symbol);

        if best > THRESHOLD {
            let position = distance - 1;
            let upper = position >> 6;
            for i in 0..lengths[upper] {
                bits.put(codes[upper] & (0x80 >> i) != 0);
            }
            for i in (0..6).rev() {
                bits.put(position >> i & 1 == 1);
            }
            at += best;
        } else {
            at += 1;
        }
    }
    bits.finish()
}

/// Decodes exactly `length` bytes.
fn decode(stream: &[u8], length: usize) -> Result<Vec<u8>, Error> {
    let mut tree = Tree::new();
    let mut bits = BitReader { data: stream, at: 0, over: 0 };
    let (codes, lengths) = (position_codes(), position_lengths());
    let mut window = [b' '; N];
    let mut r = N - F;
    let mut out = Vec::with_capacity(length);
    while out.len() < length {
        let mut node = tree.child[ROOT];
        while node < T {
            node = tree.child[node + bits.bit()];
        }
        let symbol = node - T;
        tree.update(symbol);
        if symbol < 256 {
            out.push(symbol as u8);
            window[r] = symbol as u8;
            r = (r + 1) % N;
        } else {
            let mut prefix = (0..8).fold(0, |v, _| v << 1 | bits.bit());
            // The last code that does not exceed the eight bits read.
            let upper = codes.iter().rposition(|&c| usize::from(c) <= prefix).unwrap_or(0);
            for _ in 0..lengths[upper] - 2 {
                prefix = prefix << 1 | bits.bit();
            }
            let position = upper << 6 | (prefix & 0x3F);
            if position >= N {
                return Err(Error::Compression("match position outside the window"));
            }
            let from = (r + N - position - 1) % N;
            for k in 0..symbol - 255 + THRESHOLD {
                let byte = window[(from + k) % N];
                out.push(byte);
                window[r] = byte;
                r = (r + 1) % N;
            }
        }
        if bits.over > 16 {
            return Err(Error::Compression("the stream ends early"));
        }
    }
    if out.len() != length {
        return Err(Error::Compression("the stream is longer than its header says"));
    }
    Ok(out)
}

/// CRC-16/XMODEM: polynomial 0x1021, starting at zero.
pub fn crc16(data: &[u8]) -> u16 {
    data.iter().fold(0, |mut crc, &byte| {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { crc << 1 ^ 0x1021 } else { crc << 1 };
        }
        crc
    })
}

/// The B2 form: CRC (little endian) of what follows, the uncompressed length in
/// four little endian bytes, then the stream.
pub fn compress(data: &[u8]) -> Vec<u8> {
    let mut body = (data.len() as u32).to_le_bytes().to_vec();
    body.extend(encode(data));
    let mut out = crc16(&body).to_le_bytes().to_vec();
    out.extend(body);
    out
}

/// Checks and expands the B2 form, refusing anything longer than `limit`.
pub fn decompress(data: &[u8], limit: usize) -> Result<Vec<u8>, Error> {
    let Some((check, body)) = data.split_first_chunk::<2>() else {
        return Err(Error::Compression("too short"));
    };
    let Some((length, stream)) = body.split_first_chunk::<4>() else {
        return Err(Error::Compression("too short"));
    };
    if crc16(body) != u16::from_le_bytes(*check) {
        return Err(Error::Compression("checksum mismatch"));
    }
    let length = u32::from_le_bytes(*length) as usize;
    if length > limit {
        return Err(Error::Compression("larger than the size limit"));
    }
    decode(stream, length)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize, mut state: u32) -> Vec<u8> {
        (0..n)
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 16) as u8
            })
            .collect()
    }

    #[test]
    fn crc_and_position_tables_match_published_values() {
        assert_eq!(crc16(b"123456789"), 0x31C3);
        // Entries of the p_code table printed in LZHUF.C.
        let codes = position_codes();
        assert_eq!(codes[..8], [0x00, 0x20, 0x30, 0x40, 0x50, 0x58, 0x60, 0x68]);
        assert_eq!((codes[12], codes[13], codes[24], codes[63]), (0x90, 0x94, 0xC0, 0xFF));
    }

    #[test]
    fn round_trips_text_runs_noise_and_a_tree_rebuild() {
        let text = "Winlink test message. ".repeat(400).into_bytes();
        let mut mixed = noise(60_000, 1); // past MAX_FREQ, so the tree is rebuilt
        mixed.extend(&text);
        for data in [Vec::new(), b"a".to_vec(), vec![b' '; 5_000], text.clone(), noise(3_000, 9), mixed] {
            let packed = compress(&data);
            assert_eq!(decompress(&packed, 1 << 20).unwrap(), data, "{}", data.len());
        }
        assert!(compress(&text).len() < text.len() / 8);
    }

    #[test]
    fn damage_truncation_and_oversize_are_errors() {
        let mut packed = compress(b"hello hello hello hello");
        assert!(decompress(&packed, 10).is_err());
        assert!(decompress(&packed[..4], 100).is_err());
        packed[7] ^= 1;
        assert!(decompress(&packed, 100).is_err());
        // A header promising more than the stream holds.
        let mut body = 1_000u32.to_le_bytes().to_vec();
        body.push(0x55);
        let mut short = crc16(&body).to_le_bytes().to_vec();
        short.extend(body);
        assert!(decompress(&short, 10_000).is_err());
        // Arbitrary bytes with a valid checksum never panic.
        for seed in 0..200 {
            let mut body = 500u32.to_le_bytes().to_vec();
            body.extend(noise(400, seed));
            let mut data = crc16(&body).to_le_bytes().to_vec();
            data.extend(body);
            let _ = decompress(&data, 1_000);
        }
    }
}
