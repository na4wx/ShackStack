//! JS8's frame formats: how callsigns, commands, grids and text fit in the 72
//! bits of a frame. Ported from JS8Call's `varicode.cpp` and `decodedtext.cpp`
//! (GPL-3.0-or-later, Jordan Sherer KN4CRD).

use crate::jsc;
use regex::Regex;
use std::sync::LazyLock;

/// Frame-type bits carried beside the 72 message bits.
pub const FIRST: u8 = 1;
pub const LAST: u8 = 2;
/// A data frame whose 72 bits are all compressed text (every speed but Normal).
pub const DATA: u8 = 4;

const HEARTBEAT: u8 = 0;
const COMPOUND: u8 = 1;
const COMPOUND_DIRECTED: u8 = 2;
const DIRECTED: u8 = 3;

const ALPHABET41: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ+-./?";
const ALPHABET64: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz-+";
const ALPHANUMERIC: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ /@";

const NBASECALL: u32 = 37 * 36 * 10 * 27 * 27 * 27;
const NBASEGRID: u16 = 180 * 180;
const NUSERGRID: u16 = NBASEGRID + 10;
const NMAXGRID: u16 = (1 << 15) - 1;

/// Stands for a callsign sent in its own frame.
pub const ELSEWHERE: &str = "<....>";

/// Callsigns and groups that have a number of their own, from `NBASECALL + 1`.
const BASECALLS: [&str; 54] = [
    ELSEWHERE,
    "@ALLCALL",
    "@JS8NET",
    "@DX/NA",
    "@DX/SA",
    "@DX/EU",
    "@DX/AS",
    "@DX/AF",
    "@DX/OC",
    "@DX/AN",
    "@REGION/1",
    "@REGION/2",
    "@REGION/3",
    "@GROUP/0",
    "@GROUP/1",
    "@GROUP/2",
    "@GROUP/3",
    "@GROUP/4",
    "@GROUP/5",
    "@GROUP/6",
    "@GROUP/7",
    "@GROUP/8",
    "@GROUP/9",
    "@COMMAND",
    "@CONTROL",
    "@NET",
    "@NTS",
    "@RESERVE/0",
    "@RESERVE/1",
    "@RESERVE/2",
    "@RESERVE/3",
    "@RESERVE/4",
    "@APRSIS",
    "@RAGCHEW",
    "@JS8",
    "@EMCOMM",
    "@ARES",
    "@MARS",
    "@AMRRON",
    "@RACES",
    "@RAYNET",
    "@RADAR",
    "@SKYWARN",
    "@CQ",
    "@HB",
    "@QSO",
    "@QSOPARTY",
    "@CONTEST",
    "@FIELDDAY",
    "@SOTA",
    "@IOTA",
    "@POTA",
    "@QRP",
    "@QRO",
];

/// Directed commands and their numbers. Where two share a number the first
/// listed is the one printed on reception.
const COMMANDS: [(&str, u8); 37] = [
    (" SNR?", 0),
    ("?", 0),
    (" DIT DIT", 1),
    (" NACK", 2),
    (" HEARING?", 3),
    (" GRID?", 4),
    (">", 5),
    (" STATUS?", 6),
    (" STATUS", 7),
    (" HEARING", 8),
    (" MSG", 9),
    (" MSG TO:", 10),
    (" QUERY", 11),
    (" QUERY MSGS", 12),
    (" QUERY MSGS?", 12),
    (" QUERY CALL", 13),
    (" ACK", 14),
    (" GRID", 15),
    (" INFO?", 16),
    (" INFO", 17),
    (" FB", 18),
    (" HW CPY?", 19),
    (" SK", 20),
    (" RR", 21),
    (" QSL?", 22),
    (" QSL", 23),
    (" CMD", 24),
    (" SNR", 25),
    (" NO", 26),
    (" YES", 27),
    (" 73", 28),
    (" HEARTBEAT SNR", 29),
    (" AGN?", 30),
    (" ", 31),
    ("  ", 31),
    (" HEARTBEAT", 255),
    (" CQ", 255),
];

