//! Radio control, written from the manufacturers' published serial (CAT / CI-V)
//! command formats. No Hamlib code and no helper daemon.
//!
//! [`read`] writes only queries. [`set_ptt`] and a [`ControlLine`] are the only
//! things that key; [`control`] tunes and changes settings but never keys.
//! Note that `TX;` *keys* a Kenwood, so polling reads transmit status only from
//! replies that are queries on every radio in a family.

pub mod accessory;
pub mod control;
pub mod meters;
mod repeater;

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(1);
const MAX_REPLY: usize = 512;
/// The CI-V address this program uses for itself.
const CONTROLLER: u8 = 0xE0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    /// Icom CI-V, with the radio's address.
    CiV(u8),
    /// Kenwood ASCII `IF;`.
    Kenwood,
    /// The TS-2000 keys with plain `TX;` (its `TX1;` is the sub receiver's
    /// side), numbers its tones differently and has shift and DCS commands.
    KenwoodTs2000,
    /// Elecraft: reads like Kenwood, keys with plain `TX;`.
    Elecraft,
    /// Current Yaesu ASCII `FA;` / `MD0;` (VFO A).
    Yaesu,
    /// Yaesu FT-817/857/897 five-byte commands.
    YaesuClassic,
}

#[derive(Debug, Clone, Copy)]
pub struct Model {
    pub id: &'static str,
    pub name: &'static str,
    pub protocol: Protocol,
}

const fn model(id: &'static str, name: &'static str, protocol: Protocol) -> Model {
    Model { id, name, protocol }
}

/// Icom entries use the factory CI-V address. None is verified on hardware.
pub const MODELS: &[Model] = &[
    model("icom-7300", "Icom IC-7300", Protocol::CiV(0x94)),
    model("icom-705", "Icom IC-705", Protocol::CiV(0xA4)),
    model("icom-7100", "Icom IC-7100", Protocol::CiV(0x88)),
    model("icom-7610", "Icom IC-7610", Protocol::CiV(0x98)),
    model("icom-9700", "Icom IC-9700", Protocol::CiV(0xA2)),
    model("kenwood", "Kenwood (TS-480/590/890)", Protocol::Kenwood),
    model("kenwood-ts2000", "Kenwood TS-2000", Protocol::KenwoodTs2000),
    model("elecraft", "Elecraft (K3/KX3/K4)", Protocol::Elecraft),
    model("yaesu", "Yaesu (FT-991A, FT-710, FTDX10/101)", Protocol::Yaesu),
    model("yaesu-ft8x7", "Yaesu FT-817/818/857/897", Protocol::YaesuClassic),
];

pub fn find(id: &str) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.id == id)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub dial_hz: u64,
    pub mode: String,
    /// `None` when the protocol offers no safe way to ask.
    pub ptt: Option<bool>,
}

pub trait Port: Read + Write + Send {}
impl<T: Read + Write + Send> Port for T {}

/// Serial devices present now. Listing them opens nothing.
pub fn ports() -> Result<Vec<String>, String> {
    let found = serialport::available_ports().map_err(|e| e.to_string())?;
    let mut names: Vec<String> = found
        .into_iter()
        .map(|p| p.port_name)
        // macOS lists each device twice; `cu.` is the one to open for calling out.
        .filter(|n| !n.starts_with("/dev/tty."))
        .collect();
    names.sort();
    Ok(names)
}

/// A serial control line used as push-to-talk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    Rts,
    Dtr,
}

/// Raises or lowers one control line. Raising it keys the transmitter.
pub trait ControlLine: Send {
    fn set(&mut self, on: bool) -> Result<(), String>;
}

struct SerialLine(Box<dyn serialport::SerialPort>, Line);

impl ControlLine for SerialLine {
    fn set(&mut self, on: bool) -> Result<(), String> {
        match self.1 {
            Line::Rts => self.0.write_request_to_send(on),
            Line::Dtr => self.0.write_data_terminal_ready(on),
        }
        .map_err(|e| format!("PTT line failed: {e}"))
    }
}

/// The radio's CAT connection and, when a line keys it, that line.
pub type Connection = (Box<dyn Port>, Option<Box<dyn ControlLine>>);

