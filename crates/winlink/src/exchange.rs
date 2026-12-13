//! The calling station's side of a B2F session: login, proposals and the
//! transfer of compressed messages, as a state machine over bytes.

use crate::{lzhuf, secure, Error, Message, MAX_MESSAGE};
use std::collections::VecDeque;

const SOH: u8 = 0x01;
const STX: u8 = 0x02;
const EOT: u8 = 0x04;
/// Messages proposed at a time.
const BATCH: usize = 5;
const MAX_LINE: usize = 1024;

#[derive(Debug, Clone, Default)]
pub struct Config {
    pub my_call: String,
    /// The station being called, for the header line; may be empty.
    pub target: String,
    /// Maidenhead locator; may be empty.
    pub locator: String,
    /// The Winlink account password, used only to answer a challenge.
    pub password: Option<String>,
}

#[derive(Debug)]
pub enum Event {
    /// The gateway took the message.
    Sent(String),
    /// The gateway refused it: it already has it or will not carry it.
    Rejected(String),
    /// The gateway asked to be offered it again later.
    Deferred(String),
    Received(Box<Message>),
    /// A comment line from the gateway.
    Note(String),
    /// Both sides are finished; close the link once the reply is sent.
    Done,
}

struct Outgoing {
    mid: String,
    title: String,
    size: usize,
    data: Vec<u8>,
}

struct Offer {
    mid: String,
    size: usize,
    compressed: usize,
    accept: bool,
}

struct Incoming {
    offer: Offer,
    data: Vec<u8>,
    header_seen: bool,
}

enum State {
    /// Before the gateway's prompt.
    Handshake,
    /// We proposed; waiting for `FS`.
    Answer,
    /// The gateway's turn: proposals, `FF` or `FQ`.
    Turn,
    /// Receiving the accepted messages.
    Transfer(VecDeque<Offer>, Option<Incoming>),
    Done,
}

pub struct Exchange {
    config: Config,
    outbox: VecDeque<Outgoing>,
    proposed: Vec<Outgoing>,
    offers: Vec<Offer>,
    checksum: u8,
    remote_b2: bool,
    challenge: Option<String>,
    /// The gateway said `FF`: it has nothing for us.
    remote_empty: bool,
    state: State,
    input: Vec<u8>,
    events: Vec<Event>,
    /// Identifiers not wanted because they are already stored.
    have: Vec<String>,
}

fn protocol(text: impl Into<String>) -> Error {
    Error::Protocol(text.into())
}

/// Sum of a proposal line and its carriage return.
fn line_sum(line: &str) -> u8 {
    line.bytes().fold(b'\r', u8::wrapping_add)
}