/// Command words that may follow a callsign, in the order they are tried. The
/// flag requires a space or the end of the line after the word.
const COMMAND_WORDS: [(&str, bool); 30] = [
    ("AGN?", false),
    ("QSL?", false),
    ("HW CPY?", false),
    ("MSG TO:", false),
    ("SNR?", false),
    ("INFO?", false),
    ("GRID?", false),
    ("STATUS?", false),
    ("QUERY MSGS?", false),
    ("HEARING?", false),
    ("STATUS", true),
    ("HEARING", true),
    ("QUERY CALL", true),
    ("QUERY MSGS", true),
    ("QUERY", true),
    ("CMD", true),
    ("MSG", true),
    ("NACK", true),
    ("ACK", true),
    ("73", true),
    ("YES", true),
    ("NO", true),
    ("HEARTBEAT SNR", true),
    ("SNR", true),
    ("QSL", true),
    ("RR", true),
    ("SK", true),
    ("FB", true),
    ("INFO", true),
    ("GRID", true),
];

const CQS: [&str; 8] = ["CQ CQ CQ", "CQ DX", "CQ QRP", "CQ CONTEST", "CQ FIELD", "CQ FD", "CQ CQ", "CQ"];

/// The Huffman code of Normal-speed data frames.
const HUFF: [(char, &str); 44] = [
    (' ', "01"),
    ('E', "100"),
    ('T', "1101"),
    ('A', "0011"),
    ('O', "11111"),
    ('I', "11100"),
    ('N', "10111"),
    ('S', "10100"),
    ('H', "00011"),
    ('R', "00000"),
    ('D', "111011"),
    ('L', "110011"),
    ('C', "110001"),
    ('U', "101101"),
    ('M', "101011"),
    ('W', "001011"),
    ('F', "001001"),
    ('G', "000101"),
    ('Y', "000011"),
    ('P', "1111011"),
    ('B', "1111001"),
    ('.', "1110100"),
    ('V', "1100101"),
    ('K', "1100100"),
    ('-', "1100001"),
    ('+', "1100000"),
    ('?', "1011001"),
    ('!', "1011000"),
    ('"', "1010101"),
    ('X', "1010100"),
    ('0', "0010101"),
    ('J', "0010100"),
    ('1', "0010001"),
    ('Q', "0010000"),
    ('2', "0001001"),
    ('Z', "0001000"),
    ('3', "0000101"),
    ('5', "0000100"),
    ('4', "11110101"),
    ('9', "11110100"),
    ('8', "11110001"),
    ('6', "11110000"),
    ('7', "11101011"),
    ('/', "11101010"),
];

fn pattern(p: &str) -> Regex {
    Regex::new(p).expect("fixed pattern")
}

static BASE_CALL: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"\b[0-9A-Z]?[0-9A-Z][0-9][A-Z]?[A-Z]?[A-Z]?(/P)?\b"));
static COMPOUND_CALL: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"^(?:[@]?|\b)[A-Z0-9/@][A-Z0-9/]{0,2}/?[A-Z0-9/]{0,3}/?[A-Z0-9/]{0,3}\b"));
static LETTER_DIGIT: LazyLock<Regex> = LazyLock::new(|| pattern("[0-9][A-Z]|[A-Z][0-9]"));
static CALL: LazyLock<Regex> = LazyLock::new(|| pattern("^[@]?[A-Z0-9/]+"));
static NUMBER: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\s?[-+]?(?:3[01]|[0-2]?[0-9])"));
static GRID: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\s?[A-R]{2}[0-9]{2}"));
static BEACON: LazyLock<Regex> = LazyLock::new(|| {
    pattern(concat!(
        r"^\s*(?:@(?:ALLCALL|HB)\s+)?",
        r"(?P<type>CQ CQ CQ|CQ DX|CQ QRP|CQ CONTEST|CQ FIELD|CQ FD|CQ CQ|CQ|HB|HEARTBEAT)",
        r"(?:\s(?P<grid>[A-R]{2}[0-9]{2}))?\b"
    ))
});
static SNR_AFTER_HEARTBEAT: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\s+SNR"));

fn command_number(command: &str) -> Option<u8> {
    COMMANDS.iter().find(|c| c.0 == command).map(|c| c.1)
}

