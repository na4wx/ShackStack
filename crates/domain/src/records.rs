//! Types for recordings, software receivers, QSL confirmations, mail
//! attachments and the band monitor.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BookmarkInfo {
    pub index: u32,
    pub seconds: f64,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct IqFormatInfo {
    /// `ci16`, `cu8` or `cf32`.
    pub id: String,
    /// Disk space one second needs at the open source's sample rate.
    pub bytes_per_second: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct IqRecordingState {
    pub path: String,
    pub seconds: f64,
    pub bytes: f64,
    pub max_seconds: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RecorderStatus {
    /// Seconds of live receive still held in the rolling buffer.
    pub buffer_s: Option<f64>,
    /// A part of the buffer is being replayed while live capture continues.
    pub replaying_buffer: bool,
    /// The open source is a recording that bookmarks can be saved with.
    pub can_bookmark: bool,
    pub bookmarks: Vec<BookmarkInfo>,
    /// Empty unless an IQ source is open.
    pub iq_formats: Vec<IqFormatInfo>,
    pub iq: Option<IqRecordingState>,
    /// IQ recordings made here, newest first.
    pub iq_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SdrReceiverInfo {
    pub id: u32,
    pub offset_hz: f64,
    pub demod: String,
    pub level_dbfs: Option<f32>,
}

#[derive(Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "service", rename_all = "snake_case")]
pub enum ConfirmAccount {
    Lotw { user: String, password: String },
    Eqsl { user: String, password: String },
    Qrz { key: String },
}

/// Never prints a password or key.
impl std::fmt::Debug for ConfirmAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ConfirmAccount(hidden)")
    }
}

/// A logged contact that a downloaded confirmation matches.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ConfirmationMatch {
    #[ts(type = "number")]
    pub id: i64,
    pub call: String,
    pub start_utc: String,
    pub band: String,
    pub mode: String,
    /// ADIF fields applying it would write.
    pub adds: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ConfirmationPreview {
    /// `lotw`, `eqsl` or `qrz`; empty when nothing is loaded.
    pub source: String,
    pub downloading: bool,
    pub error: Option<String>,
    pub matched: Vec<ConfirmationMatch>,
    /// Confirmations for contacts that already carry everything they offer.
    pub already: u32,
    /// Confirmations with no logged contact to match.
    pub unmatched: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AttachmentInfo {
    #[ts(type = "number")]
    pub message_id: u64,
    pub name: String,
    pub bytes: u32,
    pub path: String,
}

/// A station this receiver decoded itself.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct HeardStation {
    pub call: String,
    /// Radio frequency, only when the dial frequency was known.
    #[ts(type = "number | null")]
    pub freq_hz: Option<u64>,
    pub audio_hz: f32,
    pub snr_db: Option<f32>,
    pub mode: String,
    pub age_s: f64,
    pub count: u32,
    /// Decoded from a recording, not off the air now.
    pub replayed: bool,
}

/// A report from somebody else's receiver.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RemoteSpot {
    pub call: String,
    #[ts(type = "number")]
    pub freq_hz: u64,
    pub spotter: String,
    pub comment: String,
    /// Since it reached this station.
    pub age_s: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BandReport {
    pub local: Vec<HeardStation>,
    pub remote: Vec<RemoteSpot>,
    /// The DX cluster the remote reports come from, while connected.
    pub cluster: Option<String>,
}
