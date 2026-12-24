//! What goes in a burst's control segment and data blocks. All numbers are
//! most significant byte first.

/// Version of the message formats.
pub const VERSION: u8 = 1;
/// Addresses 1 to 16 are members, 0 is not yet joined, 255 is everyone.
pub const MAX_MEMBERS: usize = 16;
pub const ALL: u8 = 255;
/// Content bytes in one data block.
pub const BLOCK: usize = 128;

const FLAG_RELAYED: u8 = 1;
const FLAG_REPEATER: u8 = 2;
const LONG_CALL: u32 = 0xFFFF_FFFF;
const SHORT: &[u8] = b" 0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const LONG: &[u8] = b" 0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ/- ";

/// A callsign as it can be sent: 3 to 12 letters, digits, `/` or `-`, with at
/// least one letter and one digit.
pub fn callsign(text: &str) -> Option<String> {
    let call = text.trim().to_ascii_uppercase();
    let ok = (3..=12).contains(&call.len())
        && call.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'/' || b == b'-')
        && call.bytes().any(|b| b.is_ascii_digit())
        && call.bytes().any(|b| b.is_ascii_alphabetic());
    ok.then_some(call)
}

#[derive(Default)]
pub struct Writer(pub Vec<u8>);

impl Writer {
    pub fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    pub fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    pub fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    pub fn bytes(&mut self, v: &[u8]) {
        self.0.extend_from_slice(v);
    }
    /// An empty callsign stands for everyone.
    pub fn call(&mut self, call: &str) {
        let short = call.len() <= 6 && call.bytes().all(|b| SHORT.contains(&b));
        if short {
            let v = (0..6).fold(0u64, |v, i| {
                let c = call.as_bytes().get(i).copied().unwrap_or(b' ');
                v * 37 + SHORT.iter().position(|&s| s == c).unwrap_or(0) as u64
            });
            self.u32(v as u32);
        } else {
            let v = (0..12).fold(0u64, |v, i| {
                let c = call.as_bytes().get(i).copied().unwrap_or(b' ');
                v * 40 + LONG.iter().position(|&s| s == c).unwrap_or(0) as u64
            });
            self.u32(LONG_CALL);
            self.0.extend_from_slice(&v.to_be_bytes());
        }
    }
}

pub struct Reader<'a>(pub &'a [u8]);

impl<'a> Reader<'a> {
    pub fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(n)?;
        self.0 = tail;
        Some(head)
    }
    pub fn u8(&mut self) -> Option<u8> {
        Some(self.bytes(1)?[0])
    }
    pub fn u16(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes(self.bytes(2)?.try_into().ok()?))
    }
    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.bytes(4)?.try_into().ok()?))
    }
    pub fn call(&mut self) -> Option<String> {
        let first = self.u32()?;
        let (mut value, base, length, alphabet) = if first == LONG_CALL {
            (u64::from_be_bytes(self.bytes(8)?.try_into().ok()?), 40, 12, LONG)
        } else {
            (u64::from(first), 37, 6, SHORT)
        };
        let mut out = vec![b' '; length];
        for c in out.iter_mut().rev() {
            *c = alphabet[(value % base) as usize];
            value /= base;
        }
        Some(String::from_utf8_lossy(&out).trim_end().to_string())
    }
}

/// Where a message has got to, as its receiver reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Some blocks are still missing.
    Partial,
    /// A relaying station has all of it and will deliver it.
    Held,
    /// The addressee has all of it.
    Delivered,
    /// A relaying station could not deliver it.
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    Call {
        willing: bool,
    },
    Heartbeat(Heartbeat),
    /// A member's answer to a call.
    Net {
        heard_db: i8,
        hears_host: bool,
        can_relay: bool,
    },
    Join {
        willing: bool,
    },
    Welcome {
        call: String,
        address: u8,
        /// The fastest level the host should copy from the newcomer.
        level: u8,
    },
    Full {
        call: String,
    },
    Request {
        bytes: u32,
    },
    Grant {
        holder: u8,
        seconds: u8,
    },
    Data {
        author: String,
        to: String,
        number: u16,
        total: u16,
        /// Blocks still to come in later transfers.
        left: u16,
    },
    /// All blocks before `base` have arrived; `have` is a bit for each after.
    Ack {
        author: String,
        number: u16,
        stage: Stage,
        base: u16,
        have: Vec<u8>,
        tones: [u8; 8],
        /// The fastest level the answering station should copy; 0: not said.
        level: u8,
    },
    /// Asks for the missing blocks of a message for everyone. All before
    /// `base` have arrived; `have` is a bit for each it covers after that. An
    /// empty one asks for everything from `base`.
    Need {
        author: String,
        number: u16,
        base: u16,
        have: Vec<u8>,
        tones: [u8; 8],
        level: u8,
    },
    /// `missed`: stations granted a turn from which nothing was heard.
    Report {
        hears: u16,
        missed: u16,
        willing: bool,
        /// For each station heard, the fastest level it should use to us.
        levels: Vec<u8>,
    },
    Check,
    Heard {
        seconds: u8,
    },
    Leave {
        successor: u8,
        merge: u16,
    },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Heartbeat {
    /// Bit n is set when address n+1 is in use.
    pub members: u16,
    /// Members joined through a go-between.
    pub sponsored: u16,
    pub succession: [u8; 3],
    /// Which members' callsigns follow; long lists take several heartbeats.
    pub listed: u16,
    pub calls: Vec<String>,
    /// Author and number of the latest message for everyone that the host has
    /// whole, so that a station that missed it can ask.
    pub latest: Option<(String, u16)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub net: u16,
    /// Address of the station transmitting.
    pub source: u8,
    pub dest: u8,
    pub repeater: bool,
    /// Callsign of the station transmitting.
    pub call: String,
    /// Set when this is passed on for another station: its address and callsign.
    pub origin: Option<(u8, String)>,
    pub body: Body,
}