fn command_text(number: u8) -> &'static str {
    COMMANDS.iter().find(|c| c.1 == number).map_or("", |c| c.0)
}

fn is_snr(command: &str) -> bool {
    matches!(command_number(command), Some(25 | 29))
}

/// Whether text following this command belongs to it.
pub fn command_takes_text(command: &str) -> bool {
    command_number(command).is_some_and(|n| command.contains(' ') || matches!(n, 5 | 9..=13 | 15 | 24))
}

/// Whether that text ends in a three-character check.
pub fn command_is_checked(command: &str) -> bool {
    matches!(command_number(command), Some(5 | 9..=13 | 24))
}

fn basecall(call: &str) -> Option<u32> {
    BASECALLS.iter().position(|&c| c == call).map(|i| NBASECALL + 1 + i as u32)
}

fn whole(re: &Regex, text: &str) -> bool {
    re.find(text).is_some_and(|m| m.len() == text.len())
}

fn valid_compound(call: &str) -> bool {
    if call.len() - call.matches('/').count() > 9 {
        return false;
    }
    if let Some((first, _)) = call.split_once('/') {
        return basecall(first).is_none();
    }
    call.starts_with('@') || (call.len() > 2 && LETTER_DIGIT.is_match(call))
}

/// Whether `call` can be addressed, and if so whether it needs a frame of its own.
pub fn callsign(call: &str) -> Option<bool> {
    if basecall(call).is_some() {
        return Some(false);
    }
    if whole(&BASE_CALL, call) {
        return (call.len() > 2 && LETTER_DIGIT.is_match(call)).then_some(false);
    }
    (whole(&COMPOUND_CALL, call) && valid_compound(call)).then_some(true)
}

/// Whether a station with this callsign identifies with a compound frame.
fn is_compound(call: &str) -> bool {
    if (basecall(call).is_some() && !call.starts_with('@')) || whole(&BASE_CALL, call) {
        return false;
    }
    whole(&COMPOUND_CALL, call) && valid_compound(call)
}

fn index(alphabet: &[u8], c: u8) -> Option<u64> {
    alphabet.iter().position(|&a| a == c).map(|i| i as u64)
}

/// 64 high bits and 8 low bits as twelve characters.
fn pack72(value: u64, rem: u8) -> String {
    let mut out = [0u8; 12];
    out[11] = ALPHABET64[usize::from(rem & 63)];
    out[10] = ALPHABET64[(((value & 15) << 2) as usize) | usize::from(rem >> 6)];
    let mut v = value >> 4;
    for i in (0..10).rev() {
        out[i] = ALPHABET64[(v & 63) as usize];
        v >>= 6;
    }
    out.iter().map(|&b| char::from(b)).collect()
}

fn unpack72(frame: &str) -> Option<(u64, u8)> {
    let v: Vec<u64> = frame.bytes().map(|c| index(ALPHABET64, c)).collect::<Option<_>>()?;
    if v.len() != 12 {
        return None;
    }
    let mut value = 0;
    for (i, &six) in v.iter().take(10).enumerate() {
        value |= six << (58 - 6 * i);
    }
    value |= v[10] >> 2;
    Some((value, (((v[10] & 3) << 6) | v[11]) as u8))
}

fn pack16(value: u16) -> String {
    let v = usize::from(value);
    [v / 1681, v % 1681 / 41, v % 41].map(|i| char::from(ALPHABET41[i])).iter().collect()
}

/// The check appended to relayed and stored messages: CRC-16/KERMIT.
pub fn checksum16(text: &str) -> String {
    let mut crc = 0u16;
    for byte in text.bytes() {
        crc ^= u16::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 == 1 { 0x8408 } else { 0 };
        }
    }
    pack16(crc)
}

