//! Meters and the power setting, on radios whose commands for them are confirmed: current Yaesu
//! (FT-991A CAT Operation Reference Manual: `SM`, `RM`, `PC`). Meter values are the radio's own
//! 0-255 readings; the manual gives no conversion to S units, watts or SWR, so none is made.

use crate::{ascii, ascii_resync, send, Port, Protocol};

/// The least and most the power command takes. The radio may allow less on some bands.
pub const POWER_RANGE_W: (u16, u16) = (5, 100);

pub fn supported(protocol: Protocol) -> bool {
    protocol == Protocol::Yaesu
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Meter {
    Signal,
    Alc,
    Power,
    Swr,
}

fn level(text: &str) -> Result<u8, String> {
    text.parse().map_err(|_| format!("unexpected meter reading {text:?}"))
}

pub fn read_meter(port: &mut dyn Port, protocol: Protocol, meter: Meter) -> Result<u8, String> {
    if !supported(protocol) {
        return Err("this radio's meters cannot be read".into());
    }
    let number = match meter {
        Meter::Signal => return level(&ascii_resync(port, "SM0;", "SM0", 3)?),
        Meter::Alc => 4,
        Meter::Power => 5,
        Meter::Swr => 6,
    };
    let prefix = format!("RM{number}");
    let reply = ascii(port, &format!("{prefix};"), &prefix)?;
    // Three digits on the FT-991A; later radios append three more.
    match reply.len() {
        3 | 6 => level(reply.get(..3).unwrap_or_default()),
        _ => Err(format!("unexpected meter reading {reply:?}")),
    }
}

pub fn read_power(port: &mut dyn Port, protocol: Protocol) -> Result<u16, String> {
    if !supported(protocol) {
        return Err("this radio's power cannot be read".into());
    }
    let reply = ascii_resync(port, "PC;", "PC", 3)?;
    reply.parse().map_err(|_| format!("unexpected power setting {reply:?}"))
}

/// Sets the transmit power and reads it back. This does not key the radio.
pub fn set_power(port: &mut dyn Port, protocol: Protocol, watts: u16) -> Result<(), String> {
    let (least, most) = POWER_RANGE_W;
    if !supported(protocol) || !(least..=most).contains(&watts) {
        return Err(format!("Power from {least} to {most} W can be set on current Yaesu radios."));
    }
    send(port, format!("PC{watts:03};").as_bytes())?;
    match read_power(port, protocol)? {
        set if set == watts => Ok(()),
        set => Err(format!("The radio set {set} W, not {watts} W.")),
    }
}
