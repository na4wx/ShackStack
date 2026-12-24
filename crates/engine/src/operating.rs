//! Operating automation: the contest setting and its logging, APRS
//! acknowledgements, and the station assistant's queue of automatic replies and
//! heartbeats.
//!
//! Nothing here keys. Automatic text goes through the same `prepare` and
//! coordinator checks as typed text, only while the operator's arm lasts, and
//! STOP TX switches the automation off.

use crate::Station;
use shackstack_domain::module::Output;
use shackstack_domain::operating::{
    Action, Assistant, AssistantSettings, ContestSetting, Held, Incoming, OperatingStatus, StationFacts,
};
use shackstack_domain::protocol::{Contact, MessageState, NewContact, Repeat, StationError, TxState};
use shackstack_mode_packet::{acknowledgement, ax25};
use std::collections::VecDeque;

const CONTEST: &str = "station.contest";
const ASSISTANT: &str = "station.assistant";
/// Automatic replies waiting at once; more are dropped.
const QUEUE: usize = 5;
/// A reply older than this is no longer wanted.
const STALE_S: f64 = 300.0;
const MIN_HEARTBEAT: u32 = 5;
const MAX_HEARTBEAT: u32 = 240;

struct Queued {
    line: String,
    delivers: Option<u64>,
    at: f64,
}

#[derive(Default)]
pub(crate) struct State {
    pub contest: ContestSetting,
    settings: AssistantSettings,
    /// The mode family the assistant belongs to, and its memory.
    assistant: Option<(String, Box<dyn Assistant>)>,
    /// Signal report of the latest decode, which precedes the message it ends.
    snr_db: Option<f32>,
    queue: VecDeque<Queued>,
    /// The automatic message given to the coordinator, and what it delivers.
    in_flight: Option<(String, Option<u64>)>,
    heartbeat_at: f64,
    /// A message sent again and again while the operator leaves it on (CQ, beacon).
    repeat: Option<Repeat>,
    /// When it next goes out; unset while one is waiting to be sent or being sent.
    repeat_at: Option<f64>,
    pub link: Option<crate::link::Session>,
    pub net: Option<crate::net::Session>,
}

/// Time to listen between repeats.
const MIN_REPEAT_S: u32 = 5;
const MAX_REPEAT_S: u32 = 14_400;

fn fail(message: impl Into<String>) -> StationError {
    StationError::new("operating", message)
}

fn printable(text: &str, most: usize) -> bool {
    text.len() <= most && text.bytes().all(|b| b == b' ' || b.is_ascii_graphic())
}

impl Station {
    pub(crate) fn restore_operating(&mut self) -> Result<(), StationError> {
        if let Some(text) = self.kv().load_draft(CONTEST)? {
            self.operating.contest = serde_json::from_str(&text).unwrap_or_default();
        }
        let stored = self.kv().load_draft(ASSISTANT)?.and_then(|t| serde_json::from_str(&t).ok());
        self.operating.settings = stored.unwrap_or_default();
        // Never switched on by a restart.
        self.operating.settings.auto_reply = false;
        self.operating.settings.relay = false;
        self.operating.settings.heartbeat_minutes = 0;
        Ok(())
    }

    pub(crate) fn operating_status(&self) -> OperatingStatus {
        OperatingStatus {
            contest: self.operating.contest.clone(),
            assistant: self.operating.settings.clone(),
            queued: self.operating.queue.front().map(|q| q.line.clone()),
            link: self.operating.link.as_ref().map(|l| l.status.clone()),
            net: self.net_status(),
        }
    }

    pub(crate) fn set_contest(&mut self, mut setting: ContestSetting) -> Result<(), StationError> {
        setting.contest = setting.contest.trim().to_ascii_uppercase();
        setting.exchange = setting.exchange.trim().to_ascii_uppercase();
        setting.next_serial = setting.next_serial.clamp(1, 999_999);
        if !setting.contest.is_empty() {
            let known = shackstack_services::cabrillo::find(&setting.contest);
            setting.contest = known.ok_or_else(|| fail("Unknown contest."))?.id.to_string();
            if setting.exchange.is_empty() || !printable(&setting.exchange, 40) {
                return Err(fail("Give what you send after the report, up to 40 characters."));
            }
        }
        let text = serde_json::to_string(&setting).map_err(|e| fail(e.to_string()))?;
        self.kv().save_draft(CONTEST, &text)?;
        self.operating.contest = setting;
        Ok(())
    }