/// A callsign or group as 28 bits and the portable flag; zero means it has none.
fn pack_callsign(call: &str) -> (u32, bool) {
    if let Some(n) = basecall(call) {
        return (n, false);
    }
    let (mut call, portable) = match call.strip_suffix("/P") {
        Some(base) => (base.to_string(), true),
        None => (call.to_string(), false),
    };
    if let Some(rest) = call.strip_prefix("3DA0") {
        call = format!("3D0{rest}");
    }
    if call.starts_with("3X") && call.as_bytes().get(2).is_some_and(u8::is_ascii_uppercase) {
        call = format!("Q{}", &call[2..]);
    }
    if !(2..=6).contains(&call.len()) {
        return (0, portable);
    }
    let mut tries = vec![call.clone()];
    match call.len() {
        2 => tries.push(format!(" {call}   ")),
        3 => tries.extend([format!(" {call}  "), format!("{call}   ")]),
        4 => tries.extend([format!(" {call} "), format!("{call}  ")]),
        5 => tries.extend([format!(" {call}"), format!("{call} ")]),
        _ => {}
    }
    static SLOTS: LazyLock<Regex> = LazyLock::new(|| pattern("[0-9A-Z ][0-9A-Z][0-9][A-Z ][A-Z ][A-Z ]"));
    let Some(m) = tries.iter().filter_map(|t| SLOTS.find(t)).next_back() else {
        return (0, portable);
    };
    let c: Vec<u32> = m.as_str().bytes().filter_map(|c| index(ALPHANUMERIC, c)).map(|v| v as u32).collect();
    let mut packed = c[0];
    packed = 36 * packed + c[1];
    packed = 10 * packed + c[2];
    for &letter in &c[3..6] {
        packed = (27 * packed + letter).wrapping_sub(10);
    }
    (packed, portable)
}

fn unpack_callsign(mut value: u32, portable: bool) -> String {
    if value > NBASECALL {
        if let Some(call) = BASECALLS.get((value - NBASECALL - 1) as usize) {
            return (*call).to_string();
        }
    }
    let mut word = [b' '; 6];
    for i in (3..6).rev() {
        word[i] = ALPHANUMERIC[(value % 27 + 10) as usize];
        value /= 27;
    }
    word[2] = ALPHANUMERIC[(value % 10) as usize];
    value /= 10;
    word[1] = ALPHANUMERIC[(value % 36) as usize];
    value /= 36;
    word[0] = ALPHANUMERIC[(value as usize).min(ALPHANUMERIC.len() - 1)];
    let mut call: String = word.iter().map(|&b| char::from(b)).collect();
    if let Some(rest) = call.strip_prefix("3D0") {
        call = format!("3DA0{rest}");
    }
    if call.starts_with('Q') && call.as_bytes()[1].is_ascii_uppercase() {
        call = format!("3X{}", &call[1..]);
    }
    if portable {
        call = format!("{}/P", call.trim());
    }
    call.trim().to_string()
}

/// Radix of each of the eleven places of a compound callsign.
const PLACES: [u64; 11] = [39, 38, 38, 2, 38, 38, 38, 2, 38, 38, 38];

fn pack_compound_call(call: &str) -> u64 {
    let mut word: Vec<u8> = call.bytes().filter(|c| ALPHANUMERIC.contains(c)).collect();
    for at in [3, 7] {
        if word.len() > at && word[at] != b'/' {
            word.insert(at, b' ');
        }
    }
    word.resize(word.len().max(11), b' ');
    PLACES.iter().zip(&word).fold(0, |packed, (&radix, &c)| {
        let digit = if radix == 2 { u64::from(c == b'/') } else { index(ALPHANUMERIC, c).unwrap_or(36) };
        packed * radix + digit
    })
}

fn unpack_compound_call(mut packed: u64) -> String {
    let mut word = [b' '; 11];
    for i in (0..11).rev() {
        let digit = packed % PLACES[i];
        packed /= PLACES[i];
        word[i] = match (PLACES[i], digit) {
            (2, 1) => b'/',
            (2, _) => b' ',
            _ => ALPHANUMERIC[digit as usize],
        };
    }
    word.iter().filter(|&&c| c != b' ').map(|&c| char::from(c)).collect()
}

