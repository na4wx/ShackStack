//! Engine side of transmitting: gathers conditions, turns operator intents
//! into coordinator jobs, drives exchanges and logs completed contacts.

use crate::tx::{Authorisation, Conditions, Job, TestSink, MAX_TX_S};
use crate::Station;
use shackstack_domain::module::{Exchange, Picture, Prepared};
use shackstack_domain::protocol::{NewContact, StationError, TxState};

/// Sample rate of generated audio.
const TX_RATE: u32 = 12_000;

pub(crate) struct Running {
    pub exchange: Box<dyn Exchange>,
    pub audio_hz: f64,
    /// 0 = even slots, 1 = odd.
    pub parity: u8,
    pub started_at: f64,
    pub logged: bool,
}

/// Start of the transmission in the slot of the requested parity that is running, if it began no more than
/// `late_s` ago, or else in the next one.
fn next_slot(now: f64, slot_s: f64, offset_s: f64, parity: u8, late_s: f64) -> f64 {
    let mut index = ((now - offset_s - late_s) / slot_s).ceil() as i64;
    if index.rem_euclid(2) != i64::from(parity % 2) {
        index += 1;
    }
    index as f64 * slot_s + offset_s
}

/// How long before a scheduled start the decoder is waited for.
const DECODE_MARGIN_S: f64 = 0.25;

impl Station {
    /// System time corrected by the last clock check.
    pub(crate) fn utc(&self) -> f64 {
        (self.clock)() + self.clock_status.as_ref().map_or(0.0, |c| c.offset_s)
    }

    pub(crate) fn conditions(&self) -> Conditions {
        let now = self.utc();
        let rig = self.rig.as_ref().map(|r| &r.status).filter(|r| r.connected);
        let wanted = self
            .active
            .as_ref()
            .and_then(|a| self.registry.radio_mode(&a.id))
            .and_then(shackstack_rig::control::Mode::parse);
        // The radio's mode matters only when the output is the radio.
        let mode_problem = rig
            .and_then(|r| r.mode.as_deref())
            .zip(wanted)
            .filter(|(reported, wanted)| self.tx.status().radiates && !wanted.accepts(reported))
            .map(|(reported, _)| format!("The radio is in {reported}; use Tune to set the right mode."));
        let fm = rig.and_then(|r| r.mode.as_deref()).is_some_and(|m| m.contains("FM"));
        Conditions {
            tx_shift_hz: if fm { self.tx_shift_hz } else { 0 },
            mode_problem,
            interlock: self.interlock(),
            now,
            replay: self.source.as_ref().is_some_and(|s| !s.info.live),
            callsign: self.profile.callsign.clone(),
            active_mode: self.active.as_ref().map(|a| a.id.clone()),
            rig_dial_hz: rig.and_then(|r| r.dial_hz),
            rig_ptt: rig.and_then(|r| r.ptt),
        }
    }

    pub(crate) fn arm_test(&mut self, dial_hz: u64, minutes: u32) -> Result<(), StationError> {
        let mode_id = self
            .active
            .as_ref()
            .map(|a| a.id.clone())
            .filter(|id| self.registry.can_transmit(id))
            .ok_or_else(|| StationError::new("tx_mode", "The current mode is receive only."))?;
        let c = self.conditions();
        if c.replay {
            return Err(StationError::new("tx_replay", "Close the recording to use the test file."));
        }
        // Always a fresh test sink, so this can never leave the radio attached.
        self.tx.disarm();
        self.tx.attach(Box::new(TestSink::new(self.data_dir.join("tx-test"))))?;
        let expires_at = c.now + f64::from(minutes.clamp(1, 15)) * 60.0;
        self.tx.arm(Authorisation { mode_id, dial_hz, expires_at }, &c)
    }

    /// `message` is text, or for voice modes the name of a stored recording.
    fn prepare(&mut self, message: &str, audio_hz: f64) -> Result<Prepared, StationError> {
        let id = self.active.as_ref().map(|a| a.id.clone()).unwrap_or_default();
        let settings = self.settings_for(&id);
        let clips = self.registry.has_capability(&id, "voice_clips");
        let audio = if clips { Some(self.load_clip(message)?) } else { None };
        let entry =
            self.registry.get_mut(&id).ok_or_else(|| StationError::new("tx_mode", "No mode selected."))?;
        match audio {
            Some(audio) => entry.provider.prepare_clip(message, &audio.samples, audio.sample_rate),
            None => entry.provider.prepare(message, audio_hz, TX_RATE, &settings),
        }
        .map_err(|e| StationError::new("tx_message", e.to_string()))
    }