impl Exchange {
    /// `outbox` is offered to the gateway; `have` lists identifiers to refuse
    /// if offered to us.
    pub fn new(config: Config, outbox: &[Message], have: Vec<String>) -> Result<Self, Error> {
        if config.my_call.is_empty() || !config.my_call.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(protocol("a callsign is needed"));
        }
        let outbox = outbox
            .iter()
            .map(|m| {
                let plain = m.to_bytes()?;
                let title =
                    m.subject.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(80).collect();
                Ok(Outgoing { mid: m.mid.clone(), title, size: plain.len(), data: lzhuf::compress(&plain) })
            })
            .collect::<Result<_, Error>>()?;
        Ok(Self {
            config,
            outbox,
            proposed: Vec::new(),
            offers: Vec::new(),
            checksum: 0,
            remote_b2: false,
            challenge: None,
            remote_empty: false,
            state: State::Handshake,
            input: Vec::new(),
            events: Vec::new(),
            have,
        })
    }

    pub fn is_done(&self) -> bool {
        matches!(self.state, State::Done)
    }

    /// What has happened since the last call, also after an error.
    pub fn events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// Takes bytes from the gateway and returns those to send to it.
    pub fn receive(&mut self, bytes: &[u8]) -> Result<Vec<u8>, Error> {
        self.input.extend_from_slice(bytes);
        let mut out = Vec::new();
        loop {
            if matches!(self.state, State::Done) {
                self.input.clear();
                break;
            }
            let progressed = if matches!(self.state, State::Transfer(..)) {
                self.block(&mut out)?
            } else {
                match self.line()? {
                    Some(line) => {
                        self.handle(&line, &mut out)?;
                        true
                    }
                    None => false,
                }
            };
            if !progressed {
                break;
            }
        }
        Ok(out)
    }

    /// The next complete line; every line ends in a carriage return.
    fn line(&mut self) -> Result<Option<String>, Error> {
        loop {
            let Some(length) = self.input.iter().position(|&b| b == b'\r' || b == b'\n') else {
                if self.input.len() > MAX_LINE {
                    return Err(protocol("a line is too long"));
                }
                return Ok(None);
            };
            if length > MAX_LINE {
                return Err(protocol("a line is too long"));
            }
            let line: String = self.input[..length].iter().map(|&b| char::from(b)).collect();
            // A CR LF pair leaves an empty line, skipped below. Binary data only
            // follows an answer we send, so nothing of it can be consumed here.
            self.input.drain(..=length);
            if !line.is_empty() {
                return Ok(Some(line));
            }
        }
    }

    fn handle(&mut self, line: &str, out: &mut Vec<u8>) -> Result<(), Error> {
        if line.starts_with("***") {
            return Err(Error::Remote(line.trim_start_matches(['*', ' ']).to_string()));
        }
        match self.state {
            State::Handshake => return self.handshake(line, out),
            _ if line.starts_with(';') => {
                self.events.push(Event::Note(line.to_string()));
                return Ok(());
            }
            State::Answer => {
                let answers = line.strip_prefix("FS ").ok_or_else(|| protocol("expected an FS answer"))?;
                self.answered(answers.trim(), out)?;
                self.state = State::Turn;
            }
            State::Turn => self.turn(line, out)?,
            State::Transfer(..) | State::Done => {}
        }
        Ok(())
    }

    fn handshake(&mut self, line: &str, out: &mut Vec<u8>) -> Result<(), Error> {
        if let Some(sid) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            let features = sid.rsplit('-').next().unwrap_or("");
            self.remote_b2 = features.contains("B2") && features.ends_with('$');
        } else if let Some(challenge) = line.strip_prefix(";PQ:") {
            self.challenge = Some(challenge.trim().to_string());
        } else if line.ends_with('>') {
            if !self.remote_b2 {
                return Err(protocol("the other station does not offer B2 forwarding"));
            }
            let call = self.config.my_call.to_ascii_uppercase();
            let mut reply = format!(";FW: {call}\r[ShackStack-{}-B2FHM$]\r", env!("CARGO_PKG_VERSION"));
            if let Some(challenge) = &self.challenge {
                let password = self.config.password.as_deref().ok_or(Error::PasswordRequired)?;
                reply += &format!(";PR: {}\r", secure::response(challenge, password));
            }
            let target = &self.config.target;
            if !target.is_empty() {
                reply += &format!("; {target} DE {call}");
                if !self.config.locator.is_empty() {
                    reply += &format!(" ({})", self.config.locator);
                }
                reply += "\r";
            }
            out.extend(reply.bytes());
            self.our_turn(out);
        }
        // Anything else before the prompt is greeting text.
        Ok(())
    }

    /// Proposes the next batch, or says we have nothing more.
    fn our_turn(&mut self, out: &mut Vec<u8>) {
        if self.outbox.is_empty() {
            if self.remote_empty {
                out.extend_from_slice(b"FQ\r");
                self.finish();
            } else {
                out.extend_from_slice(b"FF\r");
                self.state = State::Turn;
            }
            return;
        }
        let count = BATCH.min(self.outbox.len());
        self.proposed = self.outbox.drain(..count).collect();
        let mut sum = 0u8;
        for m in &self.proposed {
            let line = format!("FC EM {} {} {} 0", m.mid, m.size, m.data.len());
            sum = sum.wrapping_add(line_sum(&line));
            out.extend(line.bytes());
            out.push(b'\r');
        }
        out.extend(format!("F> {:02X}\r", sum.wrapping_neg()).bytes());
        self.state = State::Answer;
    }

    /// Sends what the `FS` answer accepts.
    fn answered(&mut self, answers: &str, out: &mut Vec<u8>) -> Result<(), Error> {
        let mut chars = answers.chars().peekable();
        for message in std::mem::take(&mut self.proposed) {
            let answer = chars.next().ok_or_else(|| protocol("fewer answers than proposals"))?;
            let offset = match answer {
                '+' | 'Y' | 'y' | 'H' | 'h' => 0,
                '!' | 'A' | 'a' => {
                    let mut digits = String::new();
                    while let Some(d) = chars.next_if(char::is_ascii_digit) {
                        digits.push(d);
                    }
                    digits.parse::<usize>().map_err(|_| protocol("bad resume offset"))?
                }
                '-' | 'N' | 'n' | 'R' | 'r' | 'E' | 'e' => {
                    self.events.push(Event::Rejected(message.mid));
                    continue;
                }
                '=' | 'L' | 'l' => {
                    self.events.push(Event::Deferred(message.mid));
                    continue;
                }
                _ => return Err(protocol(format!("unknown answer {answer}"))),
            };
            if offset > message.data.len() {
                return Err(protocol("resume offset past the end"));
            }
            send_blocks(&message, offset, out);
            self.events.push(Event::Sent(message.mid));
        }
        Ok(())
    }

    fn turn(&mut self, line: &str, out: &mut Vec<u8>) -> Result<(), Error> {
        if line.starts_with("FQ") {
            self.finish();
        } else if line.starts_with("FF") {
            self.remote_empty = true;
            self.our_turn(out);
        } else if let Some(rest) = line.strip_prefix("FC ") {
            if self.offers.len() >= BATCH {
                return Err(protocol("too many proposals at once"));
            }
            self.checksum = self.checksum.wrapping_add(line_sum(line));
            let mut words = rest.split_whitespace();
            let (kind, mid) = (words.next(), words.next());
            let mut number = || words.next().and_then(|w| w.parse::<usize>().ok());
            let (size, compressed) = (number(), number());
            let (Some("EM" | "CM"), Some(mid), Some(size), Some(compressed)) = (kind, mid, size, compressed)
            else {
                return Err(protocol(format!("unreadable proposal: {line}")));
            };
            let accept =
                !self.have.iter().any(|h| h == mid) && size <= MAX_MESSAGE && compressed <= MAX_MESSAGE;
            self.offers.push(Offer { mid: mid.to_string(), size, compressed, accept });
        } else if let Some(rest) = line.strip_prefix("F>") {
            if !rest.trim().is_empty() {
                let given = u8::from_str_radix(rest.trim(), 16).map_err(|_| protocol("bad checksum"))?;
                if given.wrapping_add(self.checksum) != 0 {
                    return Err(protocol("proposal checksum mismatch"));
                }
            }
            self.checksum = 0;
            let offers = std::mem::take(&mut self.offers);
            if offers.is_empty() {
                return Err(protocol("an empty proposal"));
            }
            let answers: String = offers.iter().map(|o| if o.accept { '+' } else { '-' }).collect();
            out.extend(format!("FS {answers}\r").bytes());
            let wanted: VecDeque<Offer> = offers.into_iter().filter(|o| o.accept).collect();
            if wanted.is_empty() {
                self.our_turn(out);
            } else {
                self.state = State::Transfer(wanted, None);
            }
        } else {
            return Err(protocol(format!("unexpected line: {line}")));
        }
        Ok(())
    }

    /// Consumes one transfer block, if a whole one is buffered.
    fn block(&mut self, out: &mut Vec<u8>) -> Result<bool, Error> {
        let State::Transfer(wanted, current) = &mut self.state else { return Ok(false) };
        // A line ending left over from the proposal.
        if current.is_none() {
            let skip = self.input.iter().take_while(|&&b| b == b'\n' || b == b'\r').count();
            self.input.drain(..skip);
        }
        let Some(&kind) = self.input.first() else { return Ok(false) };
        if kind == b'*' {
            // An error report in place of a message.
            return match self.input.iter().position(|&b| b == b'\r') {
                Some(end) => Err(Error::Remote(String::from_utf8_lossy(&self.input[..end]).into_owned())),
                None => Ok(false),
            };
        }
        let Some(&second) = self.input.get(1) else { return Ok(false) };
        match (kind, current.as_mut()) {
            (SOH, None) => {
                let length = usize::from(second);
                if self.input.len() < 2 + length {
                    return Ok(false);
                }
                self.input.drain(..2 + length);
                let offer = wanted.pop_front().ok_or_else(|| protocol("a message nobody asked for"))?;
                *current = Some(Incoming { offer, data: Vec::new(), header_seen: true });
            }
            (STX, Some(incoming)) if incoming.header_seen => {
                let length = if second == 0 { 256 } else { usize::from(second) };
                if self.input.len() < 2 + length {
                    return Ok(false);
                }
                if incoming.data.len() + length > incoming.offer.compressed {
                    return Err(protocol("more data than proposed"));
                }
                incoming.data.extend(self.input.drain(..2 + length).skip(2));
            }
            (EOT, Some(incoming)) => {
                let sum = incoming.data.iter().fold(second, |a, &b| a.wrapping_add(b));
                if sum != 0 || incoming.data.len() != incoming.offer.compressed {
                    return Err(protocol("a message arrived damaged"));
                }
                self.input.drain(..2);
                let plain = lzhuf::decompress(&incoming.data, incoming.offer.size)?;
                if plain.len() != incoming.offer.size {
                    return Err(protocol("a message is not the proposed size"));
                }
                let message = Message::parse(&plain)?;
                if message.mid != incoming.offer.mid {
                    return Err(protocol("a message has the wrong identifier"));
                }
                self.events.push(Event::Received(Box::new(message)));
                *current = None;
                if wanted.is_empty() {
                    self.our_turn(out);
                }
            }
            _ => return Err(protocol("unexpected transfer block")),
        }
        Ok(true)
    }

    fn finish(&mut self) {
        self.state = State::Done;
        self.events.push(Event::Done);
    }
}

/// `SOH` header (title and offset), `STX` data blocks and `EOT` with the
/// checksum. A resumed transfer repeats the six byte prefix first.
fn send_blocks(message: &Outgoing, offset: usize, out: &mut Vec<u8>) {
    let offset_text = offset.to_string();
    let title = if message.title.is_empty() { "No title" } else { &message.title };
    out.push(SOH);
    out.push((title.len() + offset_text.len() + 2) as u8);
    out.extend(title.bytes());
    out.push(0);
    out.extend(offset_text.bytes());
    out.push(0);
    let data: Vec<u8> = if offset == 0 {
        message.data.clone()
    } else {
        message.data.iter().take(6).chain(&message.data[offset..]).copied().collect()
    };
    for chunk in data.chunks(250) {
        out.push(STX);
        out.push(chunk.len() as u8);
        out.extend_from_slice(chunk);
    }
    out.push(EOT);
    out.push(data.iter().fold(0u8, |a, &b| a.wrapping_add(b)).wrapping_neg());
}
