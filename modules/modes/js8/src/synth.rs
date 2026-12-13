//! Turns a line of text into JS8 audio: one frame per period.

use crate::ffi;
use crate::submode::Submode;
use crate::varicode::{self, Frame};
use shackstack_domain::module::{ModuleError, Prepared};
use std::f64::consts::TAU;

/// The station's ceiling for a long transmission.
pub const MAX_TRANSMIT_S: f64 = 300.0;

/// The operator's line, "MYCALL: words", as frames.
pub fn frames(mode: &Submode, message: &str) -> Result<Vec<Frame>, ModuleError> {
    let error = |m: &str| ModuleError(m.to_string());
    let line = message.split_whitespace().next().map(|_| message.trim().to_ascii_uppercase());
    let line = line.ok_or_else(|| error("Nothing to send."))?.replace(['\r', '\n', '\t'], " ");
    let usage = "Start with your callsign and a colon, for example: N0CALL: CQ CQ CQ AA00";
    let (mycall, rest) = line.split_once(':').ok_or_else(|| error(usage))?;
    if mycall.starts_with('@') || varicode::callsign(mycall).is_none() {
        return Err(error(usage));
    }
    let rest = rest.trim_start();
    if rest.is_empty() {
        return Err(error("Nothing to send after the callsign."));
    }
    if let Some(bad) = rest.chars().find(|&c| c == '`' || !crate::jsc::encodable(c)) {
        return Err(ModuleError(format!("JS8 cannot send {bad:?}.")));
    }
    varicode::build(mycall, rest, mode.number != 0).map_err(ModuleError)
}

/// Phase-continuous 8-FSK, as JS8Call's modulator sends it.
pub fn modulate(mode: &Submode, frame: &Frame, audio_hz: f64, rate: u32, out: &mut [f32]) -> bool {
    let Some(tones) = ffi::tones(frame.bits, mode.modified_costas(), &frame.text) else {
        return false;
    };
    let symbol = f64::from(mode.symbol_samples) / 12_000.0;
    let total = (mode.signal_s() * f64::from(rate)).round() as usize;
    let fade = (0.017 * symbol * f64::from(rate)).max(1.0);
    let mut phase = 0.0f64;
    for (n, sample) in out.iter_mut().take(total).enumerate() {
        let at = ((n as f64 / f64::from(rate) / symbol) as usize).min(78);
        phase = (phase + TAU * (audio_hz + f64::from(tones[at]) * mode.spacing_hz()) / f64::from(rate)) % TAU;
        let edge = (n.min(total - 1 - n) as f64 / fade).min(1.0);
        *sample = (0.8 * edge * phase.sin()) as f32;
    }
    true
}

pub fn prepare(mode: &Submode, message: &str, audio_hz: f64, rate: u32) -> Result<Prepared, ModuleError> {
    let top = audio_hz + mode.bandwidth_hz();
    if rate == 0 || audio_hz < 100.0 || top > f64::from(rate) / 2.0 || top > 5000.0 {
        return Err(ModuleError("The audio frequency is outside the usable range.".into()));
    }
    let frames = frames(mode, message)?;
    let most = mode.frames_within(MAX_TRANSMIT_S);
    if frames.len() > most {
        return Err(ModuleError(format!(
            "The message needs {} frames; {} allows {most} in one transmission.",
            frames.len(),
            mode.name
        )));
    }
    let period = (f64::from(mode.period_s) * f64::from(rate)) as usize;
    let signal = (mode.signal_s() * f64::from(rate)).round() as usize;
    let mut samples = vec![0.0; (frames.len() - 1) * period + signal];
    let mut printed = String::new();
    for (i, frame) in frames.iter().enumerate() {
        let content = varicode::unpack(&frame.text, frame.bits);
        if !content
            .as_ref()
            .is_some_and(|_| modulate(mode, frame, audio_hz, rate, &mut samples[i * period..]))
        {
            return Err(ModuleError("The message could not be encoded.".into()));
        }
        printed.extend(content.map(|c| c.text()));
    }
    Ok(Prepared {
        message: printed.trim_end().to_string(),
        samples,
        sample_rate: rate,
        slot_s: Some(f64::from(mode.period_s)),
        start_offset_s: mode.delay_s,
        bandwidth_hz: mode.bandwidth_hz(),
        occupied_hz: None,
    })
}
