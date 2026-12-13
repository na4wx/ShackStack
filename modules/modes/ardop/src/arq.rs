//! An ARDOP ARQ connection as an object a transmit coordinator can drive.
//!
//! It never keys anything. The driver feeds it received audio continuously, at
//! [`RATE`](crate::RATE) and also when the channel is silent (its timers run on
//! that audio); when it returns [`ArqEvent::Transmit`], the driver decides
//! whether to key, plays the whole burst, unkeys, and resumes feeding audio
//! received afterwards. Audio captured while transmitting is not fed. A reply
//! is expected within a few hundred milliseconds of the other station ending.

use crate::modem::{self, to_i16, Event, Owner, BLOCK};

#[derive(Debug, Clone)]
pub struct ArqConfig {
    pub my_call: String,
    /// Maidenhead locator for ID frames; may be empty.
    pub grid: String,
    /// Largest session bandwidth: 200, 500, 1000 or 2000 Hz.
    pub bandwidth_hz: u32,
    /// Whether to answer connect requests addressed to `my_call`.
    pub listen: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ArqEvent {
    /// Audio to send now, at 12 kHz. It may begin with a turnaround pause.
    Transmit(Vec<f32>),
    Connected {
        peer: String,
        bandwidth_hz: u32,
    },
    Disconnected,
    /// Bytes received in order from the other station.
    Data(Vec<u8>),
    /// Any other line of the modem's host protocol.
    Status(String),
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ArqError(pub String);

/// The only connection the process can hold at a time.
pub struct ArqLink {
    serial: u64,
    pending: Vec<f32>,
}

impl ArqLink {
    /// Takes the modem, which stops any FEC receive session.
    pub fn open(config: &ArqConfig) -> Result<Self, ArqError> {
        if ![200, 500, 1000, 2000].contains(&config.bandwidth_hz) {
            return Err(ArqError("Bandwidth is 200, 500, 1000 or 2000 Hz.".into()));
        }
        let mut modem = modem::lock();
        if matches!(modem.owner, Owner::Link(_)) {
            return Err(ArqError("An ARDOP connection is already open.".into()));
        }
        modem.reset(true);
        modem.command(&format!("MYCALL {}", config.my_call)).map_err(ArqError)?;
        if !config.grid.is_empty() {
            modem.command(&format!("GRIDSQUARE {}", config.grid)).map_err(ArqError)?;
        }
        modem.command(&format!("ARQBW {}MAX", config.bandwidth_hz)).map_err(ArqError)?;
        let listen = if config.listen { "TRUE" } else { "FALSE" };
        modem.command(&format!("LISTEN {listen}")).map_err(ArqError)?;
        let serial = modem.next_serial();
        modem.owner = Owner::Link(serial);
        Ok(Self { serial, pending: Vec::new() })
    }

    fn command(&mut self, text: &str) -> Result<(), ArqError> {
        modem::lock().command(text).map_err(ArqError)
    }

    /// Calls `target`, repeating the request up to `attempts` times.
    pub fn connect(&mut self, target: &str, attempts: u32) -> Result<(), ArqError> {
        self.command(&format!("ARQCALL {target} {}", attempts.clamp(2, 15)))
    }

    /// Queues bytes for the other station and returns how many are waiting.
    pub fn send(&mut self, data: &[u8]) -> usize {
        modem::lock().queue(data)
    }

    /// Ends the session politely; [`ArqEvent::Disconnected`] follows.
    pub fn disconnect(&mut self) -> Result<(), ArqError> {
        self.command("DISCONNECT")
    }

    /// Stops at once, without telling the other station.
    pub fn abort(&mut self) -> Result<(), ArqError> {
        self.command("ABORT")
    }

    /// Feeds received 12 kHz audio and returns what happened, in order.
    pub fn feed(&mut self, samples: &[f32]) -> Vec<ArqEvent> {
        self.pending.extend_from_slice(samples);
        let mut modem = modem::lock();
        let mut out = Vec::new();
        if modem.owner != Owner::Link(self.serial) {
            return out;
        }
        let mut done = 0;
        while self.pending.len() - done >= BLOCK {
            let block: Vec<i16> = self.pending[done..done + BLOCK].iter().map(|&s| to_i16(s)).collect();
            done += BLOCK;
            modem.receive(&block, true);
            for event in modem.events() {
                out.push(translate(event));
            }
            let burst = modem.transmitted();
            if !burst.is_empty() {
                out.push(ArqEvent::Transmit(burst));
                // What follows was captured while this was due to be sent.
                done = self.pending.len();
                break;
            }
        }
        self.pending.drain(..done);
        out
    }
}

impl Drop for ArqLink {
    fn drop(&mut self) {
        let mut modem = modem::lock();
        if modem.owner == Owner::Link(self.serial) {
            modem.reset(false);
            modem.owner = Owner::Nobody;
        }
    }
}

fn translate(event: Event) -> ArqEvent {
    match event {
        Event::Data { tag, bytes } if &tag == b"ARQ" => ArqEvent::Data(bytes),
        Event::Data { tag, bytes } => {
            ArqEvent::Status(format!("{} {}", String::from_utf8_lossy(&tag), String::from_utf8_lossy(&bytes)))
        }
        Event::Line(line) => {
            if line == "DISCONNECTED" {
                return ArqEvent::Disconnected;
            }
            let mut words = line.split_whitespace();
            match (words.next(), words.next(), words.next().map(str::parse)) {
                (Some("CONNECTED"), Some(peer), Some(Ok(bandwidth_hz))) => {
                    ArqEvent::Connected { peer: peer.to_string(), bandwidth_hz }
                }
                _ => ArqEvent::Status(line),
            }
        }
    }
}
