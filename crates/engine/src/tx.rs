//! The only owner of keying. Nothing else may hold a `TxSink`.
//!
//! States: ReceiveOnly (no sink) -> Disarmed -> Armed -> Scheduled ->
//! Transmitting -> Armed; any -> Disarmed on stop; Fault when release cannot
//! be confirmed (latched until restart). Time is passed in, so every rule is
//! testable with a virtual clock.
//!
//! [`TestSink`] writes audio to a file and keys nothing. The sink that drives a
//! radio is in `radio.rs`, which only the desktop host may use.

use shackstack_domain::protocol::{StationError, TxState, TxStatus};

/// A start later than this is dropped, unless the job may start late ([`Job::late_s`]).
const LATE_S: f64 = 0.5;
/// A start later than this leaves out what should already have been sent, to stay in time with the slot.
const CUT_S: f64 = 0.1;
/// Fade-in where the start was left out, so that it does not click.
const FADE_S: f64 = 0.005;
/// The time-out timer: no ordinary transmission or over lasts longer.
pub const MAX_TX_S: f64 = 180.0;
/// Ceiling for fixed-length protocols that need longer than [`MAX_TX_S`]
/// (slow weak-signal modes and pictures). Approved by the operator 2026-12-13.
pub const HARD_MAX_TX_S: f64 = 300.0;
/// Release is forced this long after the audio should have ended.
const WATCHDOG_S: f64 = 2.0;
/// Longest authorisation an operator can grant at once.
pub const MAX_AUTHORISATION_S: f64 = 15.0 * 60.0;

pub trait TxSink: Send {
    fn describe(&self) -> String;
    fn key(&mut self) -> Result<(), String>;
    fn play(&mut self, samples: &[f32], sample_rate: u32) -> Result<(), String>;
    /// `Ok` only when release is confirmed.
    fn unkey(&mut self) -> Result<(), String>;
    /// Audio for a live transmission, between `key` and `unkey`.
    fn live(&mut self, _samples: &[f32], _sample_rate: u32) -> Result<(), String> {
        Err("This output cannot send live audio.".into())
    }
    /// Extra time to stay keyed after the audio, for output latency.
    fn tail_s(&self) -> f64 {
        0.0
    }
    /// Checked while transmitting; an error stops the transmission.
    fn health(&mut self) -> Result<(), String> {
        Ok(())
    }
    /// Whether this sink puts a signal on the air.
    fn radiates(&self) -> bool {
        false
    }
}

/// What the operator agreed to.
#[derive(Debug, Clone)]
pub struct Authorisation {
    pub mode_id: String,
    pub dial_hz: u64,
    pub expires_at: f64,
}

/// Facts about the station at this instant, gathered by the engine.
#[derive(Debug, Clone, Default)]
pub struct Conditions {
    pub now: f64,
    pub replay: bool,
    pub callsign: String,
    pub active_mode: Option<String>,
    /// Some only while a rig is connected.
    pub rig_dial_hz: Option<u64>,
    pub rig_ptt: Option<bool>,
    /// Repeater shift the radio applies when transmitting FM.
    pub tx_shift_hz: i64,
    /// Why the radio's mode does not suit this transmission, if it does not.
    pub mode_problem: Option<String>,
    /// Why the antenna, switch or amplifier forbids transmitting, if they do.
    pub interlock: Option<String>,
}

pub struct Job {
    pub message: String,
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub start_at: f64,
    /// Lowest and highest frequency occupied relative to the dial; negative is below it.
    pub audio_low_hz: f64,
    pub audio_high_hz: f64,
    pub slotted: bool,
    /// How much of its start may be left out, in seconds, when it is sent after `start_at`.
    pub late_s: f64,
    /// Longest this job may be; [`MAX_TX_S`] except for fixed-length protocols.
    pub limit_s: f64,
    /// A voice memory the operator pressed, which may be sent while a
    /// recording is open. Nothing else may.
    pub memory: bool,
}

impl Job {
    fn duration(&self) -> f64 {
        self.samples.len() as f64 / f64::from(self.sample_rate.max(1))
    }

    /// The last moment this may still be started.
    fn latest_start(&self) -> f64 {
        self.start_at + self.late_s.max(LATE_S)
    }

