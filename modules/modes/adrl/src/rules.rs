//! United States amateur rules this software enforces (47 CFR Part 97, read
//! December 2026). The control operator stays responsible; this only refuses
//! what is plainly not allowed. Other countries are not covered.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum License {
    Novice,
    Technician,
    General,
    Advanced,
    Extra,
}

impl License {
    pub fn parse(text: &str) -> Option<License> {
        match text.to_ascii_lowercase().as_str() {
            "novice" => Some(License::Novice),
            "technician" => Some(License::Technician),
            "general" => Some(License::General),
            "advanced" => Some(License::Advanced),
            "extra" => Some(License::Extra),
            _ => None,
        }
    }
}

/// How long the operator may be silent before a station outside the automatic
/// control segments stops transmitting on its own.
pub const ATTENDANCE_S: f64 = 30.0 * 60.0;

/// Data segments for Extra class (97.305(c)), in hertz. 60 m is left out: it
/// has channel rules of its own that are not implemented.
const EXTRA: [(u64, u64); 13] = [
    (1_800_000, 2_000_000),
    (3_500_000, 3_600_000),
    (7_000_000, 7_125_000),
    (10_100_000, 10_150_000),
    (14_000_000, 14_150_000),
    (18_068_000, 18_110_000),
    (21_000_000, 21_200_000),
    (24_890_000, 24_930_000),
    (28_000_000, 28_300_000),
    (50_100_000, 54_000_000),
    (144_100_000, 148_000_000),
    (222_000_000, 225_000_000),
    (420_000_000, 450_000_000),
];

/// 97.221(b): where a data station may run under automatic control. Above
/// 50 MHz it may run anywhere data is allowed.
const AUTOMATIC: [(u64, u64); 9] = [
    (3_585_000, 3_600_000),
    (7_100_000, 7_105_000),
    (10_140_000, 10_150_000),
    (14_095_000, 14_099_500),
    (14_100_500, 14_112_000),
    (18_105_000, 18_110_000),
    (21_090_000, 21_100_000),
    (24_925_000, 24_930_000),
    (28_120_000, 28_189_000),
];

/// Data segments open to `license` (97.301, 97.307(f)(9)).
fn segments(license: License) -> Vec<(u64, u64)> {
    let mut all = EXTRA.to_vec();
    match license {
        License::Extra => {}
        License::General | License::Advanced => {
            for segment in &mut all {
                match segment.0 {
                    3_500_000 => segment.0 = 3_525_000,
                    7_000_000 => segment.0 = 7_025_000,
                    14_000_000 => segment.0 = 14_025_000,
                    21_000_000 => segment.0 = 21_025_000,
                    _ => {}
                }
            }
        }
        // Their lower HF privileges are CW only.
        License::Technician => all.retain(|s| s.0 >= 28_000_000),
        License::Novice => all.retain(|s| s.0 == 28_000_000 || s.0 == 222_000_000),
    }
    all
}

/// The radio frequencies a transmission occupies.
pub fn occupied(dial_hz: u64, fm: bool, lower_sideband: bool, audio_high_hz: f64) -> (u64, u64) {
    let high = audio_high_hz.ceil() as u64;
    if fm {
        // Carson's rule with the widest deviation these radios use.
        (dial_hz.saturating_sub(5_000 + high), dial_hz + 5_000 + high)
    } else if lower_sideband {
        (dial_hz.saturating_sub(high), dial_hz.saturating_sub(200))
    } else {
        (dial_hz + 200, dial_hz + high)
    }
}

/// The widest data emission allowed at a frequency (97.307(f)(3) to (7)). FM
/// therefore cannot be used for data below 50 MHz.
fn widest(low_hz: u64) -> u64 {
    match low_hz {
        0..50_000_000 => 2_800,
        50_000_000..222_000_000 => 20_000,
        _ => 100_000,
    }
}

/// Whether this license may send data there.
pub fn check(license: License, low_hz: u64, high_hz: u64) -> Result<(), String> {
    if high_hz - low_hz > widest(low_hz) {
        return Err(format!(
            "The signal would be {:.1} kHz wide, and data may be at most {:.1} kHz here. Use data USB.",
            (high_hz - low_hz) as f64 / 1e3,
            widest(low_hz) as f64 / 1e3
        ));
    }
    if segments(license).iter().any(|&(a, b)| low_hz >= a && high_hz <= b) {
        Ok(())
    } else {
        Err(format!(
            "{:.3} to {:.3} MHz is not a data segment your license class may use. Move the radio.",
            low_hz as f64 / 1e6,
            high_hz as f64 / 1e6
        ))
    }
}

/// Whether a station there may transmit with nobody at the controls.
pub fn automatic_allowed(low_hz: u64, high_hz: u64) -> bool {
    low_hz >= 50_000_000 || AUTOMATIC.iter().any(|&(a, b)| low_hz >= a && high_hz <= b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(license: License, dial: u64, fm: bool) -> bool {
        let (low, high) = occupied(dial, fm, false, 2800.0);
        check(license, low, high).is_ok()
    }

    #[test]
    fn segments_follow_the_license_and_band_edges() {
        assert!(ok(License::Extra, 7_000_000, false));
        assert!(!ok(License::General, 7_000_000, false));
        assert!(ok(License::General, 7_101_000, false));
        assert!(!ok(License::Extra, 7_123_000, false), "upper sideband would cross 7.125");
        assert!(!ok(License::Extra, 7_200_000, false), "phone segment");
        assert!(!ok(License::Technician, 7_101_000, false));
        assert!(ok(License::Technician, 28_120_000, false));
        assert!(ok(License::Technician, 146_520_000, true));
        assert!(!ok(License::Technician, 144_000_000, true), "CW only below 144.1");
        assert!(!ok(License::Extra, 5_357_000, false));
        assert!(!ok(License::Extra, 28_150_000, true), "FM is too wide for data on 10 m");
        assert!(ok(License::Extra, 50_620_000, true) && ok(License::Extra, 440_500_000, true));
        assert!(automatic_allowed(7_101_200, 7_103_800));
        assert!(!automatic_allowed(7_070_000, 7_072_800));
        assert!(automatic_allowed(146_500_000, 146_540_000));
    }
}
