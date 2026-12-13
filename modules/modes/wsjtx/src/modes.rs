//! The mode table: timing and tone layout follow WSJT-X.

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// Submode 0, 1, 2 for A, B, C (tone spacing doubles each step).
    Jt65(u32),
    Jt9,
    /// Submode 0..=6 for A..=G.
    Jt4(u32),
    Q65 {
        period: u32,
        submode: u32,
    },
    Fst4 {
        period: u32,
    },
    Fst4w {
        period: u32,
    },
    Msk144,
    Wspr,
}

impl Kind {
    pub fn period_s(self) -> u32 {
        match self {
            Self::Jt65(_) | Self::Jt9 | Self::Jt4(_) => 60,
            Self::Q65 { period, .. } | Self::Fst4 { period } | Self::Fst4w { period } => period,
            Self::Msk144 => 15,
            Self::Wspr => 120,
        }
    }

    /// Seconds per symbol (JT65 and JT4 are defined at 11025 Hz).
    pub fn symbol_s(self) -> f64 {
        let samples = |n: u32| f64::from(n) / 12_000.0;
        match self {
            Self::Jt65(_) => 4096.0 / 11_025.0,
            Self::Jt9 => samples(6912),
            Self::Jt4(_) => 2520.0 / 11_025.0,
            Self::Wspr => samples(8192),
            Self::Msk144 => samples(6),
            Self::Q65 { period, .. } => samples(match period {
                15 => 1800,
                30 => 3600,
                60 => 7200,
                120 => 16_000,
                _ => 41_472,
            }),
            Self::Fst4 { period } | Self::Fst4w { period } => samples(match period {
                15 => 720,
                30 => 1680,
                60 => 3888,
                120 => 8200,
                300 => 21_504,
                900 => 66_560,
                _ => 134_400,
            }),
        }
    }

    pub fn symbols(self) -> usize {
        match self {
            Self::Jt65(_) => 126,
            Self::Jt4(_) => 206,
            Self::Jt9 | Self::Q65 { .. } => 85,
            Self::Fst4 { .. } | Self::Fst4w { .. } => 160,
            Self::Msk144 => 144,
            Self::Wspr => 162,
        }
    }

    /// Hz between adjacent tone numbers.
    pub fn spacing_hz(self) -> f64 {
        match self {
            Self::Jt65(sub) => 11_025.0 / 4096.0 * f64::from(1 << sub),
            Self::Q65 { submode, .. } => f64::from(1 << submode) / self.symbol_s(),
            Self::Jt4(sub) => f64::from(JT4_SPACING[sub as usize]) / self.symbol_s(),
            Self::Msk144 => 1000.0,
            _ => 1.0 / self.symbol_s(),
        }
    }

    /// Highest tone number sent.
    pub fn top_tone(self) -> u32 {
        match self {
            Self::Jt65(_) => 65,
            Self::Jt9 => 8,
            Self::Q65 { .. } => 64,
            Self::Fst4 { .. } | Self::Fst4w { .. } | Self::Jt4(_) => 3,
            Self::Msk144 => 1,
            Self::Wspr => 3,
        }
    }

    /// Seconds into the period at which a transmission starts.
    pub fn start_s(self) -> f64 {
        match self {
            Self::Msk144 => 0.0,
            Self::Q65 { period, .. } | Self::Fst4 { period } if period <= 30 => 0.5,
            _ => 1.0,
        }
    }

    /// How long one transmission lasts.
    pub fn signal_s(self) -> f64 {
        match self {
            // Frames repeat for the whole period.
            Self::Msk144 => 14.5,
            _ => self.symbols() as f64 * self.symbol_s(),
        }
    }

    /// Seconds into the period by which a transmission has been heard out, with
    /// room for a late one (more on the long periods, which carry EME). A live
    /// session decodes then, so that a reply can make the next period.
    pub fn decode_after_s(self) -> f64 {
        let late = if self.period_s() >= 60 { 3.0 } else { 1.0 };
        (self.start_s() + self.signal_s() + late).min(f64::from(self.period_s()))
    }

    /// Whether the station may send it: no transmission may exceed 300 s.
    pub fn transmits(self) -> bool {
        self.signal_s() <= CEILING_S
    }
}

/// The hard limit on any one transmission.
pub const CEILING_S: f64 = 300.0;

/// JT4 submodes A..=G: tone spacing in multiples of the symbol rate.
const JT4_SPACING: [u32; 7] = [1, 2, 4, 9, 18, 36, 72];

pub struct Mode {
    pub id: &'static str,
    pub name: &'static str,
    pub family: &'static str,
    pub kind: Kind,
    pub dials: &'static [u64],
}

const JT65: &[u64] = &[3_570_000, 7_076_000, 10_138_000, 14_076_000, 18_102_000, 21_076_000, 28_076_000];
const JT9: &[u64] = &[3_572_000, 7_078_000, 10_140_000, 14_078_000, 18_104_000, 21_078_000, 28_078_000];
const Q65: &[u64] = &[50_275_000, 144_116_000, 432_065_000, 1_296_065_000];
const JT4: &[u64] = &[2_304_065_000, 3_400_065_000, 5_760_065_000, 10_368_200_000, 24_048_200_000];
const FST4: &[u64] = &[136_000, 474_200, 1_836_800];
const FST4W: &[u64] = &[136_000, 474_200, 1_836_800];
const MSK144: &[u64] = &[50_280_000, 144_360_000];
const WSPR: &[u64] =
    &[1_836_600, 3_568_600, 7_038_600, 10_138_700, 14_095_600, 18_104_600, 21_094_600, 28_124_600];

