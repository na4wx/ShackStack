//! The operator's saved frequencies: simplex channels and repeaters.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SavedFrequency {
    /// Zero for one not saved yet.
    #[ts(type = "number")]
    pub id: u64,
    pub name: String,
    /// What is received, and the dial.
    #[ts(type = "number")]
    pub rx_hz: u64,
    /// `usb`, `lsb`, `am` or `fm`.
    pub mode: String,
    /// What is transmitted when it differs (a repeater's input); `None` is simplex.
    #[ts(type = "number | null")]
    pub tx_hz: Option<u64>,
    /// `off`, `encode`, `squelch`, `dcs-encode` or `dcs-squelch`.
    pub tone: String,
    /// CTCSS tone in tenths of a hertz.
    pub tone_dhz: u16,
    /// DCS code as printed (023 is 23).
    pub dcs_code: u16,
    pub notes: String,
}
