//! Contract for analysis and mode modules. Modules receive sample blocks and
//! emit outputs; they never see hardware handles or PTT.

use serde::{Deserialize, Serialize};
use std::sync::mpsc::{SyncSender, TrySendError};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ModuleManifest {
    /// Namespaced, e.g. `shackstack.mode.cw`.
    pub id: String,
    pub name: String,
    pub version: String,
    /// Semver requirement on the host module API.
    pub host_api: String,
    pub entry_point: String,
    pub targets: Vec<String>,
    pub dependencies: Vec<String>,
    pub license: String,
    pub capabilities: Vec<String>,
    pub permissions: Vec<String>,
    pub config_version: u32,
    pub settings: Vec<SettingSpec>,
    pub max_cpu_ms_per_block: u32,
    pub family: String,
    pub description: String,
    /// Declarative view; the shell renders by kind and never by module id.
    pub view: ViewKind,
    /// Radio mode this module expects: `usb`, `lsb`, `cw`, `am`, `fm`,
    /// `data-usb`, `data-lsb`, `data-fm`, or empty.
    #[serde(default)]
    pub radio_mode: String,
    /// Common dial frequencies in hertz, offered as buttons.
    #[serde(default)]
    #[ts(type = "number[]")]
    pub frequencies: Vec<u64>,
    /// Length of a slotted mode's UTC period in seconds.
    #[serde(default)]
    pub period_s: Option<f64>,
    /// Highest audio frequency in hertz this mode has a use for: the width of the waterfall.
    #[serde(default = "scope_hz")]
    pub scope_hz: u32,
}

