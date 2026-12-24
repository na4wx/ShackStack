//! A chat and file network driven by the engine. The mode makes the bursts;
//! each is scheduled through the transmit coordinator like any other
//! transmission, so the arm, the band, the limits and STOP apply to every one.

use crate::Station;
use shackstack_domain::module::base64;
use shackstack_domain::net::{
    NetContent, NetDriver, NetFile, NetMessage, NetSettings, NetStatus, RadioFacts, NET_RECENT,
};
use shackstack_domain::protocol::{StationError, TxState};

pub(crate) struct Session {
    driver: Box<dyn NetDriver>,
    /// A transmission is queued or going out.
    sending: bool,
    /// When changed messages were last stored.
    saved: f64,
}

/// Messages are stored at most this often while they arrive.
const SAVE_EVERY_S: f64 = 3.0;

fn fail(message: impl Into<String>) -> StationError {
    StationError::new("net", message)
}

impl Station {
    fn radio_facts(&self) -> RadioFacts {
        // An output that puts nothing on the air is checked against the
        // frequency it was armed for, so the net can be tried without a radio.
        if !self.tx.status().radiates {
            let dial_hz = self.tx.authorised_dial();
            let fm = dial_hz.is_some_and(|d| d >= 50_000_000);
            return RadioFacts { dial_hz, usable: true, fm, lower_sideband: false, meter: None };
        }
        let rig = self.rig.as_ref().map(|r| &r.status).filter(|r| r.connected);
        let mode = rig.and_then(|r| r.mode.as_deref()).unwrap_or("");
        let fm = matches!(mode, "FM" | "FMN" | "PKTFM" | "PKT");
        RadioFacts {
            dial_hz: rig.and_then(|r| r.dial_hz),
            usable: fm || matches!(mode, "USB" | "PKTUSB" | "DIG"),
            fm,
            lower_sideband: false,
            meter: rig.and_then(|r| r.meters.as_ref()).filter(|m| !m.transmitting).and_then(|m| m.signal),
        }
    }

    /// Whether received audio belongs to the net.
    pub(crate) fn net_on(&self) -> bool {
        self.operating.net.as_ref().is_some_and(|n| !n.driver.finished())
    }

    pub(crate) fn net_status(&self) -> Option<NetStatus> {
        let id = self.active.as_ref().map(|a| a.id.as_str())?;
        let now = self.utc();
        match &self.operating.net {
            Some(session) => Some(session.driver.status(now)),
            None => self.registry.has_capability(id, "net").then(|| NetStatus {
                state: "Off".into(),
                role: "off".into(),
                ..NetStatus::default()
            }),
        }
    }

    /// Makes the net of the mode just chosen ready, with the messages kept.
    pub(crate) fn open_net(&mut self) {
        let Some(id) = self.active.as_ref().map(|a| a.id.clone()) else { return };
        if self.operating.net.is_some() || !self.registry.has_capability(&id, "net") {
            return;
        }
        let call = self.profile.callsign.clone();
        // Without a callsign there is no net yet; switching it on says so.
        let Some(Ok(mut driver)) = self.registry.get_mut(&id).map(|e| e.provider.open_net(&call)) else {
            return;
        };
        match self.kv().net_messages(NET_RECENT) {
            Ok(kept) => {
                let last = kept.last().map_or(0, |m| m.0.id);
                driver.restore(kept, last);
            }
            Err(e) => {
                self.notice = Some(format!("Earlier network messages could not be read: {}", e.message))
            }
        }
        self.operating.net = Some(Session { driver, sending: false, saved: 0.0 });
    }

    /// Stores new and changed messages; a failure is shown and not repeated.
    fn save_net(&mut self) {
        let now = self.utc();
        let Some(session) = self.operating.net.as_mut() else { return };
        session.saved = now;
        let changed = session.driver.take_changed();
        if changed.is_empty() {
            return;
        }
        if let Err(e) = self.logbook.save_net(&changed) {
            self.notice = Some(format!("Network messages could not be stored: {}", e.message));
        }
    }

    pub(crate) fn net_messages(&mut self, all: bool) -> Result<Vec<NetMessage>, StationError> {
        if let Some(session) = self.operating.net.as_ref().filter(|_| !all) {
            return Ok(session.driver.messages());
        }
        self.save_net();
        let kept = self.kv().net_messages(if all { usize::from(u16::MAX) } else { NET_RECENT })?;
        let live = self.operating.net.is_some();
        Ok(kept
            .into_iter()
            .map(|(mut message, _)| {
                if !live {
                    message.settle();
                }
                message
            })
            .collect())
    }

    pub(crate) fn clear_net_messages(&mut self) -> Result<(), StationError> {
        self.kv().clear_net()?;
        if let Some(session) = self.operating.net.as_mut() {
            session.driver.forget();
        }
        self.save_net();
        Ok(())
    }

