//! Amateur band edges (name, low Hz, high Hz). These are broad allocation
//! edges used to catch mistakes. They are not licence privileges, which vary
//! by country and class and must be checked by the operator.

pub const BANDS: &[(&str, u64, u64)] = &[
    ("160m", 1_800_000, 2_000_000),
    ("80m", 3_500_000, 4_000_000),
    ("60m", 5_060_000, 5_450_000),
    ("40m", 7_000_000, 7_300_000),
    ("30m", 10_100_000, 10_150_000),
    ("20m", 14_000_000, 14_350_000),
    ("17m", 18_068_000, 18_168_000),
    ("15m", 21_000_000, 21_450_000),
    ("12m", 24_890_000, 24_990_000),
    ("10m", 28_000_000, 29_700_000),
    ("6m", 50_000_000, 54_000_000),
    ("2m", 144_000_000, 148_000_000),
    ("70cm", 420_000_000, 450_000_000),
];

pub fn band_of(hz: u64) -> Option<&'static str> {
    BANDS.iter().find(|b| (b.1..=b.2).contains(&hz)).map(|b| b.0)
}