    /// The ADIF fields of a contact made in the current contest.
    pub(crate) fn contest_fields(&self, sent: &str, received: &str) -> Vec<(String, String)> {
        let contest = &self.operating.contest;
        if contest.contest.is_empty() {
            return Vec::new();
        }
        let mut fields = vec![("CONTEST_ID".to_string(), contest.contest.clone())];
        fields.push(("STX_STRING".into(), sent.to_string()));
        let received = received.trim().to_ascii_uppercase();
        if !received.is_empty() {
            if received.bytes().all(|b| b.is_ascii_digit()) {
                fields.push(("SRX".into(), received.clone()));
            }
            fields.push(("SRX_STRING".into(), received));
        }
        fields
    }

    /// Logs a contact, with the contest exchange while a contest is running.
    pub(crate) fn log_contact(
        &mut self,
        contact: &NewContact,
        received: &str,
        practice: bool,
    ) -> Result<Contact, StationError> {
        if !printable(received.trim(), 60) {
            return Err(fail("The received exchange is up to 60 plain characters."));
        }
        let mut fields = self.activation_fields()?;
        let contest = self.operating.contest.clone();
        fields.extend(self.contest_fields(&contest.sent_exchange(), received));
        let serial = !contest.contest.is_empty() && contest.exchange.contains('#');
        if serial {
            fields.push(("STX".into(), contest.next_serial.to_string()));
        }
        let saved = self.log(practice).save_with(contact, &fields)?;
        if serial {
            self.set_contest(ContestSetting { next_serial: contest.next_serial + 1, ..contest })?;
        }
        Ok(saved)
    }

    pub(crate) fn set_assistant(&mut self, mut s: AssistantSettings) -> Result<(), StationError> {
        s.info = s.info.trim().to_ascii_uppercase();
        s.status = s.status.trim().to_ascii_uppercase();
        for list in [&mut s.allow, &mut s.block] {
            *list = list.iter().map(|c| c.trim().to_ascii_uppercase()).filter(|c| !c.is_empty()).collect();
            if list.len() > 100 || list.iter().any(|c| !printable(c, 16)) {
                return Err(fail("Up to 100 callsigns in each list."));
            }
        }
        if !printable(&s.info, 60) || !printable(&s.status, 60) {
            return Err(fail("INFO and STATUS are up to 60 plain characters."));
        }
        if s.heartbeat_minutes != 0 && !(MIN_HEARTBEAT..=MAX_HEARTBEAT).contains(&s.heartbeat_minutes) {
            return Err(fail("Heartbeats are 5 to 240 minutes apart, or 0 for none."));
        }
        if !(200.0..=2900.0).contains(&s.audio_hz) {
            return Err(fail("The audio frequency is 200-2900 Hz."));
        }
        if (s.auto_reply || s.heartbeat_minutes > 0) && self.profile.callsign.is_empty() {
            return Err(fail("Set your callsign first."));
        }
        if s.heartbeat_minutes != self.operating.settings.heartbeat_minutes {
            self.operating.heartbeat_at = self.utc() + f64::from(s.heartbeat_minutes) * 60.0;
        }
        if !s.auto_reply && s.heartbeat_minutes == 0 {
            self.operating.queue.clear();
        }
        let text = serde_json::to_string(&s).map_err(|e| fail(e.to_string()))?;
        self.kv().save_draft(ASSISTANT, &text)?;
        self.operating.settings = s;
        Ok(())
    }

    /// STOP TX: nothing automatic survives it.
    /// Whether the station is set to transmit by itself.
    pub(crate) fn automation_on(&self) -> bool {
        self.operating.settings.automatic() || self.operating.repeat.is_some()
    }

    pub(crate) fn repeat_status(&self) -> Option<Repeat> {
        self.operating.repeat.clone()
    }

