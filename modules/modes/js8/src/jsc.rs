//! JS8's dense word code over a 262 144-entry dictionary, ported from
//! JS8Call's `jsc.cpp` (GPL-3.0-or-later, Jordan Sherer KN4CRD).

use crate::ffi::{jsc, Table};

const DICTIONARY: u32 = 262_144;
const PREFIXES: u32 = 103;
const S: u32 = 7;
const C: u32 = 16 - S;

/// The dictionary entry that starts `text`: its number and length.
fn lookup(text: &[u8]) -> Option<(u32, usize)> {
    let first = *text.first()?;
    for i in 0..PREFIXES {
        let (prefix, count, start) = jsc(Table::Prefix, i)?;
        if prefix.first() != Some(&first) {
            continue;
        }
        let entry = |at: usize| {
            let (_, _, number) = jsc(Table::List, at as u32)?;
            let (_, size, _) = jsc(Table::Map, number as u32)?;
            Some((number as u32, size))
        };
        if count == 1 {
            return entry(start);
        }
        for at in start..start + count {
            let (word, size, _) = jsc(Table::List, at as u32)?;
            if word.len() >= size && text.starts_with(&word[..size]) {
                return entry(at);
            }
        }
        return None;
    }
    None
}

/// Whether every byte of `c` alone can be sent.
pub fn encodable(c: char) -> bool {
    c.is_ascii() && lookup(&[c as u8]).is_some()
}

fn codeword(number: u32, space_follows: bool) -> Vec<bool> {
    let bits = |value: u32, n: u32| (0..n).rev().map(move |i| value >> i & 1 == 1);
    let mut groups = Vec::new();
    let mut x = number / S;
    while x > 0 {
        x -= 1;
        groups.push(x % C + S);
        x /= C;
    }
    let mut word: Vec<bool> = groups.iter().rev().flat_map(|&g| bits(g, 4)).collect();
    word.extend(bits((number % S) * 2 + u32::from(space_follows), 5));
    word
}

/// Codewords for `text`, each with the number of characters it stands for.
pub fn compress(text: &str) -> Vec<(Vec<bool>, usize)> {
    let mut out = Vec::new();
    let words: Vec<&str> = text.split(' ').collect();
    for (i, &word) in words.iter().enumerate() {
        let last = i + 1 == words.len();
        let space = word.is_empty() && !last;
        let mut rest = if space { &b" "[..] } else { word.as_bytes() };
        while !rest.is_empty() {
            let Some((number, size)) = lookup(rest) else { break };
            rest = &rest[size.min(rest.len())..];
            let follows = rest.is_empty() && !space && !last;
            out.push((codeword(number, follows), size + usize::from(follows)));
        }
    }
    out
}

pub fn decompress(bits: &[bool]) -> String {
    let mut base = [0u64; 8];
    base[1] = u64::from(S);
    for k in 2..8 {
        base[k] = base[k - 1] + u64::from(S) * u64::from(C).pow(k as u32 - 1);
    }
    let mut groups = Vec::new();
    let mut spaces = std::collections::VecDeque::new();
    let mut i = 0;
    while i + 4 <= bits.len() {
        let group = bits[i..i + 4].iter().fold(0u64, |v, &b| v << 1 | u64::from(b));
        groups.push(group);
        i += 4;
        if group < u64::from(S) {
            if bits.get(i) == Some(&true) {
                spaces.push_back(groups.len() - 1);
            }
            i += 1;
        }
    }
    let mut out = String::new();
    let mut start = 0;
    while start < groups.len() {
        let (mut k, mut j) = (0, 0u64);
        while start + k < groups.len() && groups[start + k] >= u64::from(S) && j < u64::from(DICTIONARY) {
            j = j * u64::from(C) + (groups[start + k] - u64::from(S));
            k += 1;
        }
        if j >= u64::from(DICTIONARY) || start + k >= groups.len() || k >= base.len() {
            break;
        }
        j = j * u64::from(S) + groups[start + k] + base[k];
        let Some((word, _, _)) = (j < u64::from(DICTIONARY)).then(|| jsc(Table::Map, j as u32)).flatten()
        else {
            break;
        };
        // The dictionary is Latin-1.
        out.extend(word.iter().map(|&b| char::from(b)));
        if spaces.front() == Some(&(start + k)) {
            out.push(' ');
            spaces.pop_front();
        }
        start += k + 1;
    }
    out
}
