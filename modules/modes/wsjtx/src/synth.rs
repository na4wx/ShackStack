//! Turns WSJT-X's channel symbols into transmit audio.

use crate::helpers;
use crate::modes::Kind;
use shackstack_domain::module::{ModuleError, Prepared};
use std::f64::consts::{PI, TAU};

fn refuse(message: impl Into<String>) -> ModuleError {
    ModuleError(message.into())
}

/// The message as a receiver will print it, and the symbols that carry it.
fn symbols(kind: Kind, message: &str) -> Result<(String, Vec<u32>), ModuleError> {
    let name = match kind {
        Kind::Jt65(_) => "jt65",
        Kind::Jt9 => "jt9",
        Kind::Jt4(_) => "jt4",
        Kind::Q65 { .. } => "q65",
        Kind::Fst4 { .. } => "fst4",
        Kind::Fst4w { .. } => "fst4w",
        Kind::Msk144 => "msk144",
        Kind::Wspr => "wspr",
    };
    let message = message.trim().to_ascii_uppercase();
    if message.is_empty() || message.len() > 37 || !message.is_ascii() {
        return Err(refuse("Send 1-37 plain characters."));
    }
    let work = helpers::Work::new()?;
    let out = helpers::run("shackstack-gen", &[name, &message], &work.0)?;
    let mut lines = out.lines();
    let sent = lines.next().unwrap_or("").trim().to_string();
    let tones: Vec<u32> = lines.flat_map(str::split_whitespace).filter_map(|t| t.parse().ok()).collect();
    // Anything the mode cannot carry whole is refused rather than sent cut short.
    if sent != message || tones.is_empty() || tones.iter().any(|&t| t > kind.top_tone()) {
        return Err(refuse(format!(
            "This mode cannot send that message as written (it would send \"{sent}\")."
        )));
    }
    Ok((sent, tones))
}

/// Continuous-phase FSK with short raised-cosine ends.
pub fn prepare(kind: Kind, message: &str, audio_hz: f64, rate: u32) -> Result<Prepared, ModuleError> {
    let (message, tones) = symbols(kind, message)?;
    let spacing = kind.spacing_hz();
    let width = spacing * f64::from(kind.top_tone());
    // MSK144 has a fixed place in the passband.
    let low = if kind == Kind::Msk144 { 1000.0 } else { audio_hz };
    if !(200.0..=2700.0).contains(&low) || low + width > 4900.0 {
        return Err(refuse("Transmit audio frequency is outside the passband for this mode."));
    }
    let fs = f64::from(rate);
    let symbol = kind.symbol_s() * fs;
    let total = match kind {
        Kind::Msk144 => (kind.signal_s() * fs) as usize,
        _ => (tones.len() as f64 * symbol).round() as usize,
    };
    let mut track: Vec<f32> = (0..total)
        .map(|i| (low + spacing * f64::from(tones[(i as f64 / symbol) as usize % tones.len()])) as f32)
        .collect();
    if matches!(kind, Kind::Fst4 { .. } | Kind::Fst4w { .. }) {
        track = smooth(&track, symbol);
    }
    let ramp = (0.008 * fs) as usize;
    let mut phase = 0.0f64;
    let samples = track
        .iter()
        .enumerate()
        .map(|(i, &hz)| {
            phase = (phase + TAU * f64::from(hz) / fs) % TAU;
            let edge = i.min(total - 1 - i);
            let gain = if edge < ramp { 0.5 - 0.5 * (PI * edge as f64 / ramp as f64).cos() } else { 1.0 };
            (0.5 * gain * phase.sin()) as f32
        })
        .collect();
    Ok(Prepared {
        message,
        samples,
        sample_rate: rate,
        slot_s: Some(f64::from(kind.period_s())),
        start_offset_s: kind.start_s(),
        bandwidth_hz: width.max(spacing),
        occupied_hz: Some((low, low + width.max(spacing))),
    })
}

/// FST4 is Gaussian-shaped (BT = 2): the frequency steps are rounded off.
fn smooth(track: &[f32], symbol: f64) -> Vec<f32> {
    let sigma = (2.0f64.ln()).sqrt() / (TAU * 2.0) * symbol;
    // Three running means approximate a Gaussian.
    let half = ((sigma.powi(2) * 4.0 + 1.0).sqrt() / 2.0) as usize;
    let mut out = track.to_vec();
    if half == 0 {
        return out;
    }
    for _ in 0..3 {
        let mut sum = vec![0.0f64];
        for &v in &out {
            sum.push(sum[sum.len() - 1] + f64::from(v));
        }
        out = (0..out.len())
            .map(|i| {
                let (a, b) = (i.saturating_sub(half), (i + half + 1).min(out.len()));
                ((sum[b] - sum[a]) / (b - a) as f64) as f32
            })
            .collect();
    }
    out
}