/// A four-character locator to degrees, longitude positive westward as JS8Call
/// counts it.
fn grid_degrees(grid: &str) -> (f32, f32) {
    let g = grid.as_bytes();
    let part = |i: usize, base: u8| i32::from(g[i]) - i32::from(base);
    // JS8Call takes the middle of subsquare "mm".
    let long =
        (180 - 20 * part(0, b'A')) as f32 - (2 * part(2, b'0')) as f32 - (5.0 * (12.0 + 0.5) / 60.0) as f32;
    let lat = (-90 + 10 * part(1, b'A') + part(3, b'0')) as f32 + (2.5 * (12.0 + 0.5) / 60.0) as f32;
    (long, lat)
}

fn pack_grid(grid: &str) -> u16 {
    let (long, lat) = grid_degrees(grid);
    let (long, lat) = (long as i32, (lat + 90.0) as i32);
    (((long + 180) / 2) * 180 + lat) as u16
}

fn unpack_grid(value: u16) -> String {
    if value > NBASEGRID {
        return String::new();
    }
    let lat = f32::from(value % 180) - 90.0;
    let mut long = (i32::from(value / 180) * 2 - 180 + 2) as f32;
    if long < -180.0 {
        long += 360.0;
    }
    if long > 180.0 {
        long -= 360.0;
    }
    let nlong = (60.0 * (180.0 - f64::from(long)) / 5.0) as i32;
    let nlat = (60.0 * f64::from(lat + 90.0) / 2.5) as i32;
    let c = |base: u8, n: i32| char::from(base.wrapping_add(n as u8));
    [c(b'A', nlong / 240), c(b'A', nlat / 240), c(b'0', (nlong % 240) / 24), c(b'0', (nlat % 240) / 24)]
        .iter()
        .collect()
}

/// The centre of a four-character locator, latitude and longitude east.
pub fn grid_centre(grid: &str) -> Option<(f64, f64)> {
    let g = grid.as_bytes();
    if g.len() != 4 || !GRID.is_match(grid) {
        return None;
    }
    let lat = f64::from(g[1] - b'A') * 10.0 - 90.0 + f64::from(g[3] - b'0') + 0.5;
    let lon = f64::from(g[0] - b'A') * 20.0 - 180.0 + f64::from(g[2] - b'0') * 2.0 + 1.0;
    Some((lat, lon))
}

pub fn format_snr(snr: i32) -> String {
    format!("{}{:02}", if snr < 0 { '-' } else { '+' }, snr.abs())
}

/// A number or SNR into six bits; absent is zero.
fn pack_number(number: &str) -> u8 {
    let number = number.trim();
    if number.is_empty() {
        0
    } else {
        (number.parse::<i32>().unwrap_or(0).clamp(-30, 31) + 31) as u8
    }
}

fn compound_frame(call: &str, kind: u8, num: u16, bits3: u8) -> Option<String> {
    let packed = pack_compound_call(call);
    if packed == 0 {
        return None;
    }
    let value = u64::from(kind) << 61 | packed << 11 | u64::from(num >> 5);
    Some(pack72(value, ((num & 31) as u8) << 3 | bits3))
}

/// The length of the command after a callsign, including a leading space.
fn command_after(rest: &str) -> usize {
    let spaced = rest.starts_with(char::is_whitespace);
    for skip in [usize::from(spaced), 0] {
        let tail = &rest[skip..];
        for (word, bounded) in COMMAND_WORDS.iter().chain(&[("DIT DIT", true)]) {
            if let Some(after) = tail.strip_prefix(word) {
                if !bounded || after.is_empty() || after.starts_with(' ') {
                    return skip + word.len();
                }
            }
        }
        if tail.starts_with(['?', '>', ' ']) {
            return skip + 1;
        }
    }
    0
}

/// "CALL command number" at the start of a line: the three parts.
fn command_line(line: &str) -> Option<(&str, &str, &str)> {
    let call = CALL.find(line)?.as_str();
    let rest = &line[call.len()..];
    let command = &rest[..command_after(rest)];
    let rest = &rest[command.len()..];
    let number = if command.ends_with("SNR") { NUMBER.find(rest).map_or("", |m| m.as_str()) } else { "" };
    Some((call, command, number))
}