    /// Leaves out what should already have been sent by `now`.
    fn join_late(&mut self, now: f64) {
        let late = now - self.start_at;
        if self.late_s <= 0.0 || late <= CUT_S {
            return;
        }
        let rate = f64::from(self.sample_rate);
        self.samples.drain(..((late * rate) as usize).min(self.samples.len()));
        let fade = (FADE_S * rate).max(1.0);
        for (i, sample) in self.samples.iter_mut().take(fade as usize).enumerate() {
            *sample *= i as f32 / fade as f32;
        }
    }
}

pub struct Coordinator {
    sink: Option<Box<dyn TxSink>>,
    state: TxState,
    detail: String,
    auth: Option<Authorisation>,
    job: Option<Job>,
    /// The current transmission is live voice.
    live: bool,
    ends_at: f64,
    /// When the live audio handed to the output will have finished playing.
    live_until: f64,
    /// Set when a transmission was stopped or refused for a fault, so that
    /// nothing automatic carries on by itself.
    tripped: bool,
    /// Messages fully sent since the last `take_sent`.
    sent: Vec<String>,
    last_tick: Option<f64>,
}

fn refuse(code: &str, message: impl Into<String>) -> StationError {
    StationError::new(code, message)
}

impl Coordinator {
    pub fn receive_only() -> Self {
        Self {
            sink: None,
            state: TxState::ReceiveOnly,
            detail: "No transmitter connected.".into(),
            auth: None,
            job: None,
            live: false,
            ends_at: 0.0,
            live_until: 0.0,
            sent: Vec::new(),
            tripped: false,
            last_tick: None,
        }
    }

    /// Starts disarmed; arming is never restored from a previous run.
    pub fn with_sink(sink: Box<dyn TxSink>) -> Self {
        let mut c = Self::receive_only();
        c.sink = Some(sink);
        c.state = TxState::Disarmed;
        c.detail = "Disarmed.".into();
        c
    }

    /// Replaces the output device. Refused while anything is pending.
    pub fn attach(&mut self, sink: Box<dyn TxSink>) -> Result<(), StationError> {
        match self.state {
            TxState::ReceiveOnly | TxState::Disarmed => {
                *self = Self::with_sink(sink);
                Ok(())
            }
            _ => Err(refuse("tx_busy", self.detail.clone())),
        }
    }

    /// Releases and removes the output, before the device behind it goes away.
    pub fn detach(&mut self) {
        if self.sink.is_some() {
            self.stop();
            if self.state != TxState::Fault {
                *self = Self::receive_only();
            }
        }
    }

    pub fn status(&self) -> TxStatus {
        TxStatus {
            state: self.state,
            detail: self.detail.clone(),
            output: self.sink.as_ref().map(|s| s.describe()),
            radiates: self.sink.as_ref().is_some_and(|s| s.radiates()),
            pending: self.job.as_ref().map(|j| j.message.clone()),
            starts_at: self.job.as_ref().map(|j| j.start_at),
            dial_hz: self.auth.as_ref().map(|a| a.dial_hz),
            expires_at: self.auth.as_ref().map(|a| a.expires_at),
        }
    }

    pub fn state(&self) -> TxState {
        self.state
    }

    pub fn authorised_dial(&self) -> Option<u64> {
        self.auth.as_ref().map(|a| a.dial_hz)
    }

    /// Whether a fault stopped transmitting since the last call.
    pub fn take_tripped(&mut self) -> bool {
        std::mem::take(&mut self.tripped)
    }

    pub fn take_sent(&mut self) -> Vec<String> {
        std::mem::take(&mut self.sent)
    }

    pub fn arm(&mut self, auth: Authorisation, c: &Conditions) -> Result<(), StationError> {
        if self.sink.is_none() {
            return Err(refuse("tx_unavailable", "No transmitter is connected."));
        }
        if self.state != TxState::Disarmed && self.state != TxState::Armed {
            return Err(refuse("tx_not_armable", self.detail.clone()));
        }
        if c.callsign.is_empty() {
            return Err(refuse("tx_identity", "Set your callsign first."));
        }
        if shackstack_domain::bands::band_of(auth.dial_hz).is_none() {
            return Err(refuse("tx_frequency", "The dial frequency is outside the amateur bands."));
        }
        if !(auth.expires_at > c.now && auth.expires_at - c.now <= MAX_AUTHORISATION_S) {
            return Err(refuse("tx_duration", "Authorization must last at most 15 minutes."));
        }
        self.detail = format!("Armed for {}.", auth.mode_id);
        self.auth = Some(auth);
        self.state = TxState::Armed;
        Ok(())
    }

