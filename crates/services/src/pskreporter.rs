//! PSK Reporter: the IPFIX report datagram and the reception report query.
//!
//! The datagram layout is ported from WSJT-X `Network/PSKReporter.cpp`
//! (GPL-3.0-or-later; see `vendor/cty/VENDORED.md`). Queue a datagram through
//! [`crate::queue`] so it is opt-in and at most one per five minutes.

use std::net::{SocketAddr, UdpSocket};

use crate::http::{Request, Response};
use crate::{Error, Result};

/// Where the application sends reports: `report.pskreporter.info`, UDP.
pub const HOST: &str = "report.pskreporter.info";
pub const PORT: u16 = 4739;
const ENTERPRISE: u32 = 30351;
const MAX_DATAGRAM: usize = 1400;
const VARIABLE: u16 = 0xffff;
const RECEIVER_TEMPLATE: u16 = 0x50e2;
const SENDER_TEMPLATE: u16 = 0x50e3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receiver {
    pub call: String,
    pub grid: String,
    pub software: String,
    pub antenna: String,
    pub rig: String,
}

/// A station that was actually decoded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    pub call: String,
    pub frequency_hz: u64,
    pub snr_db: i8,
    pub mode: String,
    pub grid: String,
    /// Unix seconds.
    pub at: u32,
}

fn text(out: &mut Vec<u8>, value: &str) {
    let mut end = value.len().min(254);
    while !value.is_char_boundary(end) {
        end -= 1;
    }
    out.push(end as u8);
    out.extend_from_slice(&value.as_bytes()[..end]);
}

/// A set: ID, length, body, padded to four bytes.
fn set(id: u16, body: &[u8]) -> Vec<u8> {
    let length = (body.len() + 4).next_multiple_of(4);
    let mut out = Vec::with_capacity(length);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(&(length as u16).to_be_bytes());
    out.extend_from_slice(body);
    out.resize(length, 0);
    out
}

fn words(out: &mut Vec<u8>, values: &[u16]) {
    values.iter().for_each(|v| out.extend_from_slice(&v.to_be_bytes()));
}

fn enterprise_field(out: &mut Vec<u8>, id: u16, length: u16) {
    words(out, &[0x8000 + id, length]);
    out.extend_from_slice(&ENTERPRISE.to_be_bytes());
}

fn descriptors() -> Vec<u8> {
    let mut sender = Vec::new();
    words(&mut sender, &[SENDER_TEMPLATE, 7]);
    // callsign, frequency, SNR, mode, locator, information source.
    for (id, length) in [(1, VARIABLE), (5, 5), (6, 1), (10, VARIABLE), (3, VARIABLE), (11, 1)] {
        enterprise_field(&mut sender, id, length);
    }
    words(&mut sender, &[150, 4]); // dateTimeSeconds
    let mut receiver = Vec::new();
    words(&mut receiver, &[RECEIVER_TEMPLATE, 5, 0]);
    // callsign, locator, software, antenna, rig.
    for id in [2, 4, 8, 9, 13] {
        enterprise_field(&mut receiver, id, VARIABLE);
    }
    let mut out = set(2, &sender);
    out.extend(set(3, &receiver));
    out
}

fn record(h: &Heard) -> Vec<u8> {
    let mut r = Vec::new();
    text(&mut r, &h.call);
    r.extend_from_slice(&h.frequency_hz.to_be_bytes()[3..]);
    r.push(h.snr_db as u8);
    text(&mut r, &h.mode);
    text(&mut r, &h.grid);
    r.push(1); // reported automatically
    r.extend_from_slice(&h.at.to_be_bytes());
    r
}

/// Builds datagrams for the decodes. Templates are included in each one, as UDP
/// gives no assurance the server still holds them. `sequence` is advanced once
/// per datagram and `session` identifies this run of the program.
pub fn datagrams(
    receiver: &Receiver,
    heard: &[Heard],
    now: u32,
    sequence: &mut u32,
    session: u32,
) -> Result<Vec<Vec<u8>>> {
    if receiver.call.trim().is_empty() || receiver.grid.trim().is_empty() {
        return Err(Error::Invalid("PSK Reporter needs your callsign and grid.".into()));
    }
    let mut local = Vec::new();
    for value in [&receiver.call, &receiver.grid, &receiver.software, &receiver.antenna, &receiver.rig] {
        text(&mut local, value);
    }
    let mut preamble = descriptors();
    preamble.extend(set(RECEIVER_TEMPLATE, &local));

    let mut out = Vec::new();
    let mut body = Vec::new();
    let mut emit = |body: &mut Vec<u8>| {
        *sequence = sequence.wrapping_add(1);
        let mut payload = preamble.clone();
        payload.extend(set(SENDER_TEMPLATE, body));
        let mut d = Vec::new();
        words(&mut d, &[10, (payload.len() + 16) as u16]);
        for v in [now, *sequence, session] {
            d.extend_from_slice(&v.to_be_bytes());
        }
        d.extend(payload);
        out.push(d);
        body.clear();
    };
    for h in heard {
        if h.call.trim().is_empty() || h.frequency_hz == 0 {
            continue;
        }
        let r = record(h);
        if !body.is_empty() && preamble.len() + body.len() + r.len() + 24 > MAX_DATAGRAM {
            emit(&mut body);
        }
        body.extend(r);
    }
    if !body.is_empty() {
        emit(&mut body);
    }
    Ok(out)
}

/// Sends one datagram. Tests pass a 127.0.0.1 address.
pub fn send(address: SocketAddr, datagram: &[u8]) -> Result<()> {
    let local = if address.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
    let socket = UdpSocket::bind(local)?;
    socket.send_to(datagram, address)?;
    Ok(())
}