    /// Queues `message` for the next suitable slot (or immediately if unslotted).
    pub(crate) fn transmit_message(
        &mut self,
        message: &str,
        audio_hz: f64,
        parity: u8,
    ) -> Result<(), StationError> {
        let prepared = self.prepare(message, audio_hz)?;
        self.schedule_prepared(prepared, audio_hz, parity)
    }

    /// Schedules a line at the next period of either parity and returns the text
    /// the coordinator will report as sent.
    pub(crate) fn transmit_soonest(&mut self, message: &str, audio_hz: f64) -> Result<String, StationError> {
        let prepared = self.prepare(message, audio_hz)?;
        let parity = prepared.slot_s.map_or(0, |slot| {
            (((self.utc() - prepared.start_offset_s) / slot).ceil() as i64).rem_euclid(2) as u8
        });
        let sent = prepared.message.clone();
        self.schedule_prepared(prepared, audio_hz, parity)?;
        Ok(sent)
    }

    /// Schedules one burst of a link's own audio, at once.
    pub(crate) fn transmit_burst(
        &mut self,
        message: String,
        samples: Vec<f32>,
        sample_rate: u32,
        (low, high): (f64, f64),
    ) -> Result<(), StationError> {
        let prepared = Prepared {
            message,
            samples,
            sample_rate,
            slot_s: None,
            start_offset_s: 0.0,
            bandwidth_hz: high - low,
            occupied_hz: Some((low, high)),
        };
        self.schedule_prepared(prepared, low, 0)
    }

    /// Queues a picture in the active picture mode.
    pub(crate) fn transmit_picture(&mut self, picture: &Picture) -> Result<(), StationError> {
        let size = picture.width as usize * picture.height as usize * 3;
        if size == 0 || size != picture.rgb.len() || picture.width.max(picture.height) > 2048 {
            return Err(StationError::new("tx_message", "That is not a usable picture."));
        }
        let id = self.active.as_ref().map(|a| a.id.clone()).unwrap_or_default();
        let entry =
            self.registry.get_mut(&id).ok_or_else(|| StationError::new("tx_mode", "No mode selected."))?;
        let prepared = entry
            .provider
            .prepare_image(picture)
            .map_err(|e| StationError::new("tx_message", e.to_string()))?;
        // Pictures sit where the mode puts them; 1900 Hz is the SSTV and fax centre.
        self.schedule_prepared(prepared, 1_900.0, 0)
    }

    pub(crate) fn schedule_prepared(
        &mut self,
        prepared: Prepared,
        audio_hz: f64,
        parity: u8,
    ) -> Result<(), StationError> {
        // The status must reflect a release made a moment ago.
        if let Some(rig) = self.rig.as_mut() {
            rig.poll();
        }
        let c = self.conditions();
        let slotted = prepared.slot_s.is_some();
        let (low, high) = prepared
            .occupied_hz
            .unwrap_or((audio_hz - prepared.bandwidth_hz / 2.0, audio_hz + prepared.bandwidth_hz));
        // On lower sideband, audio appears below the dial.
        let id = self.active.as_ref().map(|a| a.id.clone()).unwrap_or_default();
        let inverted = prepared.occupied_hz.is_none() && self.registry.radio_mode(&id) == Some("data-lsb");
        let (low, high) = if inverted { (-high, -low) } else { (low, high) };
        let provider = self.registry.get_mut(&id).map(|e| &e.provider);
        let limit_s = provider.and_then(|p| p.max_transmit_s()).unwrap_or(MAX_TX_S);
        let late_s = provider.filter(|_| slotted).map_or(0.0, |p| p.late_start_s());
        let start_at = prepared
            .slot_s
            .map_or(c.now, |slot| next_slot(c.now, slot, prepared.start_offset_s, parity, late_s));
        let job = Job {
            limit_s,
            memory: self.registry.has_capability(&id, "voice_clips"),
            message: prepared.message,
            samples: prepared.samples,
            sample_rate: prepared.sample_rate,
            start_at,
            audio_low_hz: low,
            audio_high_hz: high,
            slotted,
            late_s,
        };
        self.tx.schedule(job, &c)
    }

    pub(crate) fn start_exchange(
        &mut self,
        partner: Option<String>,
        audio_hz: f64,
        parity: u8,
    ) -> Result<(), StationError> {
        if self.tx.state() != TxState::Armed {
            return Err(StationError::new(
                "tx_not_armed",
                "Connect the radio and choose its audio in Settings.",
            ));
        }
        let exchange = self.new_exchange(partner.as_deref())?;
        self.begin_exchange(exchange, audio_hz, parity)
    }

