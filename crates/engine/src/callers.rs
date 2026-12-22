//! Stations waiting to be worked in the modes with a guided exchange: those that called us while we
//! were busy, and those the operator picked. Working the next one by itself happens only while the
//! operator's switch is on, and STOP switches it off.

use crate::Station;
use shackstack_domain::module::Output;
use shackstack_domain::protocol::{Caller, StationError, TxState};

/// A station not heard again for this long has most likely moved on.
const STALE_S: f64 = 600.0;
const MOST: usize = 30;

#[derive(Default)]
pub(crate) struct Callers {
    pub list: Vec<Caller>,
    /// Work the next one when an exchange ends, at this audio frequency.
    pub auto: Option<f64>,
}

/// Hashed calls print in angle brackets.
fn bare(call: &str) -> &str {
    call.trim_start_matches('<').trim_end_matches('>')
}

fn is_grid(word: &str) -> bool {
    let b = word.as_bytes();
    word != "RR73"
        && b.len() == 4
        && b[..2].iter().all(|c| (b'A'..=b'R').contains(c))
        && b[2..].iter().all(u8::is_ascii_digit)
}

/// The parity to answer in: the opposite of the slot the message was heard in. `utc` is "HHMMSS"
/// with the half seconds of FT4 slots cut off.
fn answering_parity(utc: Option<&str>, period_s: f64) -> u8 {
    let seconds = utc
        .and_then(|u| Some(u.get(2..4)?.parse::<u32>().ok()? * 60 + u.get(4..6)?.parse::<u32>().ok()?))
        .unwrap_or(0);
    let slot = ((f64::from(seconds) + 1.0) / period_s).floor() as u64;
    1 - (slot % 2) as u8
}

impl Station {
    fn period_s(&mut self) -> f64 {
        let id = self.active.as_ref().map(|a| a.id.clone()).unwrap_or_default();
        self.registry.get_mut(&id).and_then(|e| e.manifest.period_s).unwrap_or(15.0)
    }

    /// What a decode says about one station: itself, or someone calling us.
    fn caller_in(&mut self, output: &Output) -> Option<(Caller, bool)> {
        let Output::Decode { utc, snr_db, caller, message, .. } = output else { return None };
        let words: Vec<&str> = message.split_whitespace().collect();
        let me = self.profile.callsign.clone();
        let to_me = !me.is_empty() && words.first().is_some_and(|w| bare(w) == me);
        let call = if to_me { words.get(1).map(|w| bare(w).to_string()) } else { caller.clone() }?;
        // A sign-off asks for nothing.
        if call.is_empty() || (to_me && words.get(2).is_some_and(|w| matches!(*w, "73" | "RR73" | "RRR"))) {
            return None;
        }
        let grid = words.last().filter(|w| is_grid(w)).map(|w| (*w).to_string());
        let parity = answering_parity(utc.as_deref(), self.period_s());
        let heard_at = self.utc();
        Some((Caller { call, grid, snr_db: *snr_db, message: message.clone(), parity, heard_at }, to_me))
    }

    /// Keeps the queue up to date from what is decoded.
    pub(crate) fn note_caller(&mut self, output: &Output) {
        let id = self.active.as_ref().map(|a| a.id.clone()).unwrap_or_default();
        if !self.registry.has_capability(&id, "exchange") {
            return;
        }
        let Some((heard, to_me)) = self.caller_in(output) else { return };
        let busy_with = self.exchange.as_ref().and_then(|r| r.exchange.summary().partner);
        if busy_with.as_deref() == Some(heard.call.as_str()) {
            return;
        }
        let now = heard.heard_at;
        let list = &mut self.callers.list;
        list.retain(|c| now - c.heard_at < STALE_S);
        let room = list.len() < MOST;
        match list.iter_mut().find(|c| c.call == heard.call) {
            // Keeps its place; a grid heard earlier is not lost.
            Some(known) => {
                let grid = heard.grid.clone().or_else(|| known.grid.take());
                *known = Caller { grid, ..heard };
            }
            // Only those calling us join by themselves.
            None if to_me && room => list.push(heard),
            None => {}
        }
    }

    /// From the queue, or else the latest thing heard from that station.
    fn find_caller(&mut self, call: &str) -> Result<Caller, StationError> {
        if let Some(known) = self.callers.list.iter().find(|c| c.call == call) {
            return Ok(known.clone());
        }
        let outputs: Vec<Output> = self.events.iter().rev().map(|e| e.output.clone()).collect();
        outputs
            .iter()
            .find_map(|o| self.caller_in(o).map(|(c, _)| c).filter(|c| c.call == call))
            .ok_or_else(|| StationError::new("queue", format!("{call} has not been heard.")))
    }

    pub(crate) fn queue_caller(&mut self, call: &str) -> Result<(), StationError> {
        let found = self.find_caller(call)?;
        if self.callers.list.iter().all(|c| c.call != call) && self.callers.list.len() < MOST {
            self.callers.list.push(found);
        }
        Ok(())
    }

    pub(crate) fn remove_caller(&mut self, call: Option<&str>) {
        match call {
            Some(call) => self.callers.list.retain(|c| c.call != call),
            None => self.callers.list.clear(),
        }
    }