    /// Extends the authorisation of a sequence that is still running, so that it
    /// does not lapse between its transmissions.
    pub fn renew(&mut self, expires_at: f64, now: f64) {
        let live = matches!(self.state, TxState::Armed | TxState::Scheduled | TxState::Transmitting);
        if let Some(auth) = self.auth.as_mut().filter(|a| live && a.expires_at > now) {
            auth.expires_at = expires_at.min(now + MAX_AUTHORISATION_S);
        }
    }

    /// When the queued transmission is due to start.
    pub fn scheduled_start(&self) -> Option<f64> {
        self.job.as_ref().map(|j| j.start_at)
    }

    pub fn authorised_until(&self) -> Option<f64> {
        self.auth.as_ref().map(|a| a.expires_at)
    }

    /// Every rule that must hold both when scheduling and at the instant of keying.
    fn check(&self, job: &Job, c: &Conditions) -> Result<(), StationError> {
        if c.replay && !job.memory {
            return Err(refuse(
                "tx_replay",
                "Close the recording to transmit; only voice memories are sent.",
            ));
        }
        let Some(auth) = self.auth.as_ref() else {
            return Err(refuse("tx_not_armed", "Transmit is not armed."));
        };
        if c.now >= auth.expires_at {
            return Err(refuse("tx_expired", "The transmit authorization has expired."));
        }
        if c.active_mode.as_deref() != Some(auth.mode_id.as_str()) {
            return Err(refuse("tx_mode", "Armed for a different mode."));
        }
        let offset = |hz: f64| auth.dial_hz.saturating_add_signed(hz as i64 + c.tx_shift_hz);
        let low = offset(job.audio_low_hz.floor());
        let high = offset(job.audio_high_hz.ceil());
        let band = shackstack_domain::bands::band_of(low);
        if band.is_none() || band != shackstack_domain::bands::band_of(high) {
            return Err(refuse("tx_frequency", "The signal would fall outside the band."));
        }
        if job.duration() > job.limit_s.min(HARD_MAX_TX_S) || job.samples.is_empty() {
            return Err(refuse("tx_duration", "Transmission is longer than the limit."));
        }
        if let Some(dial) = c.rig_dial_hz {
            if dial.abs_diff(auth.dial_hz) > 10 {
                return Err(refuse("tx_rig", "The radio is not on the authorized frequency."));
            }
        }
        if let Some(problem) = &c.interlock {
            return Err(refuse("tx_interlock", problem.clone()));
        }
        if let Some(problem) = &c.mode_problem {
            return Err(refuse("tx_rig", problem.clone()));
        }
        if c.rig_ptt == Some(true) {
            return Err(refuse("tx_rig", "The radio already reports PTT on."));
        }
        Ok(())
    }

    pub fn schedule(&mut self, job: Job, c: &Conditions) -> Result<(), StationError> {
        match self.state {
            TxState::Armed | TxState::Scheduled => {}
            TxState::ReceiveOnly => return Err(refuse("tx_unavailable", "No transmitter is connected.")),
            _ => return Err(refuse("tx_not_armed", "Transmit is not armed.")),
        }
        self.check(&job, c)?;
        if c.now > job.latest_start() {
            return Err(refuse("tx_late", "That start time has passed."));
        }
        self.detail = format!("Scheduled: {}", job.message);
        self.job = Some(job);
        self.state = TxState::Scheduled;
        Ok(())
    }