    /// The active mode's exchange, in the contest form when a contest is set.
    pub(crate) fn new_exchange(&mut self, partner: Option<&str>) -> Result<Box<dyn Exchange>, StationError> {
        let id = self.active.as_ref().map(|a| a.id.clone()).unwrap_or_default();
        let (call, grid) = (self.profile.callsign.clone(), self.profile.grid.clone());
        let contest = self.operating.contest.contest.clone();
        let none = || StationError::new("tx_mode", "This mode has no guided exchange.");
        let entry = self.registry.get_mut(&id).ok_or_else(none)?;
        if contest.is_empty() {
            return entry.provider.exchange(&call, &grid, partner).ok_or_else(none);
        }
        entry
            .provider
            .contest_exchange(&contest, &call, &grid, partner)
            .map_err(|e| StationError::new("tx_mode", e.to_string()))
    }

    /// Queues the first message of `exchange` and lets it run.
    pub(crate) fn begin_exchange(
        &mut self,
        exchange: Box<dyn Exchange>,
        audio_hz: f64,
        parity: u8,
    ) -> Result<(), StationError> {
        let _ = self.set_repeat(None);
        let message = exchange.next_message().unwrap_or_default();
        self.transmit_message(&message, audio_hz, parity)?;
        self.exchange = Some(Running { exchange, audio_hz, parity, started_at: self.utc(), logged: false });
        Ok(())
    }

    /// Feeds a received message to the running exchange.
    pub(crate) fn exchange_heard(&mut self, message: &str, snr_db: Option<f32>) {
        let Some(running) = self.exchange.as_mut() else { return };
        if running.exchange.heard(message, snr_db) {
            // Replace a queued repeat with the next step.
            self.tx.unschedule();
        }
    }

    /// Before a guided exchange keys, finishes any decode still running: the
    /// answer in it replaces the queued repeat.
    fn hear_before_keying(&mut self) {
        let now = self.utc();
        let start = self.tx.scheduled_start().filter(|start| now >= start - DECODE_MARGIN_S);
        // One the operator began after the slot did has nothing to wait for: it must start at once.
        if start.zip(self.exchange.as_ref()).is_some_and(|(start, running)| running.started_at <= start) {
            self.guarded(|session| session.settle());
            self.drain_outputs();
        }
    }

    pub(crate) fn drive_tx(&mut self) {
        self.hear_before_keying();
        let c = self.conditions();
        // A test file keeps the time the operator gave it.
        let running = self.tx.status().radiates && (self.exchange.is_some() || self.operating.link.is_some());
        if running && self.tx.authorised_until().is_some_and(|until| until - c.now < 60.0) {
            self.tx.renew(c.now + crate::tx::MAX_AUTHORISATION_S, c.now);
        }
        self.tx.tick(&c);
        if self.tx.take_tripped() {
            self.callers.auto = None;
            let automatic = self.automation_on();
            self.halt_operating();
            if automatic {
                self.notice = Some(format!("Automatic sending switched off. {}", self.tx.status().detail));
            }
        }
        let sent = self.tx.take_sent();
        self.automatic_sent(&sent);
        for message in &sent {
            self.sent.push_back(message.clone());
            if self.sent.len() > 20 {
                self.sent.pop_front();
            }
        }
        if let Some(running) = self.exchange.as_mut() {
            for _ in &sent {
                running.exchange.sent();
            }
        }
        if self.tx.state() == TxState::Disarmed || self.tx.state() == TxState::Fault {
            // Disarming ends the exchange; it never resumes by itself.
            if self.exchange.as_ref().is_some_and(|r| !r.exchange.summary().complete) {
                self.exchange = None;
            }
        }
        self.log_completed();
        self.work_next();
        let next = self
            .exchange
            .as_ref()
            .filter(|_| self.tx.state() == TxState::Armed)
            .and_then(|r| Some((r.exchange.next_message()?, r.audio_hz, r.parity)));
        if let Some((message, audio_hz, parity)) = next {
            if let Err(e) = self.transmit_message(&message, audio_hz, parity) {
                self.exchange = None;
                self.notice = Some(format!("Exchange stopped: {e}"));
                self.tx.disarm();
            }
        }
    }

