//! The optional local assistant. It reads the installed documents and log
//! totals and writes text. It has no command that operates anything.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(default)]
pub struct LocalAiSettings {
    /// Off until the operator turns it on.
    pub enabled: bool,
    /// The operator's Ollama server, on this machine (`127.0.0.1:11434`) or its network.
    pub address: String,
    pub model: String,
}

impl Default for LocalAiSettings {
    fn default() -> Self {
        Self { enabled: false, address: "127.0.0.1:11434".into(), model: String::new() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum LocalAiRequest {
    Status,
    Configure {
        settings: LocalAiSettings,
    },
    /// Searches the installed documents. Contacts nothing.
    Search {
        query: String,
    },
    /// Asks the model about the installed documents.
    Ask {
        question: String,
    },
    /// Totals of one logbook, put into words by the model.
    SummariseLog {
        practice: bool,
    },
    /// Asks the Ollama server which models it has.
    ListModels,
    Cancel,
}

/// A passage of an installed document.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Citation {
    pub document: String,
    pub heading: String,
    pub excerpt: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LocalAiStatus {
    pub settings: LocalAiSettings,
    pub busy: bool,
    pub question: String,
    /// The model's words. They are shown as text and nothing acts on them.
    pub answer: String,
    /// The passages given to the model, or found by a search.
    pub citations: Vec<Citation>,
    /// The log totals given to the model, so they can be checked against it.
    pub log_totals: String,
    pub models: Vec<String>,
    pub error: Option<String>,
}
