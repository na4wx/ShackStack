//! AX.25 UI frames, HDLC check sequence, KISS framing and the APRS payloads
//! this app understands.

/// CRC-16/X.25 as used by HDLC.
pub fn crc(data: &[u8]) -> u16 {
    let mut c = 0xFFFFu16;
    for &byte in data {
        c ^= u16::from(byte);
        for _ in 0..8 {
            c = if c & 1 == 1 { (c >> 1) ^ 0x8408 } else { c >> 1 };
        }
    }
    !c
}

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub source: String,
    pub destination: String,
    pub path: Vec<String>,
    pub info: Vec<u8>,
}

fn address(bytes: &[u8]) -> Option<String> {
    let call: String = bytes[..6].iter().map(|b| (b >> 1) as char).collect();
    let call = call.trim_end();
    if call.is_empty() || !call.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) {
        return None;
    }
    let ssid = (bytes[6] >> 1) & 0x0F;
    Some(if ssid == 0 { call.to_string() } else { format!("{call}-{ssid}") })
}

/// `body` excludes the check sequence. Only UI frames are accepted.
pub fn parse(body: &[u8]) -> Option<Frame> {
    let mut addresses = Vec::new();
    let mut at = 0;
    loop {
        let field = body.get(at..at + 7)?;
        addresses.push(address(field)?);
        at += 7;
        if field[6] & 1 == 1 {
            break;
        }
        if addresses.len() == 10 {
            return None;
        }
    }
    if addresses.len() < 2 || body.get(at..at + 2)? != [0x03, 0xF0] {
        return None;
    }
    Some(Frame {
        destination: addresses.remove(0),
        source: addresses.remove(0),
        path: addresses,
        info: body[at + 2..].to_vec(),
    })
}

fn encode_address(call: &str, last: bool, out: &mut Vec<u8>) -> Option<()> {
    let (base, ssid) = call.split_once('-').unwrap_or((call, "0"));
    let ssid: u8 = ssid.parse().ok().filter(|s| *s < 16)?;
    if base.is_empty()
        || base.len() > 6
        || !base.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        return None;
    }
    out.extend(format!("{base:<6}").bytes().map(|b| b << 1));
    out.push(0x60 | (ssid << 1) | u8::from(last));
    Some(())
}

/// Frame body without the check sequence.
pub fn encode(frame: &Frame) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    encode_address(&frame.destination, false, &mut out)?;
    encode_address(&frame.source, frame.path.is_empty(), &mut out)?;
    for (i, hop) in frame.path.iter().enumerate() {
        encode_address(hop, i + 1 == frame.path.len(), &mut out)?;
    }
    out.extend([0x03, 0xF0]);
    out.extend(&frame.info);
    Some(out)
}