    /// Keys now for live voice. Every rule for a scheduled job applies, and the
    /// same hard time limit and watchdog end it.
    pub fn begin_live(&mut self, low_hz: f64, high_hz: f64, c: &Conditions) -> Result<(), StationError> {
        if self.state != TxState::Armed {
            return Err(refuse("tx_not_armed", "Arm transmit first."));
        }
        let job = Job {
            message: "live voice".into(),
            samples: vec![0.0],
            sample_rate: 1,
            start_at: c.now,
            audio_low_hz: low_hz,
            audio_high_hz: high_hz,
            slotted: false,
            late_s: 0.0,
            limit_s: MAX_TX_S,
            memory: false,
        };
        self.check(&job, c)?;
        let Some(sink) = self.sink.as_mut() else {
            return Err(refuse("tx_unavailable", "No transmitter is connected."));
        };
        if let Err(e) = sink.key() {
            let reason = format!("Transmit failed: {e}.");
            self.halt(&reason);
            return Err(refuse("tx_failed", reason));
        }
        self.ends_at = c.now + MAX_TX_S;
        self.live_until = c.now;
        self.state = TxState::Transmitting;
        self.detail = "Transmitting: live voice".into();
        self.job = Some(job);
        self.live = true;
        Ok(())
    }

    /// Says what the current live transmission is, for the status line.
    pub fn name_live(&mut self, name: &str) {
        if let Some(job) = self.job.as_mut().filter(|_| self.live) {
            job.message = name.into();
            self.detail = format!("Transmitting: {name}");
        }
    }

    pub fn feed_live(&mut self, samples: &[f32], sample_rate: u32) {
        if !self.live || self.state != TxState::Transmitting {
            return;
        }
        let now = self.last_tick.unwrap_or(self.live_until);
        self.live_until = self.live_until.max(now) + samples.len() as f64 / f64::from(sample_rate.max(1));
        if let Some(Err(e)) = self.sink.as_mut().map(|s| s.live(samples, sample_rate)) {
            self.halt(&format!("Stopped: {e}."));
        }
    }

    /// `drain` keeps PTT on until audio already queued has played, for digital
    /// voice whose last frames and end marker must go out. Plain speech releases
    /// at once.
    pub fn end_live(&mut self, drain: bool) {
        if self.live && self.state == TxState::Transmitting {
            // Releasing now would cut off audio still queued, such as a digital
            // voice end marker. Stay keyed until it has played, never past the limit.
            let queued = self.sink.as_ref().filter(|s| drain && s.radiates()).zip(self.last_tick);
            let drained = queued.map(|(sink, now)| (now, self.live_until + sink.tail_s()));
            match drained {
                Some((now, until)) if until > now + 0.05 => self.ends_at = self.ends_at.min(until),
                _ => self.finish(),
            }
        }
        self.live = false;
    }

    /// Cancels a transmission that has not started; authorisation is kept.
    pub fn unschedule(&mut self) {
        if self.state == TxState::Scheduled {
            self.job = None;
            self.state = TxState::Armed;
            self.detail = "Armed.".into();
        }
    }

    pub fn tick(&mut self, c: &Conditions) {
        // A clock that jumps invalidates every deadline.
        let jumped = self.last_tick.is_some_and(|last| c.now < last - 1.0 || c.now > last + 5.0);
        self.last_tick = Some(c.now);
        let busy = matches!(self.state, TxState::Armed | TxState::Scheduled | TxState::Transmitting);
        if jumped && busy {
            self.halt("Stopped: the clock jumped.");
            return;
        }
        match self.state {
            TxState::Scheduled => self.start_if_due(c),
            TxState::Transmitting => {
                let expired = self.auth.as_ref().is_none_or(|a| c.now >= a.expires_at);
                if let Some(Err(e)) = self.sink.as_mut().map(|s| s.health()) {
                    self.halt(&format!("Stopped: {e}."));
                } else if let Some(problem) = &c.interlock {
                    self.halt(&format!("Stopped: {problem}"));
                } else if c.now >= self.ends_at + WATCHDOG_S {
                    self.halt("Stopped by the watchdog.");
                } else if c.now >= self.ends_at {
                    self.finish();
                } else if expired {
                    self.halt("Stopped: authorization expired.");
                }
            }
            TxState::Armed if self.auth.as_ref().is_none_or(|a| c.now >= a.expires_at) => {
                self.halt("Disarmed: authorization expired.");
            }
            _ => {}
        }
    }