    fn log_completed(&mut self) {
        let dial = self.tx.authorised_dial();
        let mode = self.active.as_ref().map_or("", |a| a.id.rsplit('.').next().unwrap_or(""));
        let mode = mode.to_ascii_uppercase();
        let Some(running) = self.exchange.as_mut().filter(|r| !r.logged) else { return };
        let summary = running.exchange.summary();
        if !summary.complete {
            return;
        }
        running.logged = true;
        let (Some(call), Some(dial)) = (summary.partner, dial) else { return };
        // What the radio sent happened on the air; a test file did not.
        let on_air = self.tx.status().radiates;
        let start = chrono::DateTime::from_timestamp(running.started_at as i64, 0);
        let contact = NewContact {
            call,
            start_utc: start.map(|t| t.format("%Y-%m-%dT%H:%M:%S").to_string()).unwrap_or_default(),
            band: shackstack_domain::bands::band_of(dial).unwrap_or_default().into(),
            freq_hz: dial + running.audio_hz as u64,
            mode,
            rst_sent: summary.sent_report.unwrap_or_default(),
            rst_rcvd: summary.received_report.unwrap_or_default(),
            grid: summary.partner_grid.unwrap_or_default(),
            notes: if on_air {
                "Logged automatically.".into()
            } else {
                "Automatic log from a test-sink exchange.".into()
            },
        };
        // In a grid contest the grids are the exchange.
        let mine = self.profile.grid.get(..4).unwrap_or_default().to_ascii_uppercase();
        let fields = self.contest_fields(&mine, &contact.grid);
        let activation = self.activation_fields().unwrap_or_default();
        let log = self.log(!on_air);
        let saved = if fields.is_empty() {
            log.save_with(&contact, &activation)
        } else {
            log.save_without_reports(&contact, &[fields, activation].concat())
        };
        self.notice = Some(match saved {
            Ok(saved) if on_air => format!("Logged {}.", saved.contact.call),
            Ok(saved) => format!("Logged {} (practice).", saved.contact.call),
            Err(e) => format!("Contact with {} not logged: {e}", contact.call),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::next_slot;

    #[test]
    fn slot_parity_and_offset() {
        // 120.0 is slot 8 (even) of a 15 s cycle.
        assert_eq!(next_slot(120.0, 15.0, 0.5, 0, 0.0), 120.5);
        assert_eq!(next_slot(120.6, 15.0, 0.5, 0, 0.0), 150.5);
        assert_eq!(next_slot(120.0, 15.0, 0.5, 1, 0.0), 135.5);
        assert_eq!(next_slot(7.0, 7.5, 0.5, 1, 0.0), 8.0);
        // Joined late while enough is left, but never in the other station's slot.
        assert_eq!(next_slot(123.0, 15.0, 0.5, 0, 5.0), 120.5);
        assert_eq!(next_slot(125.6, 15.0, 0.5, 0, 5.0), 150.5);
        assert_eq!(next_slot(123.0, 15.0, 0.5, 1, 5.0), 135.5);
        assert_eq!(next_slot(120.1, 15.0, 0.5, 0, 5.0), 120.5);
    }

    /// Claims to radiate; keys and plays nothing.
    struct Pretend;

    impl crate::tx::TxSink for Pretend {
        fn describe(&self) -> String {
            "pretend radio".into()
        }
        fn key(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn play(&mut self, _: &[f32], _: u32) -> Result<(), String> {
            Ok(())
        }
        fn unkey(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn radiates(&self) -> bool {
            true
        }
    }

    struct Finished;

    impl shackstack_domain::module::Exchange for Finished {
        fn next_message(&self) -> Option<String> {
            None
        }
        fn sent(&mut self) {}
        fn heard(&mut self, _: &str, _: Option<f32>) -> bool {
            false
        }
        fn summary(&self) -> shackstack_domain::module::ExchangeSummary {
            shackstack_domain::module::ExchangeSummary {
                partner: Some("N0CALL".into()),
                sent_report: Some("-05".into()),
                received_report: Some("-07".into()),
                complete: true,
                ..Default::default()
            }
        }
    }

    #[test]
    fn a_contact_made_on_air_goes_to_the_live_log() {
        use crate::tx::{Authorisation, Coordinator};
        let dir = std::env::temp_dir().join(format!("shackstack-onair-{}", std::process::id()));
        let registry = crate::Registry::new(shackstack_builtins::providers()).unwrap();
        let mut station = crate::Station::new(registry, dir.clone(), dir.join("none")).unwrap();
        station.profile.callsign = "N0CALL".into();
        let select = shackstack_domain::protocol::Command::SelectModule { id: "shackstack.mode.ft8".into() };
        station.handle(select).unwrap();
        station.tx = Coordinator::with_sink(Box::new(Pretend));
        let c = station.conditions();
        let auth = Authorisation {
            mode_id: "shackstack.mode.ft8".into(),
            dial_hz: 14_074_000,
            expires_at: c.now + 60.0,
        };
        station.tx.arm(auth, &c).unwrap();
        station.exchange = Some(super::Running {
            exchange: Box::new(Finished),
            audio_hz: 1_500.0,
            parity: 0,
            started_at: c.now,
            logged: false,
        });
        station.log_completed();
        assert_eq!(station.log(false).list("").unwrap().len(), 1);
        assert!(station.log(true).list("").unwrap().is_empty());
        std::fs::remove_dir_all(dir).ok();
    }
}
