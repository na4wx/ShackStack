//! A message: its description and compressed content, cut into blocks.

use crate::wire::{Reader, Writer, BLOCK};
use miniz_oxide::{deflate::compress_to_vec, inflate::decompress_to_vec_with_limit};
use sha2::{Digest, Sha256};

/// Largest content, before compression.
pub const MAX_BYTES: usize = 32 * 1024;
const MAX_NAME: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Bulletin,
    TextFile,
    Image,
    File,
}

impl Kind {
    fn from_byte(v: u8) -> Option<Kind> {
        [Kind::Text, Kind::Bulletin, Kind::TextFile, Kind::Image, Kind::File].get(usize::from(v)).copied()
    }
    /// Short texts go before files.
    pub fn is_short(self) -> bool {
        matches!(self, Kind::Text | Kind::Bulletin)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Content {
    pub kind: Kind,
    /// File name, without any path; empty for typed messages.
    pub name: String,
    pub data: Vec<u8>,
}

/// A name that is safe to offer when saving: no path, no control characters.
pub fn safe_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = base.chars().filter(|c| !c.is_control() && !"<>:\"|?*".contains(*c)).collect();
    let clean = clean.trim_start_matches(['.', ' ']).trim_end();
    let mut out = String::new();
    for c in clean.chars() {
        if out.len() + c.len_utf8() > MAX_NAME {
            break;
        }
        out.push(c);
    }
    out
}

/// The blocks of a message. DEFLATE is used only when it helps; it is a
/// published method and hides nothing.
pub fn pack(content: &Content) -> Result<Vec<Vec<u8>>, String> {
    if content.data.is_empty() {
        return Err("There is nothing to send.".into());
    }
    if content.data.len() > MAX_BYTES {
        return Err(format!("The largest that can be sent is {} KB.", MAX_BYTES / 1024));
    }
    let packed = compress_to_vec(&content.data, 8);
    let compressed = packed.len() < content.data.len();
    let name = safe_name(&content.name);
    let mut w = Writer::default();
    w.u8(content.kind as u8);
    w.u8(u8::from(compressed));
    w.u32(content.data.len() as u32);
    w.bytes(&Sha256::digest(&content.data)[..8]);
    w.u8(name.len() as u8);
    w.bytes(name.as_bytes());
    // Blocks may arrive padded, so the stored length is given.
    let body = if compressed { &packed } else { &content.data };
    w.u32(body.len() as u32);
    w.bytes(body);
    Ok(w.0.chunks(BLOCK).map(<[u8]>::to_vec).collect())
}

/// Puts complete blocks back together; `None` when they do not make sense.
pub fn unpack(blocks: &[Vec<u8>]) -> Option<Content> {
    let whole = blocks.concat();
    let mut r = Reader(&whole);
    let kind = Kind::from_byte(r.u8()?)?;
    let compressed = r.u8()? & 1 != 0;
    let size = r.u32()? as usize;
    let hash = r.bytes(8)?;
    let length = usize::from(r.u8()?);
    let name = safe_name(&String::from_utf8_lossy(r.bytes(length)?));
    if size > MAX_BYTES {
        return None;
    }
    let stored = r.u32()? as usize;
    let body = r.bytes(stored)?;
    let data = if compressed { decompress_to_vec_with_limit(body, size).ok()? } else { body.to_vec() };
    (data.len() == size && Sha256::digest(&data)[..8] == *hash).then_some(Content { kind, name, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_checks_and_limits() {
        let content =
            Content { kind: Kind::TextFile, name: "../../.net notes.txt".into(), data: vec![b'a'; 5000] };
        let blocks = pack(&content).unwrap();
        assert_eq!(blocks.len(), 1, "compresses well");
        let back = unpack(&blocks).unwrap();
        assert_eq!((back.data, back.name.as_str()), (content.data, "net notes.txt"));
        let mut damaged = blocks.clone();
        *damaged[0].last_mut().unwrap() ^= 1;
        let padded = vec![[blocks[0].clone(), vec![0; 40]].concat()];
        assert!(unpack(&padded).is_some());
        assert_eq!(unpack(&damaged), None);
        assert!(
            pack(&Content { kind: Kind::File, name: String::new(), data: vec![0; MAX_BYTES + 1] }).is_err()
        );
    }
}