    /// Switches repeating on, or off with `None`. The first one goes out at once.
    pub(crate) fn set_repeat(&mut self, repeat: Option<Repeat>) -> Result<(), StationError> {
        let Some(repeat) = repeat else {
            // What is queued is dropped; what is on the air finishes.
            if self.operating.repeat.take().is_some() {
                self.tx.unschedule();
            }
            return Ok(());
        };
        if !(MIN_REPEAT_S..=MAX_REPEAT_S).contains(&repeat.pause_s) {
            return Err(fail("Pause 5 seconds to 4 hours between sends."));
        }
        if repeat.message.trim().is_empty() {
            return Err(fail("There is nothing to repeat."));
        }
        self.ready_radio()?;
        // A message that cannot be sent is refused now rather than later.
        self.transmit_soonest(&repeat.message, repeat.audio_hz)?;
        self.operating.repeat = Some(repeat);
        self.operating.repeat_at = None;
        Ok(())
    }

    pub(crate) fn halt_operating(&mut self) {
        self.operating.repeat = None;
        // The queue is kept; working through it by itself is not.
        self.callers.auto = None;
        self.operating.queue.clear();
        self.operating.in_flight = None;
        self.operating.settings.auto_reply = false;
        self.operating.settings.relay = false;
        self.operating.settings.heartbeat_minutes = 0;
        self.close_link();
        self.halt_net("STOP TX was pressed.");
    }

    /// Gives the active mode's assistant to `call`, if it has one.
    fn with_assistant<T>(&mut self, call: impl FnOnce(&mut dyn Assistant) -> T) -> Option<T> {
        let id = self.active.as_ref()?.id.clone();
        let entry = self.registry.get_mut(&id)?;
        let family = entry.manifest.family.clone();
        if self.operating.assistant.as_ref().is_none_or(|a| a.0 != family) {
            self.operating.assistant = Some((family, entry.provider.assistant()?));
        }
        self.operating.assistant.as_mut().map(|a| call(a.1.as_mut()))
    }

    /// Only what is heard on the air now counts; recordings are never answered.
    fn on_the_air(&self) -> bool {
        self.source.as_ref().is_some_and(|s| s.live.is_some())
    }

    pub(crate) fn note_decode(&mut self, output: &Output) {
        let Output::Decode { snr_db, caller, .. } = output else { return };
        self.operating.snr_db = *snr_db;
        if let Some(caller) = caller.clone() {
            let now = self.utc();
            if self.on_the_air() {
                self.with_assistant(|a| a.noted(&caller, now));
            }
        }
    }

    /// A complete addressed message from the active mode.
    pub(crate) fn assist(&mut self, from: &str, to: &str, body: &str, transport: &str) {
        if !self.on_the_air() {
            return;
        }
        let held: Vec<Held> = self
            .messages()
            .unwrap_or_default()
            .into_iter()
            .filter(|m| m.state == MessageState::Held && m.transport == transport)
            .map(|m| Held { id: m.id, from: m.from, to: m.to, body: m.body })
            .collect();
        let (now, snr_db) = (self.utc(), self.operating.snr_db);
        let (call, grid) = (self.profile.callsign.clone(), self.profile.grid.clone());
        let settings = self.operating.settings.clone();
        let facts = StationFacts { my_call: &call, grid: &grid, settings: &settings, held: &held, now };
        let incoming = Incoming { from, to, body, snr_db };
        let actions = self.with_assistant(|a| a.heard(&incoming, &facts)).unwrap_or_default();
        let armed = matches!(self.tx.state(), TxState::Armed | TxState::Scheduled | TxState::Transmitting);
        for action in actions {
            match action {
                Action::Store { from, to, body } => {
                    if let Err(e) = self.hold_message(from, to, body, transport.to_string()) {
                        self.notice = Some(format!("Message not held: {e}"));
                    }
                }
                Action::Reply { line, delivers } => {
                    if armed && self.operating.queue.len() < QUEUE {
                        self.operating.queue.push_back(Queued { line, delivers, at: now });
                    }
                }
            }
        }
    }

    /// Marks a held message delivered once the answer carrying it has gone out.
    pub(crate) fn automatic_sent(&mut self, sent: &[String]) {
        let Some((message, delivers)) = self.operating.in_flight.clone() else { return };
        if !sent.contains(&message) {
            return;
        }
        self.operating.in_flight = None;
        if let Some(id) = delivers {
            if let Err(e) = self.mark_delivered(id) {
                self.notice = Some(e.message);
            }
        }
    }

