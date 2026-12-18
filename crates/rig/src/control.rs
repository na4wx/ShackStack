//! Changing the radio: frequency and mode (FM repeater settings are in
//! [`crate::repeater`]). Nothing here keys. Each setting is read back where the
//! protocol allows it, and a setting the radio or this program cannot make is an
//! error, never silently skipped.

pub use crate::repeater::{
    check_repeater, set_repeater, support, Repeater, Shift, Support, Tone, CTCSS, DCS_CODES,
};
use crate::{ascii, civ_set, classic, read, send, Port, Protocol};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Usb,
    Lsb,
    Cw,
    Am,
    Fm,
    /// Sideband or FM with audio taken from the data/USB input.
    DataUsb,
    DataLsb,
    DataFm,
}

impl Mode {
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "usb" => Self::Usb,
            "lsb" => Self::Lsb,
            "cw" => Self::Cw,
            "am" => Self::Am,
            "fm" => Self::Fm,
            "data-usb" => Self::DataUsb,
            "data-lsb" => Self::DataLsb,
            "data-fm" => Self::DataFm,
            _ => return None,
        })
    }

    /// Whether a mode as reported by [`read`] satisfies this request.
    pub fn accepts(self, reported: &str) -> bool {
        match self {
            Self::Usb => matches!(reported, "USB" | "PKTUSB"),
            // DIG is the FT-817 family's data-port mode.
            Self::DataUsb => matches!(reported, "USB" | "PKTUSB" | "DIG"),
            Self::Lsb | Self::DataLsb => matches!(reported, "LSB" | "PKTLSB"),
            Self::Cw => matches!(reported, "CW" | "CWR"),
            Self::Am => matches!(reported, "AM" | "AMN"),
            Self::Fm | Self::DataFm => matches!(reported, "FM" | "FMN" | "PKTFM" | "PKT"),
        }
    }
}

pub(crate) fn bcd(value: u64) -> u8 {
    (((value / 10) % 10) << 4) as u8 | (value % 10) as u8
}

/// Sets the mode and then the frequency, each read back. The mode goes first: a Yaesu FT-991A
/// reports the dial 700 Hz higher in data and AM modes than in USB, so changing mode after the
/// frequency left the dial 700 Hz off what was asked for (seen on real hardware).
pub fn tune(
    port: &mut dyn Port,
    protocol: Protocol,
    dial_hz: Option<u64>,
    mode: Option<Mode>,
) -> Result<(), String> {
    if let Some(mode) = mode {
        set_mode(port, protocol, mode)?;
    }
    dial_hz.map_or(Ok(()), |hz| set_frequency(port, protocol, hz))
}

pub fn set_frequency(port: &mut dyn Port, protocol: Protocol, hz: u64) -> Result<(), String> {
    match protocol {
        Protocol::CiV(address) => {
            let mut command = vec![0x05];
            // Least significant pair first.
            command.extend((0..5).map(|i| bcd(hz / 100u64.pow(i))));
            civ_set(port, address, &command)?;
        }
        Protocol::Kenwood | Protocol::KenwoodTs2000 | Protocol::Elecraft => {
            send(port, format!("FA{hz:011};").as_bytes())?
        }
        Protocol::Yaesu => send(port, format!("FA{hz:09};").as_bytes())?,
        Protocol::YaesuClassic => {
            let tens = hz / 10;
            let [a, b, c, d] = [1_000_000, 10_000, 100, 1].map(|unit| bcd(tens / unit));
            classic(port, [a, b, c, d, 0x01])?;
        }
    }
    let now = read(port, protocol)?.dial_hz;
    if now.abs_diff(hz) >= 20 {
        return Err("the radio did not change frequency (out of its range, or not on VFO A?)".into());
    }
    Ok(())
}

pub fn set_mode(port: &mut dyn Port, protocol: Protocol, mode: Mode) -> Result<(), String> {
    use Mode::*;
    let data = matches!(mode, DataUsb | DataLsb | DataFm);
    match protocol {
        Protocol::CiV(address) => {
            let code = match mode {
                Lsb | DataLsb => 0x00,
                Usb | DataUsb => 0x01,
                Am => 0x02,
                Cw => 0x03,
                Fm | DataFm => 0x05,
            };
            civ_set(port, address, &[0x06, code])?;
            // Data mode, with the first filter when on.
            civ_set(port, address, &[0x1A, 0x06, u8::from(data), u8::from(data)])?;
        }
        Protocol::Kenwood | Protocol::KenwoodTs2000 => {
            let code = match mode {
                Lsb | DataLsb => 1,
                Usb | DataUsb => 2,
                Cw => 3,
                Fm | DataFm => 4,
                Am => 5,
            };
            send(port, format!("MD{code};").as_bytes())?;
            // Not every Kenwood has a data switch; one without answers `?;`.
            send(port, if data { b"DA1;" } else { b"DA0;" })?;
            let _ = ascii(port, "DA;", "DA");
            let _ = read(port, protocol);
        }
        Protocol::Elecraft => {
            let command = match mode {
                Lsb => "MD1;",
                Usb => "MD2;",
                Cw => "MD3;",
                Fm => "MD4;",
                Am => "MD5;",
                DataUsb => "MD6;DT0;",
                DataLsb => "MD9;DT0;",
                DataFm => return Err("this radio has no FM data mode".into()),
            };
            send(port, command.as_bytes())?;
        }
        Protocol::Yaesu => {
            let code = match mode {
                Lsb => '1',
                Usb => '2',
                Cw => '3',
                Fm => '4',
                Am => '5',
                DataFm => 'A',
                DataUsb => 'C',
                DataLsb => '8',
            };
            send(port, format!("MD0{code};").as_bytes())?;
        }
        Protocol::YaesuClassic => {
            let code = match mode {
                Lsb => 0x00,
                Usb => 0x01,
                Cw => 0x02,
                Am => 0x04,
                Fm => 0x08,
                DataUsb => 0x0A,
                DataLsb => 0x00,
                DataFm => 0x0C,
            };
            classic(port, [code, 0, 0, 0, 0x07])?;
        }
    }
    let now = read(port, protocol)?.mode;
    if !mode.accepts(&now) {
        return Err(format!("the radio reports mode {now} instead"));
    }
    Ok(())
}
