//! Mode timings and VIS codes from J. L. Barber N7CXI, "Proposal for an SSTV Mode
//! Specification" (Dayton, 2000). The encoder and the decoder share one description
//! of a line, so a timing is written down once.

/// Sync pulse, black, white and the porch tone of the Robot modes, in hertz.
pub const SYNC_HZ: f64 = 1200.0;
pub const BLACK_HZ: f64 = 1500.0;
pub const WHITE_HZ: f64 = 2300.0;
pub const CENTRE_HZ: f64 = 1900.0;

/// Calibration header: leader, break, leader, start bit, eight bits, stop bit.
pub const VIS_SECONDS: f64 = 0.910;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Martin,
    Scottie,
    Robot36,
    Robot72,
    Pd,
}

#[derive(Debug, PartialEq)]
pub struct Mode {
    pub id: &'static str,
    pub name: &'static str,
    pub vis: u8,
    pub width: u32,
    pub height: u32,
    pub family: Family,
    /// Duration of one colour (or luminance) scan.
    pub scan_ms: f64,
}

const fn mode(
    id: &'static str,
    name: &'static str,
    vis: u8,
    (width, height): (u32, u32),
    family: Family,
    scan_ms: f64,
) -> Mode {
    Mode { id, name, vis, width, height, family, scan_ms }
}

pub static MODES: [Mode; 14] = [
    mode("martin-m1", "Martin M1", 44, (320, 256), Family::Martin, 146.432),
    mode("martin-m2", "Martin M2", 40, (320, 256), Family::Martin, 73.216),
    mode("scottie-s1", "Scottie S1", 60, (320, 256), Family::Scottie, 138.240),
    mode("scottie-s2", "Scottie S2", 56, (320, 256), Family::Scottie, 88.064),
    mode("scottie-dx", "Scottie DX", 76, (320, 256), Family::Scottie, 345.600),
    mode("robot-36", "Robot 36", 8, (320, 240), Family::Robot36, 88.0),
    mode("robot-72", "Robot 72", 12, (320, 240), Family::Robot72, 138.0),
    mode("pd50", "PD50", 93, (320, 256), Family::Pd, 91.520),
    mode("pd90", "PD90", 99, (320, 256), Family::Pd, 170.240),
    mode("pd120", "PD120", 95, (640, 496), Family::Pd, 121.600),
    mode("pd160", "PD160", 98, (512, 400), Family::Pd, 195.584),
    mode("pd180", "PD180", 96, (640, 496), Family::Pd, 183.040),
    mode("pd240", "PD240", 97, (640, 496), Family::Pd, 244.480),
    mode("pd290", "PD290", 94, (800, 616), Family::Pd, 228.800),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Channel {
    Red,
    Green,
    Blue,
    /// Luminance of the line's (first) row.
    Luma,
    /// Luminance of the second row of a PD line.
    LumaNext,
    RedDiff,
    BlueDiff,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    Sync,
    Tone(f64),
    Scan(Channel),
}

impl Mode {
    /// The parts of transmitted line `line`, each with its length in milliseconds.
    pub fn parts(&self, line: u32) -> Vec<(Part, f64)> {
        use Channel::*;
        use Part::*;
        let s = self.scan_ms;
        match self.family {
            Family::Martin => {
                let gap = (Tone(BLACK_HZ), 0.572);
                vec![(Sync, 4.862), gap, (Scan(Green), s), gap, (Scan(Blue), s), gap, (Scan(Red), s), gap]
            }
            Family::Scottie => {
                let gap = (Tone(BLACK_HZ), 1.5);
                vec![gap, (Scan(Green), s), gap, (Scan(Blue), s), (Sync, 9.0), gap, (Scan(Red), s)]
            }
            Family::Robot36 => {
                let (separator, chroma) =
                    if line.is_multiple_of(2) { (BLACK_HZ, RedDiff) } else { (WHITE_HZ, BlueDiff) };
                vec![
                    (Sync, 9.0),
                    (Tone(BLACK_HZ), 3.0),
                    (Scan(Luma), s),
                    (Tone(separator), 4.5),
                    (Tone(CENTRE_HZ), 1.5),
                    (Scan(chroma), s / 2.0),
                ]
            }
            Family::Robot72 => vec![
                (Sync, 9.0),
                (Tone(BLACK_HZ), 3.0),
                (Scan(Luma), s),
                (Tone(BLACK_HZ), 4.5),
                (Tone(CENTRE_HZ), 1.5),
                (Scan(RedDiff), s / 2.0),
                (Tone(WHITE_HZ), 4.5),
                (Tone(BLACK_HZ), 1.5),
                (Scan(BlueDiff), s / 2.0),
            ],
            Family::Pd => vec![
                (Sync, 20.0),
                (Tone(BLACK_HZ), 2.08),
                (Scan(Luma), s),
                (Scan(RedDiff), s),
                (Scan(BlueDiff), s),
                (Scan(LumaNext), s),
            ],
        }
    }

    pub fn rows_per_line(&self) -> u32 {
        if self.family == Family::Pd {
            2
        } else {
            1
        }
    }

    /// Transmitted lines per picture.
    pub fn lines(&self) -> u32 {
        self.height / self.rows_per_line()
    }

    pub fn line_ms(&self) -> f64 {
        self.parts(0).iter().map(|p| p.1).sum()
    }

    /// Start of the sync pulse within a line, and its length.
    pub fn sync_ms(&self) -> (f64, f64) {
        let mut at = 0.0;
        for (part, ms) in self.parts(0) {
            if part == Part::Sync {
                return (at, ms);
            }
            at += ms;
        }
        (0.0, 0.0)
    }

    /// Scottie sends one extra sync pulse before its first line.
    pub fn lead_ms(&self) -> f64 {
        if self.family == Family::Scottie {
            9.0
        } else {
            0.0
        }
    }

    /// Length of a whole transmission, header included.
    pub fn transmit_s(&self) -> f64 {
        VIS_SECONDS + (self.lead_ms() + f64::from(self.lines()) * self.line_ms()) / 1000.0
    }
}

pub fn by_vis(code: u8) -> Option<&'static Mode> {
    MODES.iter().find(|m| m.vis == code)
}