    pub(crate) fn drive_automation(&mut self) {
        // Automatic sending that is switched on keeps the radio ready, on the
        // frequency it is now on. STOP switches it off.
        let settings = &self.operating.settings;
        if (settings.automatic() || self.operating.repeat.is_some())
            && self.exchange.is_none()
            && self.talk.is_none()
        {
            let dial = self.rig.as_ref().and_then(|r| r.status.dial_hz);
            let lapsing = self.tx.authorised_until().is_none_or(|until| until - self.utc() < 60.0);
            let moved = self.tx.authorised_dial() != dial;
            if matches!(self.tx.state(), TxState::Disarmed | TxState::ReceiveOnly)
                || (self.tx.state() == TxState::Armed && self.tx.status().radiates && (moved || lapsing))
            {
                // Refusals are shown when the operator sends something.
                let _ = self.ready_radio();
            }
        }
        let state = self.tx.state();
        if !matches!(state, TxState::Armed | TxState::Scheduled | TxState::Transmitting) {
            // A reply prepared under an earlier arm is never sent under a later one.
            self.operating.queue.clear();
            self.operating.in_flight = None;
            return;
        }
        if state != TxState::Armed || self.exchange.is_some() || self.talk.is_some() {
            return;
        }
        // Anything still in flight here was replaced or dropped, not sent.
        self.operating.in_flight = None;
        if self.operating.link.is_none() {
            if let Some(repeat) = self.operating.repeat.clone() {
                let now = self.utc();
                match self.operating.repeat_at {
                    // The pause is counted from the end of the last one.
                    None => self.operating.repeat_at = Some(now + f64::from(repeat.pause_s)),
                    Some(at) if now >= at => {
                        self.operating.repeat_at = None;
                        if let Err(e) = self.transmit_soonest(&repeat.message, repeat.audio_hz) {
                            self.operating.repeat = None;
                            self.notice = Some(format!("Repeating stopped: {e}"));
                        }
                    }
                    Some(_) => {}
                }
                return;
            }
        }
        if self.operating.link.is_some() || !self.on_the_air() {
            return;
        }
        let now = self.utc();
        let settings = self.operating.settings.clone();
        if settings.heartbeat_minutes > 0 && now >= self.operating.heartbeat_at {
            let (call, grid) = (self.profile.callsign.clone(), self.profile.grid.clone());
            let facts = StationFacts { my_call: &call, grid: &grid, settings: &settings, held: &[], now };
            if let Some(Some(line)) = self.with_assistant(|a| a.heartbeat(&facts)) {
                self.operating.queue.push_back(Queued { line, delivers: None, at: now });
                self.operating.heartbeat_at = now + f64::from(settings.heartbeat_minutes) * 60.0;
            }
        }
        // Only a mode with an assistant may send what one wrote.
        if self.operating.queue.is_empty() || self.with_assistant(|_| ()).is_none() {
            return;
        }
        let Some(next) = self.operating.queue.pop_front() else { return };
        if now - next.at > STALE_S {
            return;
        }
        match self.transmit_soonest(&next.line, settings.audio_hz) {
            Ok(message) => self.operating.in_flight = Some((message, next.delivers)),
            Err(e) => self.notice = Some(format!("Automatic reply not sent: {e}")),
        }
    }

    /// Sends the APRS acknowledgement the operator asked for.
    pub(crate) fn acknowledge(&mut self, id: u64, audio_hz: f64) -> Result<(), StationError> {
        let message = self
            .messages()?
            .into_iter()
            .find(|m| m.id == id && m.state == MessageState::Received && m.transport == "APRS")
            .ok_or_else(|| fail("No such APRS message."))?;
        if message.replayed {
            return Err(fail("That message came from a recording, not the air."));
        }
        let number = message.number.ok_or_else(|| fail("The sender did not ask for an acknowledgement."))?;
        let mode = self.active.as_ref().map(|a| a.id.clone()).unwrap_or_default();
        if !self.registry.has_capability(&mode, "aprs") {
            return Err(fail("Choose a packet mode to send the acknowledgement."));
        }
        let received = ax25::Frame {
            source: message.from,
            destination: "APRS".into(),
            path: Vec::new(),
            info: format!(":{:<9}:{}{{{number}", message.to, message.body).into_bytes(),
        };
        let line = acknowledgement(&received, &message.to)
            .ok_or_else(|| fail("That message cannot be acknowledged."))?;
        self.exchange = None;
        self.transmit_message(&line, audio_hz, 0)
    }
}
