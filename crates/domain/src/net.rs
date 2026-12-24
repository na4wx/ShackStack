//! A chat and file network run by a mode: what the operator chooses, what is
//! shown, and how the engine drives it. The engine keys nothing for it except
//! through the transmit coordinator.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The operator's choices, given when the net is switched on.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct NetSettings {
    /// `novice`, `technician`, `general`, `advanced` or `extra` (United States).
    pub license: String,
    /// Become the host when there is none, or take over from one that is gone.
    pub host: bool,
    /// Pass messages on for stations that cannot hear each other.
    pub relay: bool,
    /// The net is on a repeater.
    pub repeater: bool,
    /// Only follow what is sent; nothing is ever transmitted. Needs no license.
    #[serde(default)]
    pub listen: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct NetMember {
    pub call: String,
    pub host: bool,
    /// Reaches the host through another member.
    pub behind: bool,
    pub me: bool,
    /// Signal quality, when we hear this station ourselves.
    pub snr_db: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct NetMessage {
    pub id: u32,
    /// UTC, seconds since 1970.
    pub at: f64,
    pub from: String,
    /// Empty for everyone.
    pub to: String,
    /// `text`, `bulletin`, `text_file`, `image` or `file`.
    pub kind: String,
    /// The words of a text or bulletin.
    pub text: String,
    /// File name, for a file.
    pub name: String,
    pub size: u32,
    pub outgoing: bool,
    /// Sent: `waiting`, `sending`, `held`, `delivered`, `sent`, `failed`.
    /// Received: `receiving`, `received`, `incomplete`.
    pub state: String,
    pub have: u32,
    pub total: u32,
    /// The content can be fetched and saved.
    pub file: bool,
}

impl NetMessage {
    /// Gives a message left unfinished when its net ended its final state, and
    /// says whether that changed it.
    pub fn settle(&mut self) -> bool {
        let state = match self.state.as_str() {
            "waiting" | "sending" | "held" => "failed",
            "receiving" => "incomplete",
            _ => return false,
        };
        self.state = state.into();
        true
    }
}

/// Messages a net keeps at hand; older ones are only in the store.
pub const NET_RECENT: usize = 100;

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct NetStatus {
    pub on: bool,
    /// What the net is doing, in words.
    pub state: String,
    /// `off`, `searching`, `joining`, `member`, `host`, `listening` (cannot
    /// join) or `watching` (the operator chose only to listen).
    pub role: String,
    pub settings: NetSettings,
    pub members: Vec<NetMember>,
    /// Changes whenever the messages do.
    pub revision: u32,
    /// Someone else is heard on the frequency, so nothing is sent.
    pub in_use: bool,
    /// Why nothing is being transmitted, when the rules or the radio forbid it.
    pub blocked: Option<String>,
    /// The net may run here with nobody at the controls (47 CFR 97.221(b)).
    pub unattended: bool,
    /// Minutes before an attended net switches itself off.
    pub minutes_left: Option<u32>,
}

/// Something to send: words, or a file as base64.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct NetContent {
    pub kind: String,
    pub text: String,
    pub name: String,
    /// Base64 file content; empty for typed text.
    pub data: String,
}

/// A received or sent file, for saving.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct NetFile {
    pub name: String,
    /// Base64.
    pub data: String,
}

/// The radio as the engine knows it at this moment.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RadioFacts {
    pub dial_hz: Option<u64>,
    /// The radio's mode can carry the signal at all (SSB or FM, or data).
    pub usable: bool,
    pub fm: bool,
    pub lower_sideband: bool,
    /// The S-meter, 0 to 255, when the radio gives it.
    pub meter: Option<u8>,
}

/// One transmission the net wants to make.
pub struct NetBurst {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    /// Lowest and highest frequency relative to the dial; negative is below.
    pub band_hz: (f64, f64),
    pub label: String,
}

/// A network session. Time is passed in as UTC seconds.
pub trait NetDriver: Send {
    fn switch_on(&mut self, now: f64, settings: NetSettings) -> Result<(), String>;
    /// Says goodbye; the goodbye still goes out through [`NetDriver::poll`].
    fn switch_off(&mut self, now: f64);
    /// Nothing further is transmitted.
    fn halt(&mut self, why: &str);
    /// The operator has just done something, so is at the controls.
    fn operator_present(&mut self, now: f64);
    fn radio(&mut self, now: f64, facts: RadioFacts);
    fn feed(&mut self, now: f64, samples: &[f32], sample_rate: u32);
    fn poll(&mut self, now: f64) -> Option<NetBurst>;
    fn send(&mut self, now: f64, to: Option<&str>, content: NetContent) -> Result<(), String>;
    fn file(&self, id: u32) -> Option<NetFile>;
    fn status(&self, now: f64) -> NetStatus;
    /// On, but only to listen.
    fn listening(&self) -> bool;
    /// The latest messages, oldest first.
    fn messages(&self) -> Vec<NetMessage>;
    /// Messages kept from before, oldest first, and the last number given out.
    fn restore(&mut self, saved: Vec<(NetMessage, Vec<u8>)>, last_id: u32);
    /// Messages and their files that are new or changed since the last call.
    fn take_changed(&mut self) -> Vec<(NetMessage, Vec<u8>)>;
    /// Drops every message that is not still on its way.
    fn forget(&mut self);
    /// Off, with nothing left to send.
    fn finished(&self) -> bool;
}

/// Decodes standard base64 as [`crate::module::base64`] writes it.
pub fn unbase64(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut held, mut bits) = (0u32, 0);
    for c in text.bytes().take_while(|&c| c != b'=') {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'\r' | b'\n' => continue,
            _ => return None,
        };
        held = (held << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_comes_back() {
        for n in 0..40u8 {
            let data: Vec<u8> = (0..n).map(|i| i.wrapping_mul(97)).collect();
            assert_eq!(super::unbase64(&crate::module::base64(&data)), Some(data));
        }
        assert_eq!(super::unbase64("a!b"), None);
    }
}
