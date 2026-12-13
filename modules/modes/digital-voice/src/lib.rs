//! Digital voice: FreeDV (codec2) for sideband radios and M17 for FM radios'
//! data ports. Modules only turn audio into audio; nothing here keys a radio.

mod audio;
mod ffi;
mod freedv;
mod m17;

pub use freedv::{FreeDvProvider, Sideband, Submode};
pub use m17::M17Provider;

use shackstack_domain::module::ModeProvider;
use std::collections::BTreeMap;

/// Settings key under which the host passes the operator's callsign to
/// `voice_modulator`, packed as M17's base-40 number (exact in an `f64`).
/// It is not an operator control, so no manifest lists it.
pub const OPERATOR_CALLSIGN: &str = "operator_callsign";

const ALPHABET: &[u8; 40] = b" ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-/.";

/// Packs a callsign of up to nine characters, first character least significant.
pub fn callsign_value(call: &str) -> Option<u64> {
    let call = call.trim().to_ascii_uppercase();
    if call.is_empty() || call.len() > 9 {
        return None;
    }
    call.bytes().rev().try_fold(0u64, |value, c| {
        ALPHABET.iter().position(|&a| a == c).map(|digit| value * 40 + digit as u64)
    })
}

fn callsign_from_settings(settings: &BTreeMap<String, f64>) -> Option<String> {
    let value = *settings.get(OPERATOR_CALLSIGN)?;
    if !(value >= 1.0 && value < 40f64.powi(9) && value.fract() == 0.0) {
        return None;
    }
    let mut value = value as u64;
    let mut call = String::new();
    while value > 0 {
        call.push(ALPHABET[(value % 40) as usize] as char);
        value /= 40;
    }
    Some(call)
}

/// Every digital voice module in this crate.
pub fn providers() -> Vec<Box<dyn ModeProvider>> {
    let mut providers: Vec<Box<dyn ModeProvider>> = Vec::new();
    for mode in Submode::ALL {
        for sideband in [Sideband::Usb, Sideband::Lsb] {
            providers.push(Box::new(FreeDvProvider(mode, sideband)));
        }
    }
    providers.push(Box::new(M17Provider));
    providers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libm17_crc_matches_its_published_vectors() {
        for (input, expected) in [("", 0xFFFFu16), ("A", 0x206E), ("123456789", 0x772B)] {
            // SAFETY: reads exactly the bytes given.
            let crc = unsafe { ffi::CRC_M17(input.as_ptr(), input.len() as u16) };
            assert_eq!(crc, expected, "{input:?}");
        }
    }

    #[test]
    fn callsigns_survive_the_settings_map_and_match_libm17() {
        for call in ["N0CALL", "N0CALL-9", "N0CALL/P", "ABCDEFGHI", "999999999"] {
            let value = callsign_value(call).unwrap();
            let settings = BTreeMap::from([(OPERATOR_CALLSIGN.to_string(), value as f64)]);
            assert_eq!(callsign_from_settings(&settings).as_deref(), Some(call));
            // Against the vendored decoder, the reference for this packing.
            assert_eq!(m17::callsign_text(&value.to_be_bytes()[2..]), call);
        }
        assert_eq!(callsign_value(""), None);
        assert_eq!(callsign_value("TOOLONGCALL"), None);
        assert_eq!(callsign_value("N0_CALL"), None);
        assert_eq!(callsign_from_settings(&BTreeMap::new()), None);
    }
}
