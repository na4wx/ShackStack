//! The sink that transmits: audio to the operator's chosen output device and
//! push-to-talk on the radio. Only a host with the operator at the station may
//! use it (the desktop app does, the network service does not). The radio is
//! made ready at the moment the operator sends or talks.

use crate::rig::Ptt;
use crate::stop::{lock, SharedPlayback};
use crate::tx::{Authorisation, TxSink};
use crate::Station;
use shackstack_domain::protocol::{StationError, TxState};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const AUTHORISATION_MINUTES: u32 = 15;
/// Silence before the audio, for the radio to switch to transmit.
const LEAD_S: f64 = 0.15;
/// Keyed time allowed for the sound card's own delay.
const TAIL_S: f64 = 0.25;

fn fail(message: impl Into<String>) -> StationError {
    StationError::new("tx_radio", message)
}

struct RadioSink {
    ptt: Ptt,
    audio: SharedPlayback,
    /// Set by STOP; nothing is keyed or played while it is.
    stopped: Arc<AtomicBool>,
    level: f32,
    keyed: bool,
}

impl RadioSink {
    fn not_stopped(&self) -> Result<(), String> {
        if self.stopped.load(Ordering::SeqCst) {
            return Err("STOP was pressed".into());
        }
        Ok(())
    }
}

impl TxSink for RadioSink {
    fn describe(&self) -> String {
        format!("RADIO via {}", lock(&self.audio).name())
    }

    fn key(&mut self) -> Result<(), String> {
        self.not_stopped()?;
        if let Some(e) = lock(&self.audio).failure() {
            return Err(e);
        }
        self.keyed = true;
        self.ptt.set(true)
    }

    fn play(&mut self, samples: &[f32], sample_rate: u32) -> Result<(), String> {
        let mut out = vec![0.0; (LEAD_S * f64::from(sample_rate)) as usize];
        out.extend(
            samples.iter().map(|&v| if v.is_finite() { v.clamp(-1.0, 1.0) * self.level } else { 0.0 }),
        );
        let mut audio = lock(&self.audio);
        self.not_stopped()?;
        audio.play(&out, sample_rate)
    }

    fn live(&mut self, samples: &[f32], sample_rate: u32) -> Result<(), String> {
        let out: Vec<f32> = samples
            .iter()
            .map(|&v| if v.is_finite() { v.clamp(-1.0, 1.0) * self.level } else { 0.0 })
            .collect();
        let mut audio = lock(&self.audio);
        self.not_stopped()?;
        audio.feed(&out, sample_rate)
    }

    fn unkey(&mut self) -> Result<(), String> {
        lock(&self.audio).stop();
        if self.keyed {
            self.ptt.set(false)?;
            self.keyed = false;
        }
        Ok(())
    }

    fn tail_s(&self) -> f64 {
        LEAD_S + TAIL_S
    }

    fn health(&mut self) -> Result<(), String> {
        let failed = lock(&self.audio).failure();
        match failed.or_else(|| self.ptt.failure()) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn radiates(&self) -> bool {
        true
    }
}

impl Drop for RadioSink {
    fn drop(&mut self) {
        let _ = self.unkey();
    }
}

impl Station {
    /// Lets this host arm the radio. Only a host with the operator at the
    /// station may call it, and the station service when started with `--allow-radio-transmit`.
    pub fn allow_radio_transmit(&mut self) {
        self.radio_allowed = true;
    }

    /// Chooses the radio's audio input. Nothing is keyed or opened.
    pub(crate) fn set_radio_output(
        &mut self,
        output_id: Option<String>,
        level: f32,
    ) -> Result<(), StationError> {
        let chosen = output_id.filter(|id| !id.is_empty());
        if chosen.as_deref().is_some_and(crate::remote_audio::is_remote_device) {
            return Err(fail("The radio's audio is a device on this station, not the connecting computer."));
        }
        if chosen.is_some() && !(0.01..=1.0).contains(&level) {
            return Err(fail("Audio level must be 1-100 %."));
        }
        let chosen = chosen.map(|id| (id, level));
        if chosen != self.radio_audio {
            // The old device must not stay attached.
            if self.tx.status().radiates {
                self.tx.detach();
            }
            self.radio_audio = chosen;
        }
        Ok(())
    }