impl Frame {
    /// Address and callsign of the station the message is from.
    pub fn from(&self) -> (u8, &str) {
        self.origin.as_ref().map_or((self.source, &self.call), |(a, c)| (*a, c))
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        let kind = match &self.body {
            Body::Call { .. } => 0,
            Body::Heartbeat(_) => 1,
            Body::Net { .. } => 2,
            Body::Join { .. } => 3,
            Body::Welcome { .. } => 4,
            Body::Full { .. } => 5,
            Body::Request { .. } => 6,
            Body::Grant { .. } => 7,
            Body::Data { .. } => 8,
            Body::Ack { .. } => 9,
            Body::Report { .. } => 10,
            Body::Check => 11,
            Body::Heard { .. } => 12,
            Body::Leave { .. } => 13,
            Body::Need { .. } => 14,
        };
        w.u8(VERSION << 4 | kind);
        let relayed = if self.origin.is_some() { FLAG_RELAYED } else { 0 };
        w.u8(relayed | if self.repeater { FLAG_REPEATER } else { 0 });
        w.u16(self.net);
        w.u8(self.source);
        w.u8(self.dest);
        w.call(&self.call);
        if let Some((address, call)) = &self.origin {
            w.u8(*address);
            w.call(call);
        }
        match &self.body {
            Body::Call { willing } | Body::Join { willing } => w.u8(u8::from(*willing)),
            Body::Heartbeat(h) => {
                w.u16(h.members);
                w.u16(h.sponsored);
                w.bytes(&h.succession);
                w.u16(h.listed);
                h.calls.iter().for_each(|c| w.call(c));
                let (author, number) = h.latest.as_ref().map_or(("", 0), |l| (l.0.as_str(), l.1));
                w.call(author);
                w.u16(number);
            }
            Body::Net { heard_db, hears_host, can_relay } => {
                w.u8(*heard_db as u8);
                w.u8(u8::from(*hears_host) | u8::from(*can_relay) << 1);
            }
            Body::Welcome { call, address, level } => {
                w.call(call);
                w.u8(*address);
                w.u8(*level);
            }
            Body::Full { call } => w.call(call),
            Body::Request { bytes } => w.u32(*bytes),
            Body::Grant { holder, seconds } => {
                w.u8(*holder);
                w.u8(*seconds);
            }
            Body::Data { author, to, number, total, left } => {
                w.call(author);
                w.call(to);
                w.u16(*number);
                w.u16(*total);
                w.u16(*left);
            }
            Body::Need { author, number, base, have, tones, level } => {
                w.call(author);
                w.u16(*number);
                w.bytes(tones);
                w.u8(*level);
                w.u16(*base);
                w.u8(have.len() as u8);
                w.bytes(have);
            }
            Body::Ack { author, number, stage, base, have, tones, level } => {
                w.call(author);
                w.u16(*number);
                w.u8(*stage as u8);
                w.bytes(tones);
                w.u8(*level);
                w.u16(*base);
                w.u8(have.len() as u8);
                w.bytes(have);
            }
            Body::Report { hears, missed, willing, levels } => {
                w.u16(*hears);
                w.u16(*missed);
                w.u8(u8::from(*willing));
                // Two to a byte.
                levels.chunks(2).for_each(|p| w.u8(p[0] << 4 | p.get(1).copied().unwrap_or(0) & 15));
            }
            Body::Check => {}
            Body::Heard { seconds } => w.u8(*seconds),
            Body::Leave { successor, merge } => {
                w.u8(*successor);
                w.u16(*merge);
            }
        }
        w.0
    }

