//! FM repeater settings: shift, offset, CTCSS and DCS. Written from the makers'
//! command formats as remembered; none is checked on a radio. Nothing here keys.
//! What a radio family cannot do is refused before anything is written.

use crate::control::bcd;
use crate::{ascii, civ_set, classic, send, Port, Protocol};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shift {
    Simplex,
    Plus,
    Minus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Off,
    /// CTCSS sent on transmit.
    Encode,
    /// CTCSS sent, and required to open the squelch.
    Squelch,
    /// DCS sent on transmit.
    DcsEncode,
    /// DCS sent, and required to open the squelch.
    DcsSquelch,
}

impl Tone {
    fn ctcss(self) -> bool {
        matches!(self, Tone::Encode | Tone::Squelch)
    }

    fn dcs(self) -> bool {
        matches!(self, Tone::DcsEncode | Tone::DcsSquelch)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repeater {
    pub shift: Shift,
    pub offset_hz: u32,
    pub tone: Tone,
    /// CTCSS frequency in tenths of a hertz.
    pub tone_dhz: u16,
    /// DCS code as printed, so 023 is 23.
    pub dcs_code: u16,
}

/// The standard CTCSS tones in tenths of a hertz, in Yaesu's numbering.
pub const CTCSS: [u16; 50] = [
    670, 693, 719, 744, 770, 797, 825, 854, 885, 915, 948, 974, 1000, 1035, 1072, 1109, 1148, 1188, 1230,
    1273, 1318, 1365, 1413, 1462, 1514, 1567, 1598, 1622, 1655, 1679, 1713, 1738, 1773, 1799, 1835, 1862,
    1899, 1928, 1966, 1995, 2035, 2065, 2107, 2181, 2257, 2291, 2336, 2418, 2503, 2541,
];

/// TS-480/590 tone numbers 00 to 41.
const KENWOOD: [u16; 42] = [
    670, 693, 719, 744, 770, 797, 825, 854, 885, 915, 948, 974, 1000, 1035, 1072, 1109, 1148, 1188, 1230,
    1273, 1318, 1365, 1413, 1462, 1514, 1567, 1622, 1679, 1738, 1799, 1862, 1928, 2035, 2065, 2107, 2181,
    2257, 2291, 2336, 2418, 2503, 2541,
];

/// TS-2000 tone numbers 01 to 38.
const TS2000: [u16; 38] = [
    670, 719, 744, 770, 797, 825, 854, 885, 915, 948, 974, 1000, 1035, 1072, 1109, 1148, 1188, 1230, 1273,
    1318, 1365, 1413, 1462, 1514, 1567, 1622, 1679, 1738, 1799, 1862, 1928, 2035, 2107, 2181, 2257, 2336,
    2418, 2503,
];

/// The 104 standard DCS codes, in Kenwood's and Yaesu's numbering.
pub const DCS_CODES: [u16; 104] = [
    23, 25, 26, 31, 32, 36, 43, 47, 51, 53, 54, 65, 71, 72, 73, 74, 114, 115, 116, 122, 125, 131, 132, 134,
    143, 145, 152, 155, 156, 162, 165, 172, 174, 205, 212, 223, 225, 226, 243, 244, 245, 246, 251, 252, 255,
    261, 263, 265, 266, 271, 274, 306, 311, 315, 325, 331, 332, 343, 346, 351, 356, 364, 365, 371, 411, 412,
    413, 423, 431, 432, 445, 446, 452, 454, 455, 462, 464, 465, 466, 503, 506, 516, 523, 526, 532, 546, 565,
    606, 612, 624, 627, 631, 632, 654, 662, 664, 703, 712, 723, 731, 732, 734, 743, 754,
];

/// What this program can set on a radio family.
#[derive(Debug, Clone, Copy)]
pub struct Support {
    pub shift: bool,
    /// The offset size has to be set in the radio's menu.
    pub offset_on_radio: bool,
    /// CTCSS tones the radio has.
    pub tones: &'static [u16],
    /// DCS on transmit and receive.
    pub dcs: bool,
    /// DCS on transmit only.
    pub dcs_encode: bool,
}

/// `None` when there is no command to set anything.
pub fn support(protocol: Protocol) -> Option<Support> {
    let all = Support { shift: true, offset_on_radio: false, tones: &CTCSS, dcs: true, dcs_encode: true };
    Some(match protocol {
        // Of the listed Icoms the IC-7100, 705 and 9700 have DTCS; only the
        // last two have the combined tone command that can send it alone.
        Protocol::CiV(address) => {
            Support { dcs: matches!(address, 0x88 | 0xA4 | 0xA2), dcs_encode: has_tone_type(address), ..all }
        }
        Protocol::Yaesu => Support { offset_on_radio: true, ..all },
        Protocol::YaesuClassic => all,
        Protocol::Kenwood => Support { shift: false, tones: &KENWOOD, dcs: false, dcs_encode: false, ..all },
        Protocol::KenwoodTs2000 => Support { tones: &TS2000, dcs_encode: false, ..all },
        Protocol::Elecraft => return None,
    })
}

/// The IC-705 and 9700 combined tone setting, `16 5D`: 00 off, 06 DTCS sent
/// only. Unverified on a radio.
fn has_tone_type(address: u8) -> bool {
    matches!(address, 0xA4 | 0xA2)
}

/// Why these settings cannot be made, without writing anything.
pub fn check_repeater(protocol: Protocol, r: &Repeater) -> Result<(), String> {
    let can = support(protocol)
        .ok_or("this radio has no command for repeater settings; set shift and tone on the radio")?;
    if r.shift != Shift::Simplex && !can.shift {
        return Err("this radio has no command for repeater shift; set the shift on the radio".into());
    }
    if r.tone.ctcss() && !can.tones.contains(&r.tone_dhz) {
        return Err("that is not a CTCSS tone this radio has".into());
    }
    if r.tone.dcs() {
        if !can.dcs || (r.tone == Tone::DcsEncode && !can.dcs_encode) {
            return Err("that DCS setting cannot be made on this radio".into());
        }
        if !DCS_CODES.contains(&r.dcs_code) {
            return Err("that is not a standard DCS code".into());
        }
    }
    Ok(())
}

fn index(list: &[u16], value: u16) -> usize {
    list.iter().position(|&v| v == value).unwrap_or(0)
}

/// Sends a Kenwood setting and reads it back.
fn confirmed(port: &mut dyn Port, command: &str, value: &str) -> Result<(), String> {
    send(port, format!("{command}{value};").as_bytes())?;
    if ascii(port, &format!("{command};"), command)? != value {
        return Err(format!("the radio did not accept {command}{value} (is it in FM?)"));
    }
    Ok(())
}

/// Returns a note for anything that has to be set on the radio itself.
pub fn set_repeater(
    port: &mut dyn Port,
    protocol: Protocol,
    r: &Repeater,
) -> Result<Option<&'static str>, String> {
    check_repeater(protocol, r)?;
    let shifted = r.shift != Shift::Simplex;
    match protocol {
        Protocol::CiV(address) => {
            let duplex = match r.shift {
                Shift::Simplex => 0x10,
                Shift::Minus => 0x11,
                Shift::Plus => 0x12,
            };
            civ_set(port, address, &[0x0F, duplex])?;
            if shifted {
                // Units of 100 Hz, least significant pair first.
                let units = u64::from(r.offset_hz / 100);
                civ_set(port, address, &[0x0D, bcd(units), bcd(units / 100), bcd(units / 10_000)])?;
            }
            if r.tone.ctcss() {
                let t = u64::from(r.tone_dhz);
                let which = u8::from(r.tone == Tone::Squelch);
                civ_set(port, address, &[0x1B, which, 0x00, bcd(t / 100), bcd(t)])?;
            }
            if has_tone_type(address) {
                // So that an earlier send-only setting does not stay on.
                civ_set(port, address, &[0x16, 0x5D, 0x00])?;
            }
            let has_dtcs = support(protocol).is_some_and(|s| s.dcs);
            if has_dtcs && !r.tone.dcs() {
                civ_set(port, address, &[0x16, 0x4B, 0])?;
            }
            civ_set(port, address, &[0x16, 0x42, u8::from(r.tone == Tone::Encode)])?;
            civ_set(port, address, &[0x16, 0x43, u8::from(r.tone == Tone::Squelch)])?;
            if r.tone.dcs() {
                let code = u64::from(r.dcs_code);
                // Normal polarity both ways.
                civ_set(port, address, &[0x1B, 0x02, 0x00, bcd(code / 100), bcd(code)])?;
                if r.tone == Tone::DcsEncode {
                    civ_set(port, address, &[0x16, 0x5D, 0x06])?;
                } else {
                    civ_set(port, address, &[0x16, 0x4B, 1])?;
                }
            }
            Ok(None)
        }
        Protocol::Yaesu => {
            let shift = match r.shift {
                Shift::Simplex => '0',
                Shift::Plus => '1',
                Shift::Minus => '2',
            };
            send(port, format!("OS0{shift};").as_bytes())?;
            if r.tone.ctcss() {
                send(port, format!("CN00{:03};", index(&CTCSS, r.tone_dhz)).as_bytes())?;
            }
            if r.tone.dcs() {
                send(port, format!("CN01{:03};", index(&DCS_CODES, r.dcs_code)).as_bytes())?;
            }
            let tone = match r.tone {
                Tone::Off => '0',
                Tone::Squelch => '1',
                Tone::Encode => '2',
                Tone::DcsSquelch => '3',
                Tone::DcsEncode => '4',
            };
            send(port, format!("CT0{tone};").as_bytes())?;
            if ascii(port, "CT0;", "CT0")? != tone.to_string() {
                return Err("the radio did not accept the tone setting (is it in FM?)".into());
            }
            Ok(shifted.then_some("Set the offset size in the radio's menu."))
        }
        Protocol::YaesuClassic => {
            let shift = match r.shift {
                Shift::Minus => 0x09,
                Shift::Plus => 0x49,
                Shift::Simplex => 0x89,
            };
            classic(port, [shift, 0, 0, 0, 0x09])?;
            if shifted {
                let tens = u64::from(r.offset_hz / 10);
                let [a, b, c, d] = [1_000_000, 10_000, 100, 1].map(|unit| bcd(tens / unit));
                classic(port, [a, b, c, d, 0xF9])?;
            }
            // The transmit value, then the receive value.
            let pair = |v: u16| [bcd(u64::from(v) / 100), bcd(u64::from(v))];
            if r.tone.ctcss() {
                let [a, b] = pair(r.tone_dhz);
                classic(port, [a, b, a, b, 0x0B])?;
            }
            if r.tone.dcs() {
                let [a, b] = pair(r.dcs_code);
                classic(port, [a, b, a, b, 0x0C])?;
            }
            let tone = match r.tone {
                Tone::Off => 0x8A,
                Tone::Encode => 0x4A,
                Tone::Squelch => 0x2A,
                Tone::DcsSquelch => 0x0A,
                Tone::DcsEncode => 0x0C,
            };
            classic(port, [tone, 0, 0, 0, 0x0A])?;
            Ok(None)
        }
        Protocol::Kenwood | Protocol::KenwoodTs2000 => {
            let ts2000 = protocol == Protocol::KenwoodTs2000;
            if ts2000 {
                let shift = match r.shift {
                    Shift::Simplex => "0",
                    Shift::Plus => "1",
                    Shift::Minus => "2",
                };
                confirmed(port, "OS", shift)?;
                if shifted {
                    confirmed(port, "OF", &format!("{:09}", r.offset_hz))?;
                }
            }
            // Everything off first, so no earlier setting stays on beside the new one.
            confirmed(port, "TO", "0")?;
            confirmed(port, "CT", "0")?;
            if ts2000 {
                confirmed(port, "DQ", "0")?;
            }
            let number = if ts2000 { index(&TS2000, r.tone_dhz) + 1 } else { index(&KENWOOD, r.tone_dhz) };
            match r.tone {
                Tone::Off => {}
                Tone::Encode => {
                    confirmed(port, "TN", &format!("{number:02}"))?;
                    confirmed(port, "TO", "1")?;
                }
                Tone::Squelch => {
                    confirmed(port, "CN", &format!("{number:02}"))?;
                    confirmed(port, "CT", "1")?;
                }
                Tone::DcsEncode | Tone::DcsSquelch => {
                    confirmed(port, "QC", &format!("{:03}", index(&DCS_CODES, r.dcs_code)))?;
                    confirmed(port, "DQ", "1")?;
                }
            }
            Ok((!ts2000).then_some("This radio's shift is not set from here; only the tone was."))
        }
        // Refused by `check_repeater`.
        Protocol::Elecraft => Ok(None),
    }
}
