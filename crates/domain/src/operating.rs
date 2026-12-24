//! Operating automation: contest settings, the station assistant (automatic
//! replies and store and forward) and connected links. Modes implement the
//! traits here; only the engine's coordinator ever keys for them.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The contest being operated. An empty `contest` means none.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ContestSetting {
    /// The Cabrillo contest name, such as `ARRL-VHF-JUN`.
    pub contest: String,
    /// What this station sends after the signal report; `#` is the serial number.
    pub exchange: String,
    pub next_serial: u32,
}

impl ContestSetting {
    /// The serial number as sent, at least three digits.
    pub fn serial(&self) -> String {
        format!("{:03}", self.next_serial)
    }

    /// The exchange with the serial number filled in.
    pub fn sent_exchange(&self) -> String {
        self.exchange.replace('#', &self.serial())
    }
}

/// Automatic behaviour chosen by the operator. Replies and heartbeats go out
/// only while transmit is armed, and STOP TX switches them off again. Neither
/// switch is remembered between runs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AssistantSettings {
    pub auto_reply: bool,
    /// Keep messages for other stations and hand them over when asked.
    pub store_forward: bool,
    /// Pass other stations' messages on when they ask.
    #[serde(default)]
    pub relay: bool,
    /// Minutes between heartbeats; zero sends none.
    pub heartbeat_minutes: u32,
    /// Answer to `INFO?`; empty leaves it unanswered.
    pub info: String,
    /// Answer to `STATUS?`; empty leaves it unanswered.
    pub status: String,
    /// When not empty, only these stations are answered or stored for.
    pub allow: Vec<String>,
    /// Never answered or stored for.
    pub block: Vec<String>,
    /// Audio frequency of automatic transmissions.
    pub audio_hz: f64,
}

impl AssistantSettings {
    /// Whether anything here makes the station transmit by itself.
    pub fn automatic(&self) -> bool {
        self.auto_reply || self.relay || self.heartbeat_minutes > 0
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LinkStatus {
    /// What the link is doing, in words.
    pub state: String,
    pub peer: Option<String>,
    pub bandwidth_hz: u32,
    pub connected: bool,
    pub listening: bool,
    pub winlink: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct OperatingStatus {
    pub contest: ContestSetting,
    pub assistant: AssistantSettings,
    /// The next automatic transmission waiting to go out.
    pub queued: Option<String>,
    pub link: Option<LinkStatus>,
    /// The chat and file network, while its mode is selected.
    pub net: Option<crate::net::NetStatus>,
}

/// A message held for another station.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub id: u64,
    pub from: String,
    pub to: String,
    pub body: String,
}

/// A received, addressed message.
#[derive(Debug, Clone)]
pub struct Incoming<'a> {
    pub from: &'a str,
    /// A callsign or `@GROUP`.
    pub to: &'a str,
    pub body: &'a str,
    pub snr_db: Option<f32>,
}

/// What the assistant may know about this station.
#[derive(Debug, Clone)]
pub struct StationFacts<'a> {
    pub my_call: &'a str,
    pub grid: &'a str,
    pub settings: &'a AssistantSettings,
    /// Messages waiting for their recipients.
    pub held: &'a [Held],
    pub now: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// A line for the mode's `prepare`; `delivers` marks a held message as
    /// handed over once it has been sent.
    Reply { line: String, delivers: Option<u64> },
    /// Keep a message for a third station.
    Store { from: String, to: String, body: String },
}

/// A mode's rules for answering by itself. It proposes; it never keys.
pub trait Assistant: Send {
    /// A station was heard, with or without a message.
    fn noted(&mut self, call: &str, now: f64);
    fn heard(&mut self, message: &Incoming, facts: &StationFacts) -> Vec<Action>;
    fn heartbeat(&self, facts: &StationFacts) -> Option<String>;
}

#[derive(Debug, Clone)]
pub struct LinkConfig {
    pub my_call: String,
    pub grid: String,
    pub bandwidth_hz: u32,
    /// Answer connect requests addressed to `my_call`.
    pub listen: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LinkEvent {
    /// A burst to send now.
    Transmit {
        samples: Vec<f32>,
        sample_rate: u32,
    },
    Connected {
        peer: String,
        bandwidth_hz: u32,
    },
    Disconnected,
    Data(Vec<u8>),
    Status(String),
}

/// A connected, acknowledged link. The engine feeds it received audio, except
/// while its own bursts are on the air.
pub trait Link: Send {
    fn connect(&mut self, target: &str) -> Result<(), String>;
    /// Queues bytes for the other station.
    fn send(&mut self, data: &[u8]);
    /// Ends the session, telling the other station.
    fn disconnect(&mut self) -> Result<(), String>;
    fn feed(&mut self, samples: &[f32], sample_rate: u32) -> Vec<LinkEvent>;
    /// Lowest and highest audio frequency of the bursts.
    fn band_hz(&self) -> (f64, f64);
}
