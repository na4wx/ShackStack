//! Station accessories: antennas, antenna switch, tuner, amplifier and battery,
//! and the interlock they place on transmit. Readings that could not be had are
//! `None` and are shown as unavailable.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// One antenna of a station profile.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(default)]
pub struct Antenna {
    pub label: String,
    /// Bands the antenna may be transmitted on, such as `20m`; empty for any.
    pub bands: Vec<String>,
    /// The radio's own antenna socket (1 or 2), or 0 if the radio is not asked.
    pub radio_port: u8,
    /// Position on the external switch (1 to 8), or 0 if it is not on one.
    pub switch_position: u8,
    /// Shared, and other equipment has it now: transmit is inhibited.
    pub in_use_elsewhere: bool,
}

/// Stored per station profile.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(default)]
pub struct AccessoryConfig {
    pub antennas: Vec<Antenna>,
    /// Index of the antenna the operator says is in use.
    pub selected: Option<u8>,
    /// `host:port` of the `rigctld` that drives the antenna switch.
    pub switch_address: String,
    /// `host:port` of the operator's `ampctld`.
    pub amplifier_address: String,
    /// Warn when the computer's battery is this low; 0 for no watching.
    pub battery_warn_percent: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum AccessoryRequest {
    Status,
    /// Asks the connected radio for its antenna and tuner from now on.
    ReadRadio,
    Configure {
        config: AccessoryConfig,
    },
    /// Switches to an antenna (radio socket and external switch) and disarms.
    SelectAntenna {
        index: u8,
    },
    /// The radio's own tuner in or out of line. This never starts a tune.
    SetTuner {
        on: bool,
    },
    ConnectSwitch,
    DisconnectSwitch,
    ConnectAmplifier,
    DisconnectAmplifier,
    SetAmplifier {
        operate: bool,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AmplifierStatus {
    /// `off`, `on`, `standby` or `operate`.
    pub power: Option<String>,
    pub swr: Option<f32>,
    pub forward_w: Option<f32>,
    pub reflected_w: Option<f32>,
    /// The amplifier's own fault text; empty when it reports none.
    pub fault: Option<String>,
    /// Why there are no current readings.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SwitchStatus {
    pub position: Option<u8>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct BatteryStatus {
    pub percent: Option<u8>,
    /// Running from the battery rather than external power.
    pub on_battery: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AccessoryStatus {
    pub config: AccessoryConfig,
    pub radio_connected: bool,
    /// Antenna sockets this radio can be switched between; 0 if none.
    pub radio_antennas: u8,
    pub radio_antenna: Option<u8>,
    /// Whether this radio's tuner can be switched from here.
    pub radio_has_tuner: bool,
    pub tuner_on: Option<bool>,
    /// `None` until connected.
    pub switch: Option<SwitchStatus>,
    pub amplifier: Option<AmplifierStatus>,
    pub battery: Option<BatteryStatus>,
    /// Why transmit is inhibited by the accessories, if it is.
    pub interlock: Option<String>,
    /// Outcome of the last thing asked of an accessory.
    pub message: Option<String>,
}