    fn start_if_due(&mut self, c: &Conditions) {
        let Some(mut job) = self.job.take() else { return };
        if c.now < job.start_at {
            self.job = Some(job);
            return;
        }
        if c.now > job.latest_start() {
            self.state = TxState::Armed;
            self.detail = "Missed the slot; nothing was sent.".into();
            return;
        }
        if let Err(e) = self.check(&job, c) {
            self.halt(&format!("Not sent: {e}"));
            return;
        }
        let Some(sink) = self.sink.as_mut() else { return };
        job.join_late(c.now);
        if let Err(e) = sink.key().and_then(|()| sink.play(&job.samples, job.sample_rate)) {
            self.halt(&format!("Transmit failed: {e}."));
            return;
        }
        self.ends_at = c.now + job.duration() + sink.tail_s();
        self.state = TxState::Transmitting;
        self.detail = format!("Transmitting: {}", job.message);
        self.job = Some(job);
    }

    fn finish(&mut self) {
        self.live = false;
        let job = self.job.take();
        match self.sink.as_mut().map(|s| s.unkey()) {
            Some(Ok(())) => {
                self.state = TxState::Armed;
                if let Some(job) = job {
                    self.detail = format!("Sent: {}", job.message);
                    self.sent.push(job.message);
                }
            }
            Some(Err(e)) => self.fault(&e),
            None => {}
        }
    }

    fn fault(&mut self, error: &str) {
        self.state = TxState::Fault;
        self.auth = None;
        self.job = None;
        self.detail = format!("PTT release UNCONFIRMED ({error}). Unkey at the radio or remove power.");
    }

    /// Release, clear authorisation, and say why.
    fn halt(&mut self, reason: &str) {
        // An authorisation merely running out is not a fault.
        self.tripped |= !reason.starts_with("Disarmed:");
        self.stop();
        if self.state == TxState::Disarmed {
            self.detail = reason.to_string();
        }
    }

    /// Housekeeping on session changes: not reported as an operator stop.
    pub fn disarm(&mut self) {
        if self.sink.is_some() && self.state != TxState::Disarmed {
            self.stop();
        }
    }

    /// Always attempts release and always clears authorisation.
    pub fn stop(&mut self) -> TxStatus {
        self.live = false;
        self.job = None;
        self.auth = None;
        self.sent.clear();
        match self.sink.as_mut().map(|s| s.unkey()) {
            None => {
                self.state = TxState::ReceiveOnly;
                self.detail = "Stop acknowledged: no transmitter connected, nothing was keyed.".into();
            }
            Some(Ok(())) if self.state != TxState::Fault => {
                self.state = TxState::Disarmed;
                self.detail = "Stopped; release confirmed. Disarmed.".into();
            }
            Some(Ok(())) => {}
            Some(Err(e)) => self.fault(&e),
        }
        self.status()
    }
}

/// Writes each transmission to a WAV file. Nothing is keyed and nothing radiates.
pub struct TestSink {
    dir: std::path::PathBuf,
    count: u32,
    /// Live audio, written out when the transmission ends.
    speech: Vec<f32>,
    speech_rate: u32,
}

impl TestSink {
    pub fn new(dir: std::path::PathBuf) -> Self {
        Self { dir, count: 0, speech: Vec::new(), speech_rate: 0 }
    }
}

impl TxSink for TestSink {
    fn describe(&self) -> String {
        "Test file (no RF)".into()
    }

    fn key(&mut self) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())
    }

    fn play(&mut self, samples: &[f32], sample_rate: u32) -> Result<(), String> {
        self.count += 1;
        let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%3f");
        let path = self.dir.join(format!("tx-{stamp}-{}.wav", self.count));
        shackstack_dsp::save_wav(&path, samples, sample_rate).map_err(|e| e.to_string())
    }

    fn live(&mut self, samples: &[f32], sample_rate: u32) -> Result<(), String> {
        self.speech.extend_from_slice(samples);
        self.speech_rate = sample_rate;
        Ok(())
    }

    fn unkey(&mut self) -> Result<(), String> {
        if self.speech.is_empty() {
            return Ok(());
        }
        let speech = std::mem::take(&mut self.speech);
        self.play(&speech, self.speech_rate)
    }
}