/// Opens a serial device with no flow control, DTR low and RTS low, or RTS high
/// when `rts_high` is set.
///
/// Many interfaces key the transmitter from these lines. The operating system
/// may raise them for an instant while opening, which this program cannot
/// prevent; they are set at once and the port is then left open. `rts_high` is
/// only ever the operator's choice: a radio set to CAT RTS "enable" (a Yaesu
/// FT-991A, for one) needs it before it will answer.
fn serial(address: &str, baud: u32, rts_high: bool) -> Result<Box<dyn serialport::SerialPort>, String> {
    let fail = |e: &dyn std::fmt::Display| format!("cannot open {address}: {e}");
    let mut port =
        serialport::new(address, baud).timeout(TIMEOUT).dtr_on_open(false).open().map_err(|e| fail(&e))?;
    port.write_request_to_send(rts_high).map_err(|e| fail(&e))?;
    port.write_data_terminal_ready(false).map_err(|e| fail(&e))?;
    Ok(port)
}

/// Opens `tcp://host:port` (a serial-over-network bridge) or a serial device.
pub fn open(address: &str, baud: u32) -> Result<Box<dyn Port>, String> {
    open_with(address, baud, false)
}

fn open_with(address: &str, baud: u32, rts_high: bool) -> Result<Box<dyn Port>, String> {
    let fail = |e: &dyn std::fmt::Display| format!("cannot open {address}: {e}");
    if let Some(network) = address.strip_prefix("tcp://") {
        let target = network.to_socket_addrs().map_err(|e| fail(&e))?.next();
        let target = target.ok_or_else(|| fail(&"no address"))?;
        let stream = TcpStream::connect_timeout(&target, TIMEOUT).map_err(|e| fail(&e))?;
        stream.set_read_timeout(Some(TIMEOUT)).map_err(|e| fail(&e))?;
        stream.set_write_timeout(Some(TIMEOUT)).map_err(|e| fail(&e))?;
        return Ok(Box::new(stream));
    }
    Ok(Box::new(serial(address, baud, rts_high)?))
}

/// Opens the CAT connection and, if asked, the PTT line. An empty line port, or
/// the CAT port itself, means the line is on the CAT port.
pub fn connect(address: &str, baud: u32, line: Option<(Line, &str)>) -> Result<Connection, String> {
    connect_with(address, baud, line, false)
}

/// [`connect`], holding RTS high on the CAT port when `rts_high` is set.
/// Not for a radio keyed by RTS.
pub fn connect_with(
    address: &str,
    baud: u32,
    line: Option<(Line, &str)>,
    rts_high: bool,
) -> Result<Connection, String> {
    let Some((line, port)) = line else { return Ok((open_with(address, baud, rts_high)?, None)) };
    let no_lines = "a network connection has no RTS or DTR line";
    if port.starts_with("tcp://") || (port.is_empty() && address.starts_with("tcp://")) {
        return Err(no_lines.into());
    }
    if port.is_empty() || port == address {
        let cat = serial(address, baud, rts_high)?;
        let keying = cat.try_clone().map_err(|e| format!("cannot use the PTT line: {e}"))?;
        return Ok((Box::new(cat), Some(Box::new(SerialLine(keying, line)))));
    }
    let cat = open_with(address, baud, rts_high)?;
    Ok((cat, Some(Box::new(SerialLine(serial(port, 9600, false)?, line)))))
}

pub fn read(port: &mut dyn Port, protocol: Protocol) -> Result<Reading, String> {
    match protocol {
        Protocol::CiV(address) => read_civ(port, address),
        Protocol::Kenwood | Protocol::KenwoodTs2000 => read_kenwood(port),
        Protocol::Elecraft => {
            // Elecraft's mode 6 is DATA, where Kenwood's is RTTY.
            let mut reading = read_kenwood(port)?;
            match reading.mode.as_str() {
                "RTTY" => reading.mode = "PKTUSB".into(),
                "RTTYR" => reading.mode = "PKTLSB".into(),
                _ => {}
            }
            Ok(reading)
        }
        Protocol::Yaesu => read_yaesu(port),
        Protocol::YaesuClassic => read_yaesu_classic(port),
    }
}