    /// Starts the exchange with a station, at the step its last message asks for.
    pub(crate) fn work_caller(&mut self, call: &str, audio_hz: f64) -> Result<(), StationError> {
        let found = self.find_caller(call)?;
        // A queued repeat of the previous exchange gives way to this one.
        self.tx.unschedule();
        self.ready_radio()?;
        let mut exchange = self.new_exchange(None)?;
        // Their message moves a fresh exchange to the right reply; a CQ, or anything it cannot
        // answer directly, starts by sending our grid.
        if !exchange.heard(&found.message, found.snr_db) {
            exchange = self.new_exchange(Some(call))?;
        }
        self.begin_exchange(exchange, audio_hz, found.parity)?;
        self.remove_caller(Some(call));
        Ok(())
    }

    /// With the switch on, moves to the next station once the last exchange is over.
    pub(crate) fn work_next(&mut self) {
        let Some(audio_hz) = self.callers.auto else { return };
        let over = self.exchange.as_ref().is_none_or(|r| {
            let s = r.exchange.summary();
            (s.complete || s.gave_up) && r.exchange.next_message().is_none()
        });
        if !over || self.tx.state() != TxState::Armed {
            return;
        }
        let now = self.utc();
        self.callers.list.retain(|c| now - c.heard_at < STALE_S);
        let Some(call) = self.callers.list.first().map(|c| c.call.clone()) else { return };
        if let Err(e) = self.work_caller(&call, audio_hz) {
            self.callers.auto = None;
            self.notice = Some(format!("Stopped working the queue: {e}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::answering_parity;
    use crate::tx::{Authorisation, Coordinator, TxSink};
    use shackstack_domain::module::Output;
    use shackstack_domain::protocol::{Command, Repeat};

    /// Claims to radiate; keys and plays nothing.
    struct Pretend;

    impl TxSink for Pretend {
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

    fn station(name: &str) -> (crate::Station, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("shackstack-{name}-{}", std::process::id()));
        let registry = crate::Registry::new(shackstack_builtins::providers()).unwrap();
        let mut station = crate::Station::new(registry, dir.clone(), dir.join("none")).unwrap();
        station.profile.callsign = "N0CALL".into();
        station.profile.grid = "AA00".into();
        station.handle(Command::SelectModule { id: "shackstack.mode.ft8".into() }).unwrap();
        station.tx = Coordinator::with_sink(Box::new(Pretend));
        let c = station.conditions();
        let auth = Authorisation {
            mode_id: "shackstack.mode.ft8".into(),
            dial_hz: 14_074_000,
            expires_at: c.now + 60.0,
        };
        station.tx.arm(auth, &c).unwrap();
        (station, dir)
    }

    fn decode(message: &str, caller: Option<&str>) -> Output {
        Output::Decode {
            utc: Some("120000".into()),
            dt_s: 0.1,
            freq_hz: 1_200.0,
            score: 10,
            snr_db: Some(-7.0),
            caller: caller.map(Into::into),
            message: message.into(),
        }
    }

    #[test]
    fn those_calling_us_queue_up_and_are_worked_at_the_right_step() {
        let (mut station, dir) = station("queue");
        // Someone else's CQ waits to be picked; a call to us joins by itself.
        station.note_caller(&decode("CQ N1AAA BB11", Some("N1AAA")));
        assert!(station.callers.list.is_empty());
        station.note_caller(&decode("N0CALL N2BBB CC22", None));
        station.note_caller(&decode("N0CALL N3CCC -10", None));
        station.note_caller(&decode("N0CALL N4DDD 73", None));
        let calls: Vec<&str> = station.callers.list.iter().map(|c| c.call.as_str()).collect();
        assert_eq!(calls, ["N2BBB", "N3CCC"]);

        station.work_caller("N3CCC", 1_500.0).unwrap();
        let running = station.exchange.as_ref().unwrap();
        // They opened with a report, so the answer is ours with a roger.
        assert_eq!(running.exchange.next_message().as_deref(), Some("N3CCC N0CALL R-07"));
        assert_eq!(running.parity, 1);
        assert_eq!(station.callers.list.len(), 1);

        station.work_caller("N1AAA", 1_500.0).unwrap_err();
        station.remove_caller(None);
        assert!(station.callers.list.is_empty());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn stop_ends_repeating_and_the_automatic_queue() {
        let (mut station, dir) = station("repeat");
        let repeat = Repeat { message: "CQ N0CALL AA00".into(), audio_hz: 1_500.0, pause_s: 15 };
        station.set_repeat(Some(repeat.clone())).unwrap();
        assert!(station.repeat_status().is_some() && station.automation_on());
        station.callers.auto = Some(1_500.0);
        station.handle(Command::StopTx).unwrap();
        assert!(station.repeat_status().is_none() && station.callers.auto.is_none());
        assert!(station.set_repeat(Some(Repeat { pause_s: 1, ..repeat })).is_err());
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn answers_go_in_the_other_slot() {
        assert_eq!(answering_parity(Some("120000"), 15.0), 1);
        assert_eq!(answering_parity(Some("120015"), 15.0), 0);
        // FT4 slots start on the half second, which the time heard leaves off.
        assert_eq!(answering_parity(Some("120007"), 7.5), 0);
        assert_eq!(answering_parity(Some("120015"), 7.5), 1);
    }
}