/// The audio a voice receiver passes, with a little to spare.
fn scope_hz() -> u32 {
    3_500
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum ViewKind {
    Transcript,
    Measurements,
    /// Time-slotted decode table.
    Decodes,
    /// Received pictures, drawn line by line.
    Picture,
    /// A chat and file network: members and messages.
    Net,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SettingSpec {
    pub key: String,
    pub label: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Field {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Output {
    /// Appended to a transcript.
    Text { text: String },
    /// An addressed message, for the inbox. `number` is set when the sender
    /// asked for an acknowledgement under that number.
    Message {
        from: String,
        to: String,
        body: String,
        transport: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        number: Option<String>,
    },
    /// A station's reported position.
    Position { station: String, lat: f64, lon: f64 },
    /// Replaces the current measurement set.
    Measurements { fields: Vec<Field> },
    /// One row of a decode table. `score` is the decoder's sync score, not an SNR.
    Decode {
        utc: Option<String>,
        dt_s: f32,
        freq_hz: f32,
        score: i32,
        /// Estimated SNR in 2500 Hz, when it could be measured.
        snr_db: Option<f32>,
        /// Set when this message invites an answer from that station.
        caller: Option<String>,
        message: String,
    },
    /// One line of a received picture. `rgb` is base64 of `width` RGB triples.
    /// A new `image` number starts a new picture.
    ImageRow { image: u32, width: u32, height: u32, y: u32, rgb: String },
}

pub struct Tagged {
    pub generation: u64,
    pub at_s: f64,
    pub output: Output,
}

/// Bounded, generation-tagged output channel. The engine discards anything
/// whose generation is not current, so late results cannot leak across sessions.
#[derive(Clone)]
pub struct Sink {
    generation: u64,
    tx: SyncSender<Tagged>,
}

impl Sink {
    pub fn new(generation: u64, tx: SyncSender<Tagged>) -> Self {
        Self { generation, tx }
    }

    /// Returns false if the queue is full (output dropped) or the engine is gone.
    pub fn emit(&self, at_s: f64, output: Output) -> bool {
        !matches!(
            self.tx.try_send(Tagged { generation: self.generation, at_s, output }),
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_))
        )
    }
}

#[derive(Debug, Clone)]
pub struct SessionConfig {
    pub sample_rate: u32,
    pub analysis_hz: f64,
    /// UTC (Unix seconds) of source time zero, if known.
    pub utc_origin_s: Option<f64>,
    /// Operator values for the manifest's settings.
    pub settings: std::collections::BTreeMap<String, f64>,
}

impl SessionConfig {
    pub fn new(sample_rate: u32, analysis_hz: f64) -> Self {
        Self { sample_rate, analysis_hz, utc_origin_s: None, settings: Default::default() }
    }

    pub fn setting(&self, key: &str, default: f64) -> f64 {
        self.settings.get(key).copied().unwrap_or(default)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ModuleError(pub String);

pub trait ModeSession: Send {
    /// `start_s` is the source time of the first sample in the block.
    fn process(&mut self, samples: &[f32], start_s: f64);
    fn set_analysis_frequency(&mut self, hz: f64);
    /// The source has no more samples; decode anything still buffered.
    fn source_ended(&mut self, _at_s: f64) {}
    /// Samples were lost; discard anything that assumed continuity.
    fn gap(&mut self) {}
    /// Speech decoded since the last call, appended to `out`; returns its sample
    /// rate. Modes that carry digital voice implement this.
    fn take_audio(&mut self, _out: &mut Vec<f32>) -> Option<u32> {
        None
    }
    /// Set when the session can no longer run; the engine disables the module.
    fn fault(&self) -> Option<String> {
        None
    }
    /// Flush and release. Called once before the session is dropped.
    fn close(&mut self) {}
}

/// Audio ready to be keyed. Producing it does not transmit anything.
#[derive(Debug)]
pub struct Prepared {
    /// The text a receiver is expected to print.
    pub message: String,
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    /// For slotted modes, the period length; audio starts `start_offset_s` into a slot.
    pub slot_s: Option<f64>,
    pub start_offset_s: f64,
    /// Occupied bandwidth above the audio frequency.
    pub bandwidth_hz: f64,
    /// Lowest and highest frequency relative to the dial, when it is not set by
    /// the audio frequency (voice). Negative is below the dial.
    pub occupied_hz: Option<(f64, f64)>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ExchangeSummary {
    pub partner: Option<String>,
    pub partner_grid: Option<String>,
    pub sent_report: Option<String>,
    pub received_report: Option<String>,
    pub complete: bool,
    pub gave_up: bool,
}

/// A two-way protocol exchange. It proposes messages; only the coordinator keys.
pub trait Exchange: Send {
    fn next_message(&self) -> Option<String>;
    /// The proposed message went out.
    fn sent(&mut self);
    /// Returns true if the received message advanced the exchange.
    fn heard(&mut self, message: &str, snr_db: Option<f32>) -> bool;
    fn summary(&self) -> ExchangeSummary;
}

/// Turns live microphone audio into the modem signal of a digital voice mode.
pub trait VoiceModulator: Send {
    /// Rate of the audio returned by `modulate` and `finish`.
    fn sample_rate(&self) -> u32;
    fn modulate(&mut self, speech: &[f32], speech_rate: u32, out: &mut Vec<f32>);
    /// Flushes buffered speech and any end-of-transmission signal.
    fn finish(&mut self, out: &mut Vec<f32>);
}

/// An RGB picture to be sent, three bytes per pixel, row by row.
#[derive(Debug, Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgb: Vec<u8>,
}

pub trait ModeProvider: Send + Sync {
    /// The guided exchange of a contest, for modes with the `exchange`
    /// capability that can send its messages.
    fn contest_exchange(
        &self,
        _contest: &str,
        _call: &str,
        _grid: &str,
        _partner: Option<&str>,
    ) -> Result<Box<dyn Exchange>, ModuleError> {
        Err(ModuleError("This mode cannot send that contest's exchange.".into()))
    }
    /// Modes with the `auto_reply` capability answer by these rules.
    fn assistant(&self) -> Option<Box<dyn crate::operating::Assistant>> {
        None
    }
    /// Modes with the `link` capability open connected sessions.
    fn open_link(
        &self,
        _config: &crate::operating::LinkConfig,
    ) -> Result<Box<dyn crate::operating::Link>, ModuleError> {
        Err(ModuleError("This mode has no connected link.".into()))
    }
    /// Modes with the `net` capability join a chat and file network as `call`.
    fn open_net(&self, _call: &str) -> Result<Box<dyn crate::net::NetDriver>, ModuleError> {
        Err(ModuleError("This mode has no network.".into()))
    }
    /// `partner` answers that station; `None` starts a call of our own.
    fn exchange(&self, _call: &str, _grid: &str, _partner: Option<&str>) -> Option<Box<dyn Exchange>> {
        None
    }
    fn manifest(&self) -> ModuleManifest;
    fn create(&self, config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError>;
    /// Only modules with the `transmit` capability implement this.
    fn prepare(
        &self,
        _message: &str,
        _audio_hz: f64,
        _sample_rate: u32,
        _settings: &std::collections::BTreeMap<String, f64>,
    ) -> Result<Prepared, ModuleError> {
        Err(ModuleError("This mode is receive only.".into()))
    }
    /// A fixed-length protocol whose transmission is longer than the station's
    /// ordinary limit states its own bound here, in seconds.
    fn max_transmit_s(&self) -> Option<f64> {
        None
    }
    /// How much of the start of a slotted transmission may be missing, in seconds, with a fair chance that
    /// it is still decoded. A message sent after its slot began goes out at once without that part.
    fn late_start_s(&self) -> f64 {
        0.0
    }
    /// Modules with the `image_send` capability turn a picture into audio,
    /// scaling it to the size the mode sends.
    fn prepare_image(&self, _picture: &Picture) -> Result<Prepared, ModuleError> {
        Err(ModuleError("This mode does not send pictures.".into()))
    }
    /// Modules with the `digital_voice` capability encode live speech.
    fn voice_modulator(
        &self,
        _settings: &std::collections::BTreeMap<String, f64>,
    ) -> Option<Box<dyn VoiceModulator>> {
        None
    }
    /// For live voice: lowest and highest frequency occupied relative to the dial.
    fn voice_band(&self) -> Option<(f64, f64)> {
        None
    }
    /// Modules with the `voice_clips` capability turn a recording into audio to send.
    fn prepare_clip(&self, _name: &str, _samples: &[f32], _rate: u32) -> Result<Prepared, ModuleError> {
        Err(ModuleError("This mode does not send recordings.".into()))
    }
}

impl ModuleManifest {
    /// Sets the radio mode and default dial frequencies.
    pub fn tuned(mut self, radio_mode: &str, frequencies: &[u64]) -> Self {
        self.radio_mode = radio_mode.into();
        self.frequencies = frequencies.to_vec();
        self
    }

    /// Manifest for a receive-only first-party module with no extra permissions.
    pub fn receive(id: &str, name: &str, family: &str, description: &str, view: ViewKind) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            version: "0.1.0".into(),
            host_api: "^0.1".into(),
            entry_point: "builtin".into(),
            targets: vec!["macos".into(), "linux".into(), "windows".into()],
            dependencies: vec![],
            license: "GPL-3.0-or-later".into(),
            capabilities: vec!["receive".into()],
            permissions: vec![],
            config_version: 1,
            settings: vec![],
            max_cpu_ms_per_block: 20,
            family: family.into(),
            description: description.into(),
            view,
            radio_mode: String::new(),
            frequencies: Vec::new(),
            period_s: None,
            scope_hz: scope_hz(),
        }
    }
}

/// Standard base64, for the pixel data in [`Output::ImageRow`].
pub fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() { A[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// Inverse of [`base64`]; `None` if the text is not valid.
pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut bits, mut n) = (0u32, 0u32);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = (bits << 6 | u32::from(v)) & 0x3fff;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_matches_the_published_examples() {
        for (input, expected) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foobar", "Zm9vYmFy")] {
            assert_eq!(super::base64(input.as_bytes()), expected);
            assert_eq!(super::from_base64(expected).unwrap(), input.as_bytes());
        }
    }
}