/// Keys or unkeys the radio, taking audio from its data/USB input where the
/// command set distinguishes it from the microphone.
pub fn set_ptt(port: &mut dyn Port, protocol: Protocol, on: bool) -> Result<(), String> {
    match protocol {
        // `TX;` alone would open the microphone on a Kenwood; `TX1;` is data send.
        Protocol::Kenwood => send(port, if on { b"TX1;" } else { b"RX;" }),
        Protocol::KenwoodTs2000 | Protocol::Elecraft => send(port, if on { b"TX;" } else { b"RX;" }),
        Protocol::Yaesu => send(port, if on { b"TX1;" } else { b"TX0;" }),
        Protocol::CiV(address) => {
            let state = u8::from(on);
            send(port, &[0xFE, 0xFE, address, CONTROLLER, 0x1C, 0x00, state, 0xFD])
        }
        Protocol::YaesuClassic => classic(port, [0, 0, 0, 0, if on { 0x08 } else { 0x88 }]),
    }
}

/// Asks whether the radio is transmitting, to confirm [`set_ptt`].
pub fn read_ptt(port: &mut dyn Port, protocol: Protocol) -> Result<bool, String> {
    let state = match protocol {
        Protocol::Kenwood | Protocol::KenwoodTs2000 | Protocol::Elecraft => read_kenwood(port)?.ptt,
        // On current Yaesu radios `TX;` is a query.
        Protocol::Yaesu => Some(ascii_resync(port, "TX;", "TX", 1)? != "0"),
        Protocol::CiV(address) => civ(port, address, &[0x1C, 0x00])?.and_then(|d| d.first().map(|&b| b != 0)),
        // Transmit status: the top bit is clear while transmitting.
        Protocol::YaesuClassic => {
            send(port, &[0, 0, 0, 0, 0xF7])?;
            Some(byte(port, Instant::now() + TIMEOUT)? & 0x80 == 0)
        }
    };
    state.ok_or_else(|| "the radio did not report its transmit state".into())
}

fn send(port: &mut dyn Port, bytes: &[u8]) -> Result<(), String> {
    port.write_all(bytes).and_then(|()| port.flush()).map_err(|e| format!("radio write failed: {e}"))
}

fn byte(port: &mut dyn Port, deadline: Instant) -> Result<u8, String> {
    let mut one = [0];
    match port.read(&mut one) {
        Ok(1) if Instant::now() < deadline => Ok(one[0]),
        Ok(0) => Err("the radio connection closed".into()),
        Ok(_) => Err("no matching reply from the radio".into()),
        Err(e) => Err(format!("no reply from the radio: {e}")),
    }
}

/// The five-byte radios may answer a setting with one status byte; take it so
/// it does not corrupt the next reply.
pub(crate) fn classic(port: &mut dyn Port, command: [u8; 5]) -> Result<(), String> {
    send(port, &command)?;
    let _ = byte(port, Instant::now() + TIMEOUT);
    Ok(())
}

/// Reads `;`-terminated replies until one starts with `prefix`, skipping
/// unsolicited reports.
fn ascii(port: &mut dyn Port, command: &str, prefix: &str) -> Result<String, String> {
    ask(port, command, prefix, None).map_err(|e| match e {
        Asked::Damaged(text) | Asked::Failed(text) => text,
    })
}

/// Times a query is put when each reply to it arrives with its first byte missing.
const RESYNC_ASKS: u32 = 3;

/// [`ascii`] for a query that is safe to repeat, on a radio whose reply sometimes loses its first
/// byte (an FT-991A answering `FA;` with `A014074000;`, seen on real hardware after the line had sat
/// idle). A reply that is plainly this query's answer without its first byte(s) is asked for again
/// at once, when the line is still warm, instead of waiting out the time-out and dropping the link.
///
/// `len` is how long a good answer is after its prefix (`FA` carries exactly nine digits). A reply that
/// is shorter or longer has lost, or gained, a byte somewhere and would otherwise be taken for a real
/// value: `FA00703000;` for 7.030 MHz reads as 703 kHz.
fn ascii_resync(port: &mut dyn Port, command: &str, prefix: &str, len: usize) -> Result<String, String> {
    let mut damaged = String::new();
    for _ in 0..RESYNC_ASKS {
        match ask(port, command, prefix, Some(len)) {
            Ok(rest) => return Ok(rest),
            Err(Asked::Failed(e)) => return Err(e),
            Err(Asked::Damaged(text)) => damaged = text,
        }
    }
    Err(format!("the radio's reply to {command} kept arriving damaged ({damaged:?})"))
}