    /// `None` for anything malformed or of another version. Extra bytes at the
    /// end are ignored.
    pub fn decode(data: &[u8]) -> Option<Frame> {
        let mut r = Reader(data);
        let first = r.u8()?;
        if first >> 4 != VERSION {
            return None;
        }
        let flags = r.u8()?;
        let net = r.u16()?;
        let source = r.u8()?;
        let dest = r.u8()?;
        let call = callsign(&r.call()?)?;
        let origin = if flags & FLAG_RELAYED != 0 { Some((r.u8()?, callsign(&r.call()?)?)) } else { None };
        let body = match first & 0x0F {
            0 => Body::Call { willing: r.u8()? != 0 },
            1 => {
                let (members, sponsored) = (r.u16()?, r.u16()?);
                let succession = r.bytes(3)?.try_into().ok()?;
                let listed = r.u16()?;
                let calls = (0..listed.count_ones()).map(|_| r.call()).collect::<Option<_>>()?;
                let author = r.call()?;
                let number = r.u16()?;
                let latest = callsign(&author).map(|a| (a, number));
                Body::Heartbeat(Heartbeat { members, sponsored, succession, listed, calls, latest })
            }
            2 => {
                let heard_db = r.u8()? as i8;
                let bits = r.u8()?;
                Body::Net { heard_db, hears_host: bits & 1 != 0, can_relay: bits & 2 != 0 }
            }
            3 => Body::Join { willing: r.u8()? != 0 },
            4 => Body::Welcome { call: callsign(&r.call()?)?, address: r.u8()?, level: r.u8()? },
            5 => Body::Full { call: callsign(&r.call()?)? },
            6 => Body::Request { bytes: r.u32()? },
            7 => Body::Grant { holder: r.u8()?, seconds: r.u8()? },
            8 => {
                let author = callsign(&r.call()?)?;
                let to = r.call()?;
                if !to.is_empty() {
                    callsign(&to)?;
                }
                Body::Data { author, to, number: r.u16()?, total: r.u16()?, left: r.u16()? }
            }
            9 => {
                let author = callsign(&r.call()?)?;
                let number = r.u16()?;
                let stage = match r.u8()? {
                    0 => Stage::Partial,
                    1 => Stage::Held,
                    2 => Stage::Delivered,
                    3 => Stage::Failed,
                    _ => return None,
                };
                let tones = r.bytes(8)?.try_into().ok()?;
                let level = r.u8()?;
                let base = r.u16()?;
                let length = usize::from(r.u8()?);
                Body::Ack { author, number, stage, base, have: r.bytes(length)?.to_vec(), tones, level }
            }
            10 => {
                let (hears, missed, willing) = (r.u16()?, r.u16()?, r.u8()? != 0);
                let count = hears.count_ones() as usize;
                let packed = r.bytes(count.div_ceil(2))?;
                let levels = packed.iter().flat_map(|b| [b >> 4, b & 15]).take(count).collect();
                Body::Report { hears, missed, willing, levels }
            }
            11 => Body::Check,
            12 => Body::Heard { seconds: r.u8()? },
            13 => Body::Leave { successor: r.u8()?, merge: r.u16()? },
            14 => {
                let author = callsign(&r.call()?)?;
                let number = r.u16()?;
                let tones = r.bytes(8)?.try_into().ok()?;
                let level = r.u8()?;
                let base = r.u16()?;
                let length = usize::from(r.u8()?);
                Body::Need { author, number, base, have: r.bytes(length)?.to_vec(), tones, level }
            }
            _ => return None,
        };
        Some(Frame { net, source, dest, repeater: flags & FLAG_REPEATER != 0, call, origin, body })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_and_junk_is_refused() {
        let bodies = [
            Body::Call { willing: true },
            Body::Heartbeat(Heartbeat {
                members: 0b101,
                sponsored: 0b100,
                succession: [3, 0, 0],
                listed: 0b101,
                calls: vec!["N0CALL".into(), "VE3/N0CALL-7".into()],
                latest: Some(("N0CALL".into(), 9)),
            }),
            Body::Net { heard_db: -3, hears_host: true, can_relay: false },
            Body::Welcome { call: "N0CALL".into(), address: 2, level: 3 },
            Body::Data { author: "N0CALL".into(), to: String::new(), number: 7, total: 3, left: 2 },
            Body::Report { hears: 0b111, missed: 0, willing: true, levels: vec![8, 1, 3] },
            Body::Need {
                author: "N0CALL".into(),
                number: 7,
                base: 0,
                have: vec![5],
                tones: [1; 8],
                level: 4,
            },
            Body::Ack {
                author: "N0CALL".into(),
                number: 7,
                stage: Stage::Held,
                base: 3,
                have: vec![0xFF, 1],
                tones: [9; 8],
                level: 8,
            },
            Body::Leave { successor: 2, merge: 0xBEEF },
        ];
        for body in bodies {
            let frame = Frame {
                net: 0x1234,
                source: 1,
                dest: ALL,
                repeater: true,
                call: "N0CALL".into(),
                origin: Some((4, "N0CALL/P".into())),
                body,
            };
            let bytes = frame.encode();
            assert_eq!(Frame::decode(&bytes), Some(frame));
            for length in 0..bytes.len() {
                let _ = Frame::decode(&bytes[..length]);
            }
        }
        assert_eq!(Frame::decode(&[0xF0; 20]), None);
        assert_eq!(callsign("hello"), None);
        assert_eq!(callsign(" n0call "), Some("N0CALL".into()));
    }
}