/// CQ or heartbeat at the start of a line: the frame and the characters used.
fn pack_beacon(line: &str, mycall: &str) -> Option<(String, usize)> {
    let c = BEACON.captures(line)?;
    let whole = c.get(0)?;
    let kind = c.name("type")?.as_str();
    if kind == "HEARTBEAT" && SNR_AFTER_HEARTBEAT.is_match(&line[c.name("type")?.end()..]) {
        return None;
    }
    let mut extra = c.name("grid").map_or(NMAXGRID, |g| pack_grid(g.as_str()));
    let mut bits3 = 0;
    if kind.starts_with("CQ") {
        extra |= 1 << 15;
        bits3 = CQS.iter().position(|&q| q == kind).unwrap_or(0) as u8;
    }
    Some((compound_frame(mycall, HEARTBEAT, extra, bits3)?, whole.end()))
}

/// "`CALL GRID" or "`CALL command": a callsign in its own frame.
fn pack_compound(line: &str) -> Option<(String, usize)> {
    let tail = line.trim_start().strip_prefix('`')?;
    let call = CALL.find(tail)?.as_str();
    let mut at = line.len() - tail.len() + call.len();
    let grid = GRID.find(&line[at..]).map_or("", |m| m.as_str());
    at += grid.len();
    let command = &line[at..at + command_after(&line[at..])];
    at += command.len();
    let number =
        if command.ends_with("SNR") { NUMBER.find(&line[at..]).map_or("", |m| m.as_str()) } else { "" };
    at += number.len();

    let mut kind = COMPOUND;
    let mut extra = NMAXGRID;
    match command_number(command) {
        Some(n) => {
            let value = if is_snr(command_text(n)) {
                (2 | u8::from(n == 29)) << 6 | (pack_number(number) & 63)
            } else {
                n & 127
            };
            extra = NUSERGRID + u16::from(value);
            kind = COMPOUND_DIRECTED;
        }
        None if !grid.is_empty() => extra = pack_grid(grid.trim()),
        None => {}
    }
    Some((compound_frame(call, kind, extra, 0)?, at))
}

struct Directed<'a> {
    frame: String,
    used: usize,
    to: &'a str,
    command: &'a str,
    number: &'a str,
    to_compound: bool,
}

fn pack_directed<'a>(line: &'a str, mycall: &str) -> Option<Directed<'a>> {
    let (to, command, number) = command_line(line)?;
    if command.is_empty() || to == mycall {
        return None;
    }
    let to_compound = callsign(to)?;
    let number_of = command_number(command.trim()).or_else(|| command_number(command))?;
    let command = match command_number(command.trim()) {
        Some(_) => command.trim(),
        None => command,
    };
    let from = if is_compound(mycall) { ELSEWHERE } else { mycall };
    let (from, from_portable) = pack_callsign(from);
    let (packed_to, to_portable) = pack_callsign(if to_compound { ELSEWHERE } else { to });
    if from == 0 || packed_to == 0 {
        return None;
    }
    let value = u64::from(DIRECTED) << 61
        | u64::from(from) << 33
        | u64::from(packed_to) << 5
        | u64::from(number_of % 32);
    let extra = u8::from(from_portable) << 7 | u8::from(to_portable) << 6 | pack_number(number);
    let used = to.len() + command_after(&line[to.len()..]) + number.len();
    Some(Directed { frame: pack72(value, extra), used, to, command, number, to_compound })
}

/// Frames up to 72 bits of codewords, then pads with a zero and ones.
fn pad(mut bits: Vec<bool>) -> String {
    let mut first = true;
    while bits.len() < 72 {
        bits.push(!std::mem::take(&mut first));
    }
    let number = |b: &[bool]| b.iter().fold(0u64, |v, &b| v << 1 | u64::from(b));
    pack72(number(&bits[..64]), number(&bits[64..]) as u8)
}

fn take_codes(
    mut bits: Vec<bool>,
    codes: impl IntoIterator<Item = (Vec<bool>, usize)>,
) -> (Vec<bool>, usize) {
    let mut used = 0;
    for (code, chars) in codes {
        if bits.len() + code.len() >= 72 {
            break;
        }
        bits.extend(code);
        used += chars;
    }
    (bits, used)
}