pub const QUERY_URL: &str = "https://retrieve.pskreporter.info/query";

/// Who has heard `sender_call` in the last `seconds` (at most 24 hours). The
/// service asks that this be requested no more than once every five minutes.
pub fn query(sender_call: &str, seconds: u32) -> Request {
    let since = format!("-{}", seconds.min(86_400));
    Request::get(QUERY_URL, &[("senderCallsign", sender_call), ("flowStartSeconds", &since), ("rronly", "1")])
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Report {
    pub receiver_call: String,
    pub receiver_grid: String,
    pub sender_call: String,
    pub sender_grid: String,
    pub frequency_hz: Option<u64>,
    pub mode: String,
    pub snr_db: Option<i32>,
    pub at: Option<i64>,
}

fn attribute(element: &str, name: &str) -> Option<String> {
    let at = element.find(&format!(" {name}=\""))? + name.len() + 3;
    let value = &element[at..at + element[at..].find('"')?];
    Some(
        value
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&"),
    )
}

pub fn parse_reports(response: &Response) -> Result<Vec<Report>> {
    if response.status != 200 {
        return Err(Error::Rejected(format!("PSK Reporter answered {}.", response.status)));
    }
    if !response.body.contains("<receptionReports") {
        return Err(Error::Protocol("Not a reception report document.".into()));
    }
    Ok(response
        .body
        .split("<receptionReport ")
        .skip(1)
        .filter_map(|chunk| {
            let e = format!(" {}", &chunk[..chunk.find('>')?]);
            let get = |n| attribute(&e, n).unwrap_or_default();
            Some(Report {
                receiver_call: attribute(&e, "receiverCallsign")?,
                receiver_grid: get("receiverLocator"),
                sender_call: attribute(&e, "senderCallsign")?,
                sender_grid: get("senderLocator"),
                frequency_hz: get("frequency").parse().ok(),
                mode: get("mode"),
                snr_db: get("sNR").parse().ok(),
                at: get("flowStartSeconds").parse().ok(),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn receiver() -> Receiver {
        Receiver {
            call: "N0CALL".into(),
            grid: "EM48".into(),
            software: "ShackStack".into(),
            antenna: String::new(),
            rig: String::new(),
        }
    }

    fn heard(i: u32) -> Heard {
        Heard {
            call: format!("N0CALL/{i}"),
            frequency_hz: 14_074_000 + u64::from(i),
            snr_db: -12,
            mode: "FT8".into(),
            grid: "FN31".into(),
            at: 1000,
        }
    }

    /// Walks the sets the way a collector would.
    fn sets(d: &[u8]) -> Vec<(u16, Vec<u8>)> {
        assert_eq!(u16::from_be_bytes([d[0], d[1]]), 10);
        assert_eq!(usize::from(u16::from_be_bytes([d[2], d[3]])), d.len());
        let mut at = 16;
        let mut out = Vec::new();
        while at < d.len() {
            let id = u16::from_be_bytes([d[at], d[at + 1]]);
            let length = usize::from(u16::from_be_bytes([d[at + 2], d[at + 3]]));
            assert_eq!(length % 4, 0);
            out.push((id, d[at + 4..at + length].to_vec()));
            at += length;
        }
        out
    }

    #[test]
    fn builds_and_sends_the_datagram() {
        let mut sequence = 0;
        let d = datagrams(&receiver(), &[heard(1)], 77, &mut sequence, 0xabcd).unwrap();
        assert_eq!((d.len(), sequence), (1, 1));
        let s = sets(&d[0]);
        assert_eq!(s.iter().map(|x| x.0).collect::<Vec<_>>(), [2, 3, 0x50e2, 0x50e3]);
        assert_eq!(&s[0].1[..12], &[0x50, 0xe3, 0, 7, 0x80, 1, 0xff, 0xff, 0, 0, 0x76, 0x8f]);
        let body = &s[3].1;
        assert_eq!(&body[1..9], b"N0CALL/1");
        assert_eq!(&body[9..15], &[0, 0, 0xd6, 0xc0, 0x91, 0xf4]); // 14074001 Hz, -12 dB

        let many: Vec<_> = (0..200).map(heard).collect();
        let d = datagrams(&receiver(), &many, 77, &mut sequence, 1).unwrap();
        assert!(d.len() > 1 && d.iter().all(|x| x.len() <= MAX_DATAGRAM));
        d.iter().for_each(|x| {
            sets(x);
        });

        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        server.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        send(server.local_addr().unwrap(), &d[0]).unwrap();
        let mut buffer = [0; 2000];
        let n = server.recv(&mut buffer).unwrap();
        assert_eq!(&buffer[..n], &d[0][..]);
        assert!(
            datagrams(&Receiver { grid: String::new(), ..receiver() }, &many, 1, &mut sequence, 1).is_err()
        );
    }

    #[test]
    fn parses_reports() {
        let body = r#"<receptionReports><activeReceiver callsign="x"/><receptionReport receiverCallsign="N0CALL" receiverLocator="EM48" senderCallsign="N0CALL/1" frequency="14074000" flowStartSeconds="100" mode="FT8" sNR="-3" /></receptionReports>"#;
        let r = parse_reports(&Response { status: 200, body: body.into() }).unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].frequency_hz, r[0].snr_db, r[0].at), (Some(14_074_000), Some(-3), Some(100)));
        assert!(parse_reports(&Response { status: 200, body: "<html>".into() }).is_err());
        assert!(query("N0CALL", 600).url.ends_with("senderCallsign=N0CALL&flowStartSeconds=-600&rronly=1"));
    }
}