enum Asked {
    /// An answer to the query with its first byte(s) missing: the damaged text.
    Damaged(String),
    Failed(String),
}

/// True for `text` that is `prefix` with at least its first byte missing, such as `A014074000` for `FA`.
fn lost_its_start(text: &str, prefix: &str) -> bool {
    (1..prefix.len()).any(|cut| prefix.get(cut..).is_some_and(|tail| text.starts_with(tail)))
}

fn ask(port: &mut dyn Port, command: &str, prefix: &str, resync: Option<usize>) -> Result<String, Asked> {
    let fail = Asked::Failed;
    send(port, command.as_bytes()).map_err(fail)?;
    let deadline = Instant::now() + TIMEOUT;
    let mut reply = Vec::new();
    loop {
        let next = match byte(port, deadline) {
            Ok(next) => next,
            // Part of a reply and then nothing: its end was lost. Silence from the start is not that.
            Err(_) if resync.is_some() && !reply.is_empty() => {
                return Err(Asked::Damaged(String::from_utf8_lossy(&reply).into_owned()));
            }
            Err(e) => return Err(Asked::Failed(e)),
        };
        match next {
            b';' => {
                let text = String::from_utf8_lossy(&reply).trim().to_string();
                if let Some(rest) = text.strip_prefix(prefix) {
                    if resync.is_some_and(|len| rest.len() != len) {
                        return Err(Asked::Damaged(text));
                    }
                    return Ok(rest.to_string());
                }
                if text == "?" {
                    return Err(Asked::Failed(format!("the radio rejected {command}")));
                }
                if resync.is_some() && lost_its_start(&text, prefix) {
                    return Err(Asked::Damaged(text));
                }
                reply.clear();
            }
            b if reply.len() < MAX_REPLY => reply.push(b),
            _ => return Err(Asked::Failed("oversized reply from the radio".into())),
        }
    }
}

fn number(text: &str) -> Result<u64, String> {
    match text.parse() {
        Ok(n) if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) => Ok(n),
        _ => Err(format!("unexpected frequency {text:?}")),
    }
}

fn read_kenwood(port: &mut dyn Port) -> Result<Reading, String> {
    // After "IF": 11 digits of frequency, then TX status at 26 and mode at 27.
    let body = ascii(port, "IF;", "IF")?;
    let field = |from, to| body.get(from..to).ok_or_else(|| format!("short status {body:?}"));
    let mode = match field(27, 28)? {
        "1" => "LSB",
        "2" => "USB",
        "3" => "CW",
        "4" => "FM",
        "5" => "AM",
        "6" => "RTTY",
        "7" => "CWR",
        "9" => "RTTYR",
        _ => "unknown",
    };
    let ptt = match field(26, 27)? {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    };
    Ok(Reading { dial_hz: number(field(0, 11)?)?, mode: mode.into(), ptt })
}

fn read_yaesu(port: &mut dyn Port) -> Result<Reading, String> {
    let dial_hz = number(&ascii_resync(port, "FA;", "FA", 9)?)?;
    let mode = match ascii_resync(port, "MD0;", "MD0", 1)?.as_str() {
        "1" => "LSB",
        "2" => "USB",
        "3" => "CW",
        "4" => "FM",
        "5" => "AM",
        "6" => "RTTYR",
        "7" => "CWR",
        "8" => "PKTLSB",
        "9" => "RTTY",
        "A" => "PKTFM",
        "B" => "FMN",
        "C" => "PKTUSB",
        "D" => "AMN",
        "E" => "C4FM",
        _ => "unknown",
    };
    Ok(Reading { dial_hz, mode: mode.into(), ptt: None })
}

/// Two decimal digits in one byte.
fn bcd(value: u8) -> Result<u64, String> {
    let (high, low) = (value >> 4, value & 0x0F);
    if high > 9 || low > 9 {
        return Err("corrupt frequency from the radio".into());
    }
    Ok(u64::from(high * 10 + low))
}