/// As much of `line` as fits one data frame: the frame and the characters used.
fn pack_data(line: &str, fast: bool) -> (String, usize) {
    if fast {
        let (bits, used) = take_codes(Vec::new(), jsc::compress(line));
        return (pad(bits), used);
    }
    let code = |c: char| HUFF.iter().find(|h| h.0 == c).map(|h| h.1);
    let huffable = line.chars().all(|c| code(c.to_ascii_uppercase()).is_some());
    let (huff, huff_used) = if huffable {
        let codes = line.chars().filter_map(code).map(|c| (c.bytes().map(|b| b == b'1').collect(), 1));
        take_codes(vec![true, false], codes)
    } else {
        (Vec::new(), 0)
    };
    let (dense, dense_used) = take_codes(vec![true, true], jsc::compress(line));
    if huff_used > dense_used {
        (pad(huff), huff_used)
    } else {
        (pad(dense), dense_used)
    }
}

/// A frame ready to encode: twelve characters and its type bits.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub text: String,
    pub bits: u8,
}

/// Splits a line (upper case, starting with anything but the sender's own
/// callsign) into the frames JS8Call would send for it. `fast` is every speed
/// but Normal.
pub fn build(mycall: &str, text: &str, fast: bool) -> Result<Vec<Frame>, String> {
    let mut frames: Vec<Frame> = Vec::new();
    let mut line = text.to_string();
    for prefix in [format!("{mycall}:"), format!("{mycall} ")] {
        if let Some(rest) = line.strip_prefix(&prefix) {
            line = rest.trim_start().to_string();
            break;
        }
    }
    let (mut directed, mut data) = (false, false);
    while !line.is_empty() {
        if frames.len() > 64 {
            return Err("The message is too long.".into());
        }
        let beacon = pack_beacon(&line, mycall);
        let compound = pack_compound(&line);
        let command = pack_directed(&line, mycall);
        if !directed && !data {
            if let Some((text, used)) = beacon.clone().or_else(|| compound.clone()) {
                frames.push(Frame { text, bits: 0 });
                line.drain(..used);
                continue;
            }
            if let Some(d) = command {
                directed = true;
                if is_compound(mycall) || d.to_compound {
                    // No trailing space: without a locator JS8Call's own "`CALL "
                    // would read as free text addressed to this station.
                    let identify = pack_compound(&format!("`{mycall}"));
                    let address = pack_compound(&format!("`{}{}{}", d.to, d.command, d.number));
                    let (Some(identify), Some(address)) = (identify, address) else {
                        return Err("That callsign cannot be encoded.".into());
                    };
                    frames.extend([identify, address].map(|(text, _)| Frame { text, bits: 0 }));
                } else {
                    frames.push(Frame { text: d.frame.clone(), bits: 0 });
                }
                let (used, takes, checked) =
                    (d.used, command_takes_text(d.command), command_is_checked(d.command));
                line.drain(..used);
                if takes && !line.is_empty() {
                    line = line.trim_start().to_string();
                    if checked {
                        line = format!("{line} {}", checksum16(&line));
                    }
                }
                continue;
            }
        }
        // Free text with no addressee carries the sender's callsign.
        if frames.is_empty() && beacon.is_none() && compound.is_none() && !line.contains(mycall) {
            let addressed = command_line(&line).is_some_and(|(to, _, _)| callsign(to).is_some());
            if !addressed {
                line = format!("{mycall}: {line}");
            }
        }
        let (text, used) = pack_data(&line, fast);
        if used == 0 {
            return Err(format!("JS8 cannot send {:?}.", line.chars().take(10).collect::<String>()));
        }
        data = true;
        frames.push(Frame { text, bits: if fast { DATA } else { 0 } });
        line.drain(..used.min(line.len()));
    }
    if let Some(first) = frames.first_mut() {
        first.bits |= FIRST;
    }
    if let Some(last) = frames.last_mut() {
        last.bits |= LAST;
    }
    Ok(frames)
}