    /// Whether pressing talk or send would reach the radio.
    pub(crate) fn radio_ready(&self) -> bool {
        self.radio_allowed
            && self.radio_audio.is_some()
            && self.rig.as_ref().is_some_and(|r| r.status.connected && r.can_key)
            && self.tx.state() != TxState::Fault
    }

    /// Readies the radio for something the operator has just asked for, on the
    /// frequency and mode it is on now. A test file the operator chose stays.
    pub(crate) fn ready_radio(&mut self) -> Result<(), StationError> {
        let Some((output_id, level)) = self.radio_audio.clone() else { return Ok(()) };
        let status = self.tx.status();
        let test_chosen = !status.radiates
            && matches!(status.state, TxState::Armed | TxState::Scheduled | TxState::Transmitting);
        // Whatever is queued or on the air is left alone.
        if test_chosen || matches!(status.state, TxState::Scheduled | TxState::Transmitting) {
            return Ok(());
        }
        self.arm_radio(&output_id, level, AUTHORISATION_MINUTES)
    }

    /// Authorises the radio on the frequency it reports itself.
    pub(crate) fn arm_radio(
        &mut self,
        output_id: &str,
        level: f32,
        minutes: u32,
    ) -> Result<(), StationError> {
        if !self.radio_allowed {
            return Err(fail("The radio can only be used from the desktop app."));
        }
        if !(0.01..=1.0).contains(&level) {
            return Err(fail("Audio level must be 1-100 %."));
        }
        if crate::remote_audio::is_remote_device(output_id) {
            return Err(fail("The radio's audio is a device on this station, not the connecting computer."));
        }
        let mode_id = self
            .active
            .as_ref()
            .map(|a| a.id.clone())
            .filter(|id| self.registry.can_transmit(id))
            .ok_or_else(|| StationError::new("tx_mode", "The current mode is receive only."))?;
        if let Some(rig) = self.rig.as_mut() {
            rig.poll();
        }
        let rig = self.rig.as_ref().filter(|r| r.status.connected);
        let rig = rig.ok_or_else(|| fail("Connect the radio first."))?;
        if !rig.can_key {
            return Err(fail(
                "This connection cannot key the radio. Check the PTT setting and connect again.",
            ));
        }
        if rig.status.ptt == Some(true) {
            return Err(fail("The radio already reports it is transmitting."));
        }
        let dial_hz = rig.status.dial_hz.ok_or_else(|| fail("The radio's frequency is unknown."))?;
        let ptt = rig.ptt();
        let c = self.conditions();
        if self.monitor.as_ref().is_some_and(|m| m.id == output_id) {
            return Err(fail("That device is playing received audio; choose the radio's own input."));
        }
        let wanted = self.registry.radio_mode(&mode_id).and_then(shackstack_rig::control::Mode::parse);
        if let Some((wanted, reported)) = wanted.zip(rig.status.mode.as_deref()) {
            if !wanted.accepts(reported) {
                return Err(fail(format!("The radio is in {reported}; use Tune to set the right mode.")));
            }
        }
        // The output stays open between transmissions while nothing changes.
        let attached = self.tx.status().radiates && self.radio_output.as_deref() == Some(output_id);
        if !attached {
            let audio = self.backend()?.open_output(output_id).map_err(fail)?;
            let audio: SharedPlayback = Arc::new(Mutex::new(audio));
            self.stop.watch_audio(&audio);
            let stopped = self.stop.flag();
            self.exchange = None;
            self.tx.disarm();
            self.tx.attach(Box::new(RadioSink { ptt, audio, stopped, level, keyed: false }))?;
            self.radio_output = Some(output_id.to_string());
        }
        let expires_at = c.now + f64::from(minutes.clamp(1, AUTHORISATION_MINUTES)) * 60.0;
        self.tx.arm(Authorisation { mode_id, dial_hz, expires_at }, &c)?;
        debug_assert_eq!(self.tx.state(), TxState::Armed);
        self.radio_audio = Some((output_id.to_string(), level));
        Ok(())
    }
}