fn read_yaesu_classic(port: &mut dyn Port) -> Result<Reading, String> {
    send(port, &[0, 0, 0, 0, 0x03])?;
    let deadline = Instant::now() + TIMEOUT;
    let mut reply = [0; 5];
    for slot in &mut reply {
        *slot = byte(port, deadline)?;
    }
    // Most significant pair first, in units of 10 Hz.
    let mut tens = 0;
    for &pair in &reply[..4] {
        tens = tens * 100 + bcd(pair)?;
    }
    let mode = match reply[4] {
        0x00 => "LSB",
        0x01 => "USB",
        0x02 => "CW",
        0x03 => "CWR",
        0x04 => "AM",
        0x06 => "WFM",
        0x08 => "FM",
        0x0A => "DIG",
        0x0C => "PKT",
        _ => "unknown",
    };
    Ok(Reading { dial_hz: tens * 10, mode: mode.into(), ptt: None })
}

/// Sends one CI-V query and returns the data of the radio's answer. The bus
/// echoes our own frame and may carry other traffic; both are skipped.
fn civ(port: &mut dyn Port, address: u8, query: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let mut frame = vec![0xFE, 0xFE, address, CONTROLLER];
    frame.extend_from_slice(query);
    frame.push(0xFD);
    send(port, &frame)?;
    let deadline = Instant::now() + TIMEOUT;
    let mut reply: Vec<u8> = Vec::new();
    loop {
        match byte(port, deadline)? {
            0xFD => {
                let start = reply.iter().position(|&b| b != 0xFE).unwrap_or(reply.len());
                if let [to, from, data @ ..] = &reply[start..] {
                    if *to == CONTROLLER && *from == address {
                        if data == [0xFA] {
                            return Ok(None); // the radio does not support this query
                        }
                        if let Some(rest) = data.strip_prefix(query) {
                            return Ok(Some(rest.to_vec()));
                        }
                    }
                }
                reply.clear();
            }
            b if reply.len() < MAX_REPLY => reply.push(b),
            _ => return Err("oversized reply from the radio".into()),
        }
    }
}

/// Sends a CI-V setting and waits for the radio to accept or refuse it.
fn civ_set(port: &mut dyn Port, address: u8, command: &[u8]) -> Result<(), String> {
    let mut frame = vec![0xFE, 0xFE, address, CONTROLLER];
    frame.extend_from_slice(command);
    frame.push(0xFD);
    send(port, &frame)?;
    let deadline = Instant::now() + TIMEOUT;
    let mut reply: Vec<u8> = Vec::new();
    loop {
        match byte(port, deadline)? {
            0xFD => {
                let start = reply.iter().position(|&b| b != 0xFE).unwrap_or(reply.len());
                if let [to, from, answer] = reply[start..] {
                    if to == CONTROLLER && from == address {
                        match answer {
                            0xFB => return Ok(()),
                            0xFA => return Err("the radio refused that setting".into()),
                            _ => {}
                        }
                    }
                }
                reply.clear();
            }
            b if reply.len() < MAX_REPLY => reply.push(b),
            _ => return Err("oversized reply from the radio".into()),
        }
    }
}

fn read_civ(port: &mut dyn Port, address: u8) -> Result<Reading, String> {
    let freq = civ(port, address, &[0x03])?.ok_or("the radio would not report its frequency")?;
    if freq.len() != 5 {
        return Err("unexpected frequency length".into());
    }
    // Least significant pair first.
    let mut dial_hz = 0;
    for &pair in freq.iter().rev() {
        dial_hz = dial_hz * 100 + bcd(pair)?;
    }
    let mode = civ(port, address, &[0x04])?.ok_or("the radio would not report its mode")?;
    let mode = match mode.first() {
        Some(0x00) => "LSB",
        Some(0x01) => "USB",
        Some(0x02) => "AM",
        Some(0x03) => "CW",
        Some(0x04) => "RTTY",
        Some(0x05) => "FM",
        Some(0x07) => "CWR",
        Some(0x08) => "RTTYR",
        Some(0x17) => "DV",
        _ => "unknown",
    };
    // `1C 00` with no data byte reads the transmit state.
    let ptt = civ(port, address, &[0x1C, 0x00])?.and_then(|d| match d.first() {
        Some(0) => Some(false),
        Some(1) => Some(true),
        _ => None,
    });
    Ok(Reading { dial_hz, mode: mode.into(), ptt })
}

#[cfg(test)]
mod tests;