macro_rules! modes {
    ($($id:literal $name:literal $family:literal $kind:expr, $dials:ident;)*) => {
        pub const MODES: &[Mode] = &[$(Mode { id: $id, name: $name, family: $family, kind: $kind, dials: $dials }),*];
    };
}

use Kind::*;

modes! {
    "wspr" "WSPR" "WSPR" Wspr, WSPR;
    "jt65a" "JT65A" "JT65" Jt65(0), JT65;
    "jt65b" "JT65B" "JT65" Jt65(1), JT65;
    "jt65c" "JT65C" "JT65" Jt65(2), JT65;
    "jt9" "JT9" "JT9" Jt9, JT9;
    "jt4a" "JT4A" "JT4" Jt4(0), JT4;
    "jt4b" "JT4B" "JT4" Jt4(1), JT4;
    "jt4c" "JT4C" "JT4" Jt4(2), JT4;
    "jt4d" "JT4D" "JT4" Jt4(3), JT4;
    "jt4e" "JT4E" "JT4" Jt4(4), JT4;
    "jt4f" "JT4F" "JT4" Jt4(5), JT4;
    "jt4g" "JT4G" "JT4" Jt4(6), JT4;
    "q65-15a" "Q65-15A" "Q65" Q65 { period: 15, submode: 0 }, Q65;
    "q65-15b" "Q65-15B" "Q65" Q65 { period: 15, submode: 1 }, Q65;
    "q65-15c" "Q65-15C" "Q65" Q65 { period: 15, submode: 2 }, Q65;
    "q65-30a" "Q65-30A" "Q65" Q65 { period: 30, submode: 0 }, Q65;
    "q65-30b" "Q65-30B" "Q65" Q65 { period: 30, submode: 1 }, Q65;
    "q65-30c" "Q65-30C" "Q65" Q65 { period: 30, submode: 2 }, Q65;
    "q65-30d" "Q65-30D" "Q65" Q65 { period: 30, submode: 3 }, Q65;
    "q65-60a" "Q65-60A" "Q65" Q65 { period: 60, submode: 0 }, Q65;
    "q65-60b" "Q65-60B" "Q65" Q65 { period: 60, submode: 1 }, Q65;
    "q65-60c" "Q65-60C" "Q65" Q65 { period: 60, submode: 2 }, Q65;
    "q65-60d" "Q65-60D" "Q65" Q65 { period: 60, submode: 3 }, Q65;
    "q65-60e" "Q65-60E" "Q65" Q65 { period: 60, submode: 4 }, Q65;
    "q65-120a" "Q65-120A" "Q65" Q65 { period: 120, submode: 0 }, Q65;
    "q65-120b" "Q65-120B" "Q65" Q65 { period: 120, submode: 1 }, Q65;
    "q65-120c" "Q65-120C" "Q65" Q65 { period: 120, submode: 2 }, Q65;
    "q65-120d" "Q65-120D" "Q65" Q65 { period: 120, submode: 3 }, Q65;
    "q65-120e" "Q65-120E" "Q65" Q65 { period: 120, submode: 4 }, Q65;
    "q65-300a" "Q65-300A" "Q65" Q65 { period: 300, submode: 0 }, Q65;
    "q65-300b" "Q65-300B" "Q65" Q65 { period: 300, submode: 1 }, Q65;
    "q65-300c" "Q65-300C" "Q65" Q65 { period: 300, submode: 2 }, Q65;
    "q65-300d" "Q65-300D" "Q65" Q65 { period: 300, submode: 3 }, Q65;
    "q65-300e" "Q65-300E" "Q65" Q65 { period: 300, submode: 4 }, Q65;
    "fst4-15" "FST4-15" "FST4" Fst4 { period: 15 }, FST4;
    "fst4-30" "FST4-30" "FST4" Fst4 { period: 30 }, FST4;
    "fst4-60" "FST4-60" "FST4" Fst4 { period: 60 }, FST4;
    "fst4-120" "FST4-120" "FST4" Fst4 { period: 120 }, FST4;
    "fst4-300" "FST4-300" "FST4" Fst4 { period: 300 }, FST4;
    "fst4-900" "FST4-900" "FST4" Fst4 { period: 900 }, FST4;
    "fst4-1800" "FST4-1800" "FST4" Fst4 { period: 1800 }, FST4;
    "fst4w-120" "FST4W-120" "FST4W" Fst4w { period: 120 }, FST4W;
    "fst4w-300" "FST4W-300" "FST4W" Fst4w { period: 300 }, FST4W;
    "fst4w-900" "FST4W-900" "FST4W" Fst4w { period: 900 }, FST4W;
    "fst4w-1800" "FST4W-1800" "FST4W" Fst4w { period: 1800 }, FST4W;
    "msk144" "MSK144" "MSK144" Msk144, MSK144;
}
