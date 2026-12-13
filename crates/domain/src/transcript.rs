//! Voice to text: a machine's guess at what was said, run on this computer with a
//! model the operator downloads. It is never treated as a decode.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SpeechModel {
    pub id: String,
    pub label: String,
    #[ts(type = "number")]
    pub bytes: u64,
    pub installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ModelDownload {
    pub id: String,
    #[ts(type = "number")]
    pub done: u64,
    #[ts(type = "number")]
    pub total: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TranscriptLine {
    #[ts(type = "number")]
    pub seq: u64,
    /// UTC `HH:MM:SS` when the speech ended.
    pub time: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Transcription {
    pub enabled: bool,
    /// The model in use, or empty.
    pub model: String,
    pub models: Vec<SpeechModel>,
    pub download: Option<ModelDownload>,
    /// Why the last download or recognition failed.
    pub error: Option<String>,
    /// Speech is being recognised now.
    pub working: bool,
    /// Oldest first.
    pub lines: Vec<TranscriptLine>,
}