/// What one received frame says.
#[derive(Debug, Clone, PartialEq)]
pub enum Content {
    /// CQ or heartbeat.
    Beacon {
        call: String,
        cq: Option<&'static str>,
        grid: String,
    },
    /// A callsign sent ahead of the command that refers to it.
    Compound {
        call: String,
        grid: String,
    },
    /// A command; either callsign may be [`ELSEWHERE`]. `command` keeps the
    /// leading space that separates it from the addressee.
    Directed {
        from: String,
        to: String,
        command: &'static str,
        number: Option<String>,
    },
    Data {
        text: String,
    },
}

impl Content {
    /// The line JS8Call prints for the frame.
    pub fn text(&self) -> String {
        match self {
            Self::Beacon { call, cq: Some(cq), grid } => format!("{call}: @ALLCALL {cq} {grid} "),
            Self::Beacon { call, grid, .. } => format!("{call}: @HB HEARTBEAT {grid} "),
            Self::Compound { call, .. } => format!("{call}: "),
            Self::Directed { from, to, command, number } => {
                let number = number.as_deref().map_or(String::new(), |n| format!(" {n}"));
                if from.is_empty() {
                    format!("{to}{command}{number} ")
                } else {
                    format!("{from}: {to}{command}{number} ")
                }
            }
            Self::Data { text } => text.clone(),
        }
    }
}

/// Unpacks a received frame. A compound command has an empty `from`: its sender
/// was named in the frame before.
pub fn unpack(frame: &str, bits: u8) -> Option<Content> {
    let (value, rem) = unpack72(frame)?;
    let all: Vec<bool> =
        (0..64).rev().map(|i| value >> i & 1 == 1).chain((0..8).rev().map(|i| rem >> i & 1 == 1)).collect();
    let last_zero = |b: &[bool]| b.iter().rposition(|&x| !x);
    let data = |text: String| (!text.is_empty()).then_some(Content::Data { text });
    if bits & DATA != 0 {
        let end = last_zero(&all).unwrap_or(all.len());
        return data(jsc::decompress(&all[..end]));
    }
    if all[0] {
        let rest = &all[1..];
        let end = last_zero(rest)?.max(1);
        let body = &rest[1..end];
        return data(if rest[0] { jsc::decompress(body) } else { unhuff(body) });
    }
    let kind = (value >> 61) as u8;
    if kind == DIRECTED {
        let from = unpack_callsign((value >> 33) as u32 & 0x0fff_ffff, rem & 128 != 0);
        let to = unpack_callsign((value >> 5) as u32 & 0x0fff_ffff, rem & 64 != 0);
        let command = command_text((value & 31) as u8);
        let n = i32::from(rem & 63);
        let number =
            (n != 0).then(|| if is_snr(command) { format_snr(n - 31) } else { (n - 31).to_string() });
        return Some(Content::Directed { from, to, command, number });
    }
    let call = unpack_compound_call((value >> 11) & ((1 << 50) - 1));
    let num = ((value & 0x7ff) as u16) << 5 | u16::from(rem >> 3);
    if call.is_empty() {
        return None;
    }
    match kind {
        HEARTBEAT => {
            let cq = (num & 0x8000 != 0).then(|| CQS[usize::from(rem & 7)]);
            Some(Content::Beacon { call, cq, grid: unpack_grid(num & 0x7fff) })
        }
        COMPOUND => Some(Content::Compound { call, grid: unpack_grid(num) }),
        COMPOUND_DIRECTED if (NUSERGRID..NMAXGRID).contains(&num) => {
            let value = (num - NUSERGRID) as u8;
            let (command, number) = if value & 128 != 0 {
                let command = command_text(if value & 64 != 0 { 29 } else { 25 });
                (command, Some(format_snr(i32::from(value & 63) - 31)))
            } else {
                (command_text(value & 127), None)
            };
            Some(Content::Directed { from: String::new(), to: call, command, number })
        }
        _ => None,
    }
}

fn unhuff(bits: &[bool]) -> String {
    let mut out = String::new();
    let mut code = String::new();
    for &bit in bits {
        code.push(if bit { '1' } else { '0' });
        if let Some(h) = HUFF.iter().find(|h| h.1 == code) {
            out.push(h.0);
            code.clear();
        } else if code.len() >= 8 {
            break;
        }
    }
    out
}
