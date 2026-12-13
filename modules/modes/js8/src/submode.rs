//! The JS8 speeds, as `JS8Submode.cpp` and `commons.h` define them.

/// Decodes below this quality are printed in brackets, as JS8Call does.
pub const LOW_QUALITY: f32 = 0.17;

#[derive(Debug, PartialEq)]
pub struct Submode {
    pub id: &'static str,
    pub name: &'static str,
    /// JS8Call's submode number.
    pub number: i32,
    /// Samples per symbol at 12 kHz.
    pub symbol_samples: u32,
    pub period_s: u32,
    /// From the start of the period to the first symbol.
    pub delay_s: f64,
    /// How far a station may drift between frames of one message.
    pub tolerance_hz: f32,
    pub note: &'static str,
}

impl Submode {
    pub fn spacing_hz(&self) -> f64 {
        12_000.0 / f64::from(self.symbol_samples)
    }

    pub fn signal_s(&self) -> f64 {
        f64::from(79 * self.symbol_samples) / 12_000.0
    }

    pub fn bandwidth_hz(&self) -> f64 {
        8.0 * self.spacing_hz()
    }

    /// Normal keeps FT8's synchronisation arrays; the others use JS8's own.
    pub fn modified_costas(&self) -> bool {
        self.number != 0
    }

    /// The most frames that fit in one transmission of `limit_s`.
    pub fn frames_within(&self, limit_s: f64) -> usize {
        ((limit_s - self.delay_s - self.signal_s()) / f64::from(self.period_s)) as usize + 1
    }
}

pub static SUBMODES: [Submode; 5] = [
    Submode {
        id: "js8-normal",
        name: "JS8 Normal",
        number: 0,
        symbol_samples: 1920,
        period_s: 15,
        delay_s: 0.5,
        tolerance_hz: 10.0,
        note: "",
    },
    Submode {
        id: "js8-fast",
        name: "JS8 Fast",
        number: 1,
        symbol_samples: 1200,
        period_s: 10,
        delay_s: 0.2,
        tolerance_hz: 16.0,
        note: "",
    },
    Submode {
        id: "js8-turbo",
        name: "JS8 Turbo",
        number: 2,
        symbol_samples: 600,
        period_s: 6,
        delay_s: 0.1,
        tolerance_hz: 32.0,
        note: "",
    },
    Submode {
        id: "js8-slow",
        name: "JS8 Slow",
        number: 4,
        symbol_samples: 3840,
        period_s: 30,
        delay_s: 0.5,
        tolerance_hz: 10.0,
        note: "",
    },
    Submode {
        id: "js8-ultra",
        name: "JS8 Ultra",
        number: 8,
        symbol_samples: 384,
        period_s: 4,
        delay_s: 0.1,
        tolerance_hz: 50.0,
        note: " Experimental: released JS8Call builds leave this speed switched off.",
    },
];
