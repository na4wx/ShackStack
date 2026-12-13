//! Picture to audio.

use crate::colour::to_yc;
use crate::modes::*;
use shackstack_domain::module::{ModuleError, Picture};
use std::f64::consts::TAU;

/// A continuous-phase tone generator that keeps time across parts, so rounding to
/// whole samples never accumulates.
struct Tones {
    rate: f64,
    seconds: f64,
    phase: f64,
    out: Vec<f32>,
}

impl Tones {
    fn part(&mut self, seconds: f64, hz: impl Fn(f64) -> f64) {
        let start = self.seconds;
        self.seconds += seconds;
        loop {
            let t = self.out.len() as f64 / self.rate;
            if t >= self.seconds {
                break;
            }
            let along = ((t - start) / seconds).clamp(0.0, 1.0);
            self.phase = (self.phase + TAU * hz(along) / self.rate) % TAU;
            self.out.push((0.5 * self.phase.sin()) as f32);
        }
    }

    fn tone(&mut self, ms: f64, hz: f64) {
        self.part(ms / 1000.0, |_| hz);
    }
}

fn vis(tones: &mut Tones, code: u8) {
    tones.tone(300.0, CENTRE_HZ);
    tones.tone(10.0, SYNC_HZ);
    tones.tone(300.0, CENTRE_HZ);
    tones.tone(30.0, SYNC_HZ);
    // Seven bits, least significant first, then even parity. One is 1100 Hz.
    let word = code & 0x7F | (((code & 0x7F).count_ones() as u8 & 1) << 7);
    for i in 0..8 {
        tones.tone(30.0, if word >> i & 1 == 1 { 1100.0 } else { 1300.0 });
    }
    tones.tone(30.0, SYNC_HZ);
}

/// Area-averaging resize to the mode's size.
pub fn scale(picture: &Picture, width: u32, height: u32) -> Result<Vec<u8>, ModuleError> {
    let (sw, sh) = (picture.width as usize, picture.height as usize);
    if sw == 0 || sh == 0 || sw.checked_mul(sh).and_then(|n| n.checked_mul(3)) != Some(picture.rgb.len()) {
        return Err(ModuleError("That is not a usable picture.".into()));
    }
    let (w, h) = (width as usize, height as usize);
    let span = |i: usize, from: usize, to: usize| {
        let a = i * from / to;
        a..((i + 1) * from).div_ceil(to).max(a + 1)
    };
    let mut out = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u64; 3];
            let mut count = 0;
            for sy in span(y, sh, h) {
                for sx in span(x, sw, w) {
                    for (c, total) in sum.iter_mut().enumerate() {
                        *total += u64::from(picture.rgb[(sy * sw + sx) * 3 + c]);
                    }
                    count += 1;
                }
            }
            out.extend(sum.map(|s| ((s + count / 2) / count) as u8));
        }
    }
    Ok(out)
}

/// The whole transmission, VIS header first, for a picture already at mode size.
pub fn audio(mode: &Mode, rgb: &[u8], rate: u32) -> Vec<f32> {
    let mut tones = Tones { rate: f64::from(rate), seconds: 0.0, phase: 0.0, out: Vec::new() };
    vis(&mut tones, mode.vis);
    if mode.lead_ms() > 0.0 {
        tones.tone(mode.lead_ms(), SYNC_HZ);
    }
    let width = mode.width as usize;
    let pixel = |x: usize, row: u32| {
        let at = (row as usize * width + x) * 3;
        [rgb[at], rgb[at + 1], rgb[at + 2]]
    };
    for line in 0..mode.lines() {
        let row = line * mode.rows_per_line();
        // Rows whose colour difference this line carries: PD and Robot 36 average two.
        let chroma = match mode.family {
            Family::Pd => [row, row + 1],
            Family::Robot36 => [row & !1, row | 1],
            _ => [row, row],
        };
        for (part, ms) in mode.parts(line) {
            match part {
                Part::Sync => tones.tone(ms, SYNC_HZ),
                Part::Tone(hz) => tones.tone(ms, hz),
                Part::Scan(channel) => {
                    let values: Vec<f64> = (0..width)
                        .map(|x| match channel {
                            Channel::Red => f64::from(pixel(x, row)[0]),
                            Channel::Green => f64::from(pixel(x, row)[1]),
                            Channel::Blue => f64::from(pixel(x, row)[2]),
                            Channel::Luma => to_yc(pixel(x, row))[0],
                            Channel::LumaNext => to_yc(pixel(x, row + 1))[0],
                            Channel::RedDiff | Channel::BlueDiff => {
                                let i = if channel == Channel::RedDiff { 1 } else { 2 };
                                (to_yc(pixel(x, chroma[0]))[i] + to_yc(pixel(x, chroma[1]))[i]) / 2.0
                            }
                        })
                        .collect();
                    tones.part(ms / 1000.0, |along| {
                        let x = ((along * width as f64) as usize).min(width - 1);
                        BLACK_HZ + values[x] * (WHITE_HZ - BLACK_HZ) / 255.0
                    });
                }
            }
        }
    }
    tones.out
}
