//! Operator tuning. It happens only on request, never during a transmission,
//! and always disarms transmit.

use crate::Station;
use shackstack_domain::protocol::{RepeaterSupport, StationError, TxState};
use shackstack_rig::control::{check_repeater, support, Mode, Repeater, Shift, Tone, DCS_CODES};
use shackstack_rig::Protocol;

fn fail(message: impl Into<String>) -> StationError {
    StationError::new("rig", message)
}

impl Station {
    fn before_tuning(&mut self) -> Result<(), StationError> {
        if matches!(self.tx.state(), TxState::Scheduled | TxState::Transmitting) {
            return Err(fail("Stop the transmission before changing the radio."));
        }
        if !self.rig.as_ref().is_some_and(|r| r.status.connected) {
            return Err(fail("Connect the radio first."));
        }
        // What was authorised was the old frequency and mode.
        self.exchange = None;
        self.callers = Default::default();
        let _ = self.set_repeat(None);
        self.tx.disarm();
        Ok(())
    }

    pub(crate) fn tune(&mut self, dial_hz: Option<u64>, mode: Option<&str>) -> Result<(), StationError> {
        if dial_hz.is_some_and(|hz| !(30_000..=470_000_000).contains(&hz)) {
            return Err(fail("Frequencies from 0.03 to 470 MHz can be set."));
        }
        let mode = mode.map(|m| Mode::parse(m).ok_or_else(|| fail("Unknown radio mode."))).transpose()?;
        self.before_tuning()?;
        let rig = self.rig.as_mut().ok_or_else(|| fail("Connect the radio first."))?;
        rig.tune(dial_hz, mode).map_err(fail)
    }

    /// Power is not part of what was authorised, so transmit stays ready.
    pub(crate) fn set_power(&mut self, watts: u16) -> Result<(), StationError> {
        if matches!(self.tx.state(), TxState::Scheduled | TxState::Transmitting) {
            return Err(fail("Stop the transmission before changing the power."));
        }
        let rig = self.rig.as_mut().filter(|r| r.status.connected);
        rig.ok_or_else(|| fail("Connect the radio first."))?.set_power(watts).map_err(fail)
    }

    /// Moves the dial so that what is now heard at `hz` in the audio is heard at
    /// the decoder's tone.
    pub(crate) fn tune_audio(&mut self, hz: f64, generation: u64) -> Result<(), StationError> {
        self.fresh(generation)?;
        if !self.source.as_ref().is_some_and(|s| s.live.is_some()) {
            return Err(fail("Only live input can move the radio."));
        }
        let rig = self.rig.as_ref().filter(|r| r.status.connected);
        let rig = rig.ok_or_else(|| fail("Connect the radio first."))?;
        let dial = rig.status.dial_hz.ok_or_else(|| fail("The radio's frequency is unknown."))?;
        let mode = rig.status.mode.clone().unwrap_or_default();
        // Which way audio pitch runs against radio frequency.
        let sign = match mode.as_str() {
            "USB" | "PKTUSB" | "DIG" => 1.0,
            "LSB" | "PKTLSB" => -1.0,
            // Icom's side in CW has not been checked.
            "CW" | "CWR" if matches!(rig.protocol, Protocol::CiV(_)) => 0.0,
            "CW" => 1.0,
            "CWR" => -1.0,
            _ => 0.0,
        };
        if sign == 0.0 {
            return Err(fail(format!("The audio does not say where to tune in {mode}.")));
        }
        if !(50.0..24_000.0).contains(&hz) {
            return Err(fail("That is outside the audio passband."));
        }
        let moved = (sign * (hz - self.analysis_hz)).round() as i64;
        self.tune(Some(dial.saturating_add_signed(moved)), None)
    }

    /// What the connected radio can be given, for the screen.
    pub(crate) fn repeater_support(&self) -> Option<RepeaterSupport> {
        let rig = self.rig.as_ref().filter(|r| r.status.connected)?;
        support(rig.protocol).map(|s| RepeaterSupport {
            shift: s.shift,
            offset_on_radio: s.offset_on_radio,
            tones: s.tones.to_vec(),
            dcs: s.dcs,
            dcs_encode: s.dcs_encode,
            dcs_codes: if s.dcs { DCS_CODES.to_vec() } else { Vec::new() },
        })
    }

    pub(crate) fn set_repeater(
        &mut self,
        shift: &str,
        offset_hz: u32,
        tone: &str,
        tone_dhz: u16,
        dcs_code: u16,
    ) -> Result<(), StationError> {
        let shift = match shift {
            "simplex" => Shift::Simplex,
            "plus" => Shift::Plus,
            "minus" => Shift::Minus,
            _ => return Err(fail("Unknown repeater shift.")),
        };
        let tone = match tone {
            "off" => Tone::Off,
            "encode" => Tone::Encode,
            "squelch" => Tone::Squelch,
            "dcs-encode" => Tone::DcsEncode,
            "dcs-squelch" => Tone::DcsSquelch,
            _ => return Err(fail("Unknown tone setting.")),
        };
        if offset_hz > 100_000_000 {
            return Err(fail("The offset is too large."));
        }
        let settings = Repeater { shift, offset_hz, tone, tone_dhz, dcs_code };
        // Refused before anything is sent, so the shift below is not assumed.
        if let Some(rig) = self.rig.as_ref().filter(|r| r.status.connected) {
            check_repeater(rig.protocol, &settings).map_err(fail)?;
        }
        self.before_tuning()?;
        let rig = self.rig.as_mut().ok_or_else(|| fail("Connect the radio first."))?;
        let outcome = rig.repeater(settings);
        // Remembered even after a failure: the shift may have been applied first,
        // and the band-edge check must assume it was.
        self.tx_shift_hz = match shift {
            Shift::Simplex => 0,
            Shift::Plus => i64::from(offset_hz),
            Shift::Minus => -i64::from(offset_hz),
        };
        self.notice = outcome.map_err(fail)?.map(String::from);
        Ok(())
    }
}