/// The conventional monitor line, with control characters shown as dots.
pub fn monitor(f: &Frame) -> String {
    let path: String = f.path.iter().map(|p| format!(",{p}")).collect();
    let info: String =
        String::from_utf8_lossy(&f.info).chars().map(|c| if c.is_control() { '.' } else { c }).collect();
    format!("{}>{}{path}:{info}", f.source, f.destination)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Aprs {
    Position {
        lat: f64,
        lon: f64,
        comment: String,
    },
    Message {
        to: String,
        body: String,
        id: Option<String>,
    },
    /// The sender received message `id` from `to`.
    Ack {
        to: String,
        id: String,
    },
    /// The sender refused message `id` from `to`.
    Reject {
        to: String,
        id: String,
    },
}

fn coordinate(text: &str, degrees: usize, hemispheres: (char, char)) -> Option<f64> {
    let hemisphere = text.chars().last()?;
    let number = text.get(..text.len().checked_sub(1)?)?;
    let whole: f64 = number.get(..degrees)?.parse().ok()?;
    let minutes: f64 = number.get(degrees..)?.parse().ok()?;
    let value = whole + minutes / 60.0;
    if hemisphere == hemispheres.0 {
        Some(value)
    } else if hemisphere == hemispheres.1 {
        Some(-value)
    } else {
        None
    }
}

fn position(lat: f64, lon: f64, comment: &str) -> Option<Aprs> {
    (lat.abs() <= 90.0 && lon.abs() <= 180.0).then(|| Aprs::Position { lat, lon, comment: comment.into() })
}

fn base91(digits: &[u8]) -> Option<f64> {
    digits.iter().try_fold(0.0, |sum, &d| (33..=123).contains(&d).then(|| sum * 91.0 + f64::from(d - 33)))
}

/// A compressed position: table, four latitude and four longitude characters,
/// symbol, course/speed and compression type.
fn compressed(data: &[u8]) -> Option<Aprs> {
    let head = data.get(..13)?;
    if !matches!(head[0], b'/' | b'\\' | b'A'..=b'Z' | b'a'..=b'j') {
        return None;
    }
    let lat = 90.0 - base91(&head[1..5])? / 380_926.0;
    let lon = -180.0 + base91(&head[5..9])? / 190_463.0;
    position(lat, lon, &String::from_utf8_lossy(&data[13..]))
}

/// Mic-E: the latitude is in the destination address, the rest in the
/// information field (APRS101 chapter 10).
fn mic_e(destination: &str, info: &[u8]) -> Option<Aprs> {
    let call = destination.split('-').next()?.as_bytes();
    if call.len() != 6 || info.len() < 9 {
        return None;
    }
    let mut digits = [0u32; 6];
    for (i, &c) in call.iter().enumerate() {
        // K, L and Z stand for an omitted (ambiguous) digit.
        digits[i] = match c {
            b'0'..=b'9' => u32::from(c - b'0'),
            b'A'..=b'J' if i < 3 => u32::from(c - b'A'),
            b'P'..=b'Y' => u32::from(c - b'P'),
            b'K' if i < 3 => 0,
            b'L' | b'Z' => 0,
            _ => return None,
        };
    }
    let high = |i: usize| (b'P'..=b'Z').contains(&call[i]);
    let minutes = f64::from(digits[2] * 10 + digits[3]) + f64::from(digits[4] * 10 + digits[5]) / 100.0;
    let mut lat = f64::from(digits[0] * 10 + digits[1]) + minutes / 60.0;
    if !high(3) {
        lat = -lat;
    }
    let value = |i: usize| (info[i] >= 28).then(|| u32::from(info[i] - 28));
    let mut degrees = value(1)? + if high(4) { 100 } else { 0 };
    if (180..=189).contains(&degrees) {
        degrees -= 80;
    } else if (190..=199).contains(&degrees) {
        degrees -= 190;
    }
    let mut whole = value(2)?;
    if whole >= 60 {
        whole -= 60;
    }
    let hundredths = value(3)?;
    if degrees > 179 || whole > 59 || hundredths > 99 || minutes >= 60.0 {
        return None;
    }
    let mut lon = f64::from(degrees) + (f64::from(whole) + f64::from(hundredths) / 100.0) / 60.0;
    if high(5) {
        lon = -lon;
    }
    // Bytes 4..7 are speed and course; 7 and 8 the symbol and its table.
    position(lat, lon, &String::from_utf8_lossy(&info[9..]))
}

fn message(text: &str) -> Option<Aprs> {
    let to = text.get(1..10)?.trim_end().to_string();
    let rest = text.get(10..)?.strip_prefix(':')?;
    // A message number is 1 to 5 letters or digits; `}xx` after it is a reply-ack.
    let number = |id: &str| {
        let id = id.split('}').next().unwrap_or("");
        ((1..=5).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| id.to_string())
    };
    if let Some(id) = rest.strip_prefix("ack").and_then(number) {
        return Some(Aprs::Ack { to, id });
    }
    if let Some(id) = rest.strip_prefix("rej").and_then(number) {
        return Some(Aprs::Reject { to, id });
    }
    let (body, id) = match rest.rsplit_once('{').and_then(|(b, id)| Some((b, number(id)?))) {
        Some((b, id)) => (b, Some(id)),
        None => (rest, None),
    };
    Some(Aprs::Message { to, body: body.to_string(), id })
}

/// Positions (uncompressed, compressed and, given the destination address,
/// Mic-E), messages and their acknowledgements.
pub fn aprs_frame(frame: &Frame) -> Option<Aprs> {
    match frame.info.first()? {
        b'`' | b'\'' | 0x1C | 0x1D => mic_e(&frame.destination, &frame.info),
        _ => aprs(&frame.info),
    }
}

/// What the information field alone says; Mic-E needs [`aprs_frame`].
pub fn aprs(info: &[u8]) -> Option<Aprs> {
    let kind = *info.first()?;
    match kind {
        b':' => message(std::str::from_utf8(info).ok()?),
        b'!' | b'=' | b'/' | b'@' => {
            let at = if matches!(kind, b'/' | b'@') { 8 } else { 1 };
            let data = info.get(at..)?;
            if !data.first()?.is_ascii_digit() {
                return compressed(data);
            }
            let text = String::from_utf8_lossy(data);
            let lat = coordinate(text.get(..8)?, 2, ('N', 'S'))?;
            let lon = coordinate(text.get(9..18)?, 3, ('E', 'W'))?;
            position(lat, lon, text.get(19..).unwrap_or(""))
        }
        _ => None,
    }
}

const FEND: u8 = 0xC0;
const FESC: u8 = 0xDB;

/// Splits a KISS byte stream into data-frame bodies, keeping partial input.
#[derive(Default)]
pub struct Kiss {
    buffer: Vec<u8>,
    escaped: bool,
}

impl Kiss {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut frames = Vec::new();
        for &b in bytes {
            match (b, self.escaped) {
                (FEND, _) => {
                    // Command nibble 0 is data; other commands are ignored.
                    if self.buffer.first().is_some_and(|c| c & 0x0F == 0) {
                        frames.push(self.buffer[1..].to_vec());
                    }
                    self.buffer.clear();
                    self.escaped = false;
                }
                (FESC, false) => self.escaped = true,
                (b, escaped) => {
                    let value = match (escaped, b) {
                        (true, 0xDC) => FEND,
                        (true, 0xDD) => FESC,
                        _ => b,
                    };
                    self.escaped = false;
                    if self.buffer.len() < 1024 {
                        self.buffer.push(value);
                    }
                }
            }
        }
        frames
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(found: Option<Aprs>, lat: f64, lon: f64) {
        let Some(Aprs::Position { lat: a, lon: o, .. }) = found else { panic!("{found:?}") };
        assert!((a - lat).abs() < 1e-4 && (o - lon).abs() < 1e-4, "{a} {o}");
    }

    /// The worked examples of the APRS Protocol Reference 1.0.1.
    #[test]
    fn compressed_and_mic_e_positions_match_the_specification_examples() {
        at(aprs(b"!/5L!!<*e7>7P["), 49.5, -72.75);
        at(aprs(b"@092345z/5L!!<*e7>{?!"), 49.5, -72.75);
        // Destination S32U6T is 33 25.64 N with no offset and west longitude.
        let mut frame = Frame {
            source: "N0CALL".into(),
            destination: "S32U6T".into(),
            path: vec![],
            info: b"`(_fn\"Oj/".to_vec(),
        };
        at(aprs_frame(&frame), 33.427_333, -12.129);
        // With the longitude offset bit (fifth character in P..Z) it is 112 degrees.
        frame.destination = "S32UVT".into();
        at(aprs_frame(&frame), 33.427_333, -112.129);
        frame.destination = "APRS".into();
        assert!(aprs_frame(&frame).is_none());
    }

    #[test]
    fn check_value_frames_kiss_and_aprs() {
        assert_eq!(crc(b"123456789"), 0x906E);
        let frame = Frame {
            source: "N0XYZ-9".into(),
            destination: "APRS".into(),
            path: vec!["WIDE1-1".into()],
            info: b"!4903.50N/07201.75W-Test".to_vec(),
        };
        let body = encode(&frame).unwrap();
        assert_eq!(parse(&body), Some(frame.clone()));
        assert_eq!(monitor(&frame), "N0XYZ-9>APRS,WIDE1-1:!4903.50N/07201.75W-Test");
        let Some(Aprs::Position { lat, lon, comment }) = aprs(&frame.info) else { panic!() };
        assert!((lat - 49.0583).abs() < 1e-3 && (lon + 72.0292).abs() < 1e-3);
        assert_eq!(comment, "Test");
        assert_eq!(
            aprs(b":N0AAA    :hello{42"),
            Some(Aprs::Message { to: "N0AAA".into(), body: "hello".into(), id: Some("42".into()) })
        );
        assert!(aprs(b"!garbage").is_none() && parse(&body[..10]).is_none());
        assert_eq!(aprs(b":N0AAA    :ack42"), Some(Aprs::Ack { to: "N0AAA".into(), id: "42".into() }));
        assert_eq!(aprs(b":N0AAA    :rej7"), Some(Aprs::Reject { to: "N0AAA".into(), id: "7".into() }));
        // Reply-ack form: the number stops at `}`.
        assert_eq!(
            aprs(b":N0AAA    :hi{AB}CD"),
            Some(Aprs::Message { to: "N0AAA".into(), body: "hi".into(), id: Some("AB".into()) })
        );

        let mut kiss = Kiss::default();
        assert!(kiss.push(&[FEND, 0x00, 1, FESC]).is_empty());
        assert_eq!(kiss.push(&[0xDC, 2, FEND]), vec![vec![1, FEND, 2]]);
        assert!(kiss.push(&[FEND, 0x01, 9, FEND]).is_empty());
    }
}