    pub(crate) fn start_net(&mut self, settings: NetSettings) -> Result<(), StationError> {
        if !settings.listen && self.tx.state() != TxState::Armed {
            return Err(StationError::new(
                "tx_not_armed",
                "Connect the radio and choose its audio in Settings.",
            ));
        }
        if !self.source.as_ref().is_some_and(|s| s.live.is_some() && s.playing) {
            return Err(fail("Listen to the radio's audio first."));
        }
        if self.exchange.is_some() || self.talk.is_some() || self.operating.link.is_some() {
            return Err(fail("End the current transmission first."));
        }
        if self.operating.net.is_none() {
            self.open_net();
        }
        if self.operating.net.is_none() {
            let id = self.active.as_ref().map(|a| a.id.clone()).unwrap_or_default();
            let call = self.profile.callsign.clone();
            let entry = self.registry.get_mut(&id).ok_or_else(|| fail("No mode selected."))?;
            return Err(entry
                .provider
                .open_net(&call)
                .err()
                .map_or_else(|| fail("This mode has no network."), |e| fail(e.to_string())));
        }
        let (now, facts) = (self.utc(), self.radio_facts());
        let Some(session) = self.operating.net.as_mut() else { return Ok(()) };
        session.driver.radio(now, facts);
        session.driver.switch_on(now, settings).map_err(fail)?;
        self.notice = None;
        Ok(())
    }

    pub(crate) fn stop_net(&mut self) {
        let now = self.utc();
        if let Some(session) = self.operating.net.as_mut() {
            session.driver.switch_off(now);
        }
    }

    /// Switches it off without transmitting anything more. One that only
    /// listens has nothing to stop.
    pub(crate) fn halt_net(&mut self, why: &str) {
        if let Some(session) = self.operating.net.as_mut().filter(|s| !s.driver.listening()) {
            session.driver.halt(why);
            session.sending = false;
        }
    }

    /// Ends the net when the mode is left. Its messages stay in the store.
    pub(crate) fn close_net(&mut self) {
        if let Some(session) = self.operating.net.as_mut() {
            session.driver.halt("the mode was changed.");
        }
        self.save_net();
        if let Some(session) = self.operating.net.take() {
            if session.sending {
                self.tx.stop();
            }
        }
    }

    pub(crate) fn net_send(&mut self, to: Option<&str>, content: NetContent) -> Result<(), StationError> {
        let now = self.utc();
        let session = self.operating.net.as_mut().ok_or_else(|| fail("Switch the net on first."))?;
        let to = to.map(|t| t.trim().to_ascii_uppercase()).filter(|t| !t.is_empty());
        session.driver.send(now, to.as_deref(), content).map_err(fail)
    }

    pub(crate) fn net_present(&mut self) {
        let now = self.utc();
        if let Some(session) = self.operating.net.as_mut() {
            session.driver.operator_present(now);
        }
    }

    pub(crate) fn net_file(&self, id: u32) -> Result<NetFile, StationError> {
        self.operating
            .net
            .as_ref()
            .and_then(|s| s.driver.file(id))
            .or_else(|| {
                let (message, data) = self.kv().net_file(id).ok().flatten()?;
                (message.file && !data.is_empty()).then(|| NetFile {
                    name: if message.name.is_empty() { "received.bin".into() } else { message.name },
                    data: base64(&data),
                })
            })
            .ok_or_else(|| fail("That file is no longer kept."))
    }

    /// Received audio, except while our own transmission is due or going out.
    pub(crate) fn feed_net(&mut self, block: &[f32], rate: u32) {
        let now = self.utc();
        let state = self.tx.state();
        if let Some(session) = self.operating.net.as_mut() {
            let hears = state == TxState::Armed
                || session.driver.listening() && !matches!(state, TxState::Scheduled | TxState::Transmitting);
            if !hears {
                return;
            }
            session.driver.feed(now, block, rate);
        }
    }

    pub(crate) fn drive_net(&mut self) {
        let now = self.utc();
        if self.operating.net.as_ref().is_some_and(|s| now - s.saved > SAVE_EVERY_S) {
            self.save_net();
        }
        if !self.net_on() {
            return;
        }
        if let Some(session) = self.operating.net.as_mut().filter(|s| s.driver.listening()) {
            if !self.source.as_ref().is_some_and(|s| s.live.is_some() && s.playing) {
                session.driver.halt("the receive audio stopped.");
            }
            let facts = self.radio_facts();
            if let Some(session) = self.operating.net.as_mut() {
                session.driver.radio(now, facts);
            }
            return;
        }
        if !matches!(self.tx.state(), TxState::Armed | TxState::Scheduled | TxState::Transmitting) {
            self.halt_net("transmit is no longer armed.");
            return;
        }
        if !self.source.as_ref().is_some_and(|s| s.live.is_some() && s.playing) {
            self.halt_net("the receive audio stopped.");
            self.tx.stop();
            return;
        }
        let (now, facts) = (self.utc(), self.radio_facts());
        let armed = self.tx.state() == TxState::Armed;
        let Some(session) = self.operating.net.as_mut() else { return };
        session.driver.radio(now, facts);
        if !armed {
            return;
        }
        session.sending = false;
        let Some(burst) = session.driver.poll(now) else {
            // Keep the authorisation from lapsing while the net is quiet.
            if self.tx.authorised_until().is_some_and(|t| t - now < 300.0) {
                self.renew_arm();
            }
            return;
        };
        // The operator may have retuned: arm for where the radio is now.
        let sent = self.ready_radio().and_then(|()| {
            self.renew_arm();
            self.transmit_burst(burst.label, burst.samples, burst.sample_rate, burst.band_hz)
        });
        match sent {
            Ok(()) => {
                if let Some(session) = self.operating.net.as_mut() {
                    session.sending = true;
                }
            }
            Err(e) => {
                let why = e.message;
                self.halt_net(&why);
            }
        }
    }

    fn renew_arm(&mut self) {
        let now = self.utc();
        self.tx.renew(now + crate::tx::MAX_AUTHORISATION_S, now);
    }
}
