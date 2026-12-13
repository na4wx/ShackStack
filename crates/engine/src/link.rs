//! A connected link (ARDOP ARQ) driven by the engine. The link makes bursts;
//! each one is scheduled through the transmit coordinator like any other
//! transmission, so the operator's arm, its expiry, the band, the limits and
//! STOP all apply to every one. If a burst is refused, or the arm ends, the
//! link is dropped without sending anything more.

use crate::mail::MailSession;
use crate::Station;
use shackstack_domain::module::Output;
use shackstack_domain::operating::{Link, LinkConfig, LinkEvent, LinkStatus};
use shackstack_domain::protocol::{StationError, TxState};

/// Longest a polite disconnect may take before the link is dropped.
const DISCONNECT_S: f64 = 60.0;

pub(crate) struct Session {
    link: Box<dyn Link>,
    pub status: LinkStatus,
    events: Vec<LinkEvent>,
    /// A burst waiting for the coordinator; no audio is fed meanwhile.
    burst: Option<(Vec<f32>, u32)>,
    mail: Option<MailSession>,
    /// Set once the other side is gone; the link closes after the last burst.
    ended: bool,
    disconnect_by: Option<f64>,
}

fn fail(message: impl Into<String>) -> StationError {
    StationError::new("link", message)
}

fn station_call(call: &str) -> bool {
    let (base, ssid) = call.split_once('-').unwrap_or((call, "1"));
    (3..=7).contains(&base.len())
        && base.bytes().all(|b| b.is_ascii_alphanumeric())
        && base.bytes().any(|b| b.is_ascii_digit())
        && (1..=2).contains(&ssid.len())
        && ssid.bytes().all(|b| b.is_ascii_alphanumeric())
}

impl Station {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn start_link(
        &mut self,
        target: Option<String>,
        bandwidth_hz: u32,
        listen: bool,
        winlink: bool,
        password: &str,
    ) -> Result<(), StationError> {
        if self.operating.link.is_some() {
            return Err(fail("A connection is already open."));
        }
        if self.tx.state() != TxState::Armed {
            return Err(StationError::new(
                "tx_not_armed",
                "Connect the radio and choose its audio in Settings.",
            ));
        }
        if !self.source.as_ref().is_some_and(|s| s.live.is_some() && s.playing) {
            return Err(fail("Listen to the radio's audio first."));
        }
        if self.exchange.is_some() || self.talk.is_some() {
            return Err(fail("End the current transmission first."));
        }
        let my_call = self.profile.callsign.clone();
        if !station_call(&my_call) {
            return Err(fail("ARDOP needs a callsign of up to 7 characters, optionally -SSID."));
        }
        let target = target.map(|t| t.trim().to_ascii_uppercase()).filter(|t| !t.is_empty());
        if target.as_deref().is_some_and(|t| !station_call(t)) {
            return Err(fail("That is not a callsign ARDOP can call."));
        }
        if target.is_none() && !listen {
            return Err(fail("Name a station to call, or listen for calls."));
        }
        if winlink && target.is_none() {
            return Err(fail("Winlink is exchanged with a gateway you call."));
        }
        let mail = match winlink {
            true => Some(self.mail_session(target.clone().unwrap_or_default(), password)?),
            false => None,
        };
        let id = self.active.as_ref().map(|a| a.id.clone()).unwrap_or_default();
        let config = LinkConfig { my_call, grid: self.profile.grid.clone(), bandwidth_hz, listen };
        let entry = self.registry.get_mut(&id).ok_or_else(|| fail("No mode selected."))?;
        let mut link = entry.provider.open_link(&config).map_err(|e| fail(e.to_string()))?;
        if let Some(target) = &target {
            link.connect(target).map_err(fail)?;
        }
        let state = match &target {
            Some(t) => format!("Calling {t}"),
            None => "Listening for calls".into(),
        };
        let status =
            LinkStatus { state, peer: target, bandwidth_hz, connected: false, listening: listen, winlink };
        self.notice = None;
        self.operating.link = Some(Session {
            link,
            status,
            events: Vec::new(),
            burst: None,
            mail,
            ended: false,
            disconnect_by: None,
        });
        Ok(())
    }

    pub(crate) fn link_send(&mut self, text: &str) -> Result<(), StationError> {
        let link = self.operating.link.as_mut().ok_or_else(|| fail("No connection is open."))?;
        if !link.status.connected || link.mail.is_some() {
            return Err(fail("Text can be sent on a connection that is not running Winlink."));
        }
        if text.is_empty() || text.len() > 2000 {
            return Err(fail("Send 1 to 2000 characters at a time."));
        }
        link.link.send(format!("{text}\r").as_bytes());
        Ok(())
    }

    pub(crate) fn link_disconnect(&mut self) -> Result<(), StationError> {
        let by = self.utc() + DISCONNECT_S;
        let link = self.operating.link.as_mut().ok_or_else(|| fail("No connection is open."))?;
        if !link.status.connected {
            // Nothing to say goodbye to; stop calling.
            self.abort_link("The call was abandoned.");
            return Ok(());
        }
        link.link.disconnect().map_err(fail)?;
        link.status.state = "Disconnecting".into();
        link.disconnect_by = Some(by);
        Ok(())
    }

    /// Drops the link and releases anything it was sending.
    pub(crate) fn abort_link(&mut self, why: &str) {
        if self.operating.link.is_none() {
            return;
        }
        self.tx.stop();
        self.notice = None;
        self.close_link();
        // Keep what closing it reported, such as the mail count.
        let report = self.notice.take().map_or_else(String::new, |n| format!("{n} "));
        self.notice = Some(format!("{report}Link closed: {why}"));
    }

    /// Removes the link and gives the modem back to the mode's receiver.
    pub(crate) fn close_link(&mut self) {
        let Some(session) = self.operating.link.take() else { return };
        self.tx.unschedule();
        drop(session.link);
        if let Some(mail) = session.mail {
            self.winlink_finished(mail.into_result());
        }
        self.revive_session();
    }

    /// Received audio goes to the link instead of the mode while one is open,
    /// but not while its own burst is due or on the air.
    pub(crate) fn feed_link(&mut self, block: &[f32], rate: u32) {
        let listening = self.tx.state() == TxState::Armed;
        let Some(link) = self.operating.link.as_mut() else { return };
        if !listening || link.burst.is_some() {
            return;
        }
        for event in link.link.feed(block, rate) {
            match event {
                LinkEvent::Transmit { samples, sample_rate } => link.burst = Some((samples, sample_rate)),
                other => link.events.push(other),
            }
        }
    }

    pub(crate) fn drive_link(&mut self) {
        if self.operating.link.is_none() {
            return;
        }
        if !matches!(self.tx.state(), TxState::Armed | TxState::Scheduled | TxState::Transmitting) {
            self.abort_link("transmit is no longer armed.");
            return;
        }
        if !self.source.as_ref().is_some_and(|s| s.live.is_some() && s.playing) {
            self.abort_link("the receive audio stopped.");
            return;
        }
        let events = self.operating.link.as_mut().map(|l| std::mem::take(&mut l.events)).unwrap_or_default();
        for event in events {
            self.link_event(event);
        }
        let now = self.utc();
        let armed = self.tx.state() == TxState::Armed;
        let Some(link) = self.operating.link.as_mut() else { return };
        if link.disconnect_by.is_some_and(|by| now > by) {
            self.abort_link("the other station did not answer the disconnect.");
            return;
        }
        if !armed {
            return;
        }
        if let Some((samples, rate)) = link.burst.take() {
            let band = link.link.band_hz();
            let name = format!("ARDOP burst to {}", link.status.peer.as_deref().unwrap_or("(listening)"));
            if let Err(e) = self.transmit_burst(name, samples, rate, band) {
                self.abort_link(&e.message);
            }
            return;
        }
        if link.ended {
            self.close_link();
        }
    }

    fn link_event(&mut self, event: LinkEvent) {
        let now = self.seconds_now();
        let Some(link) = self.operating.link.as_mut() else { return };
        match event {
            LinkEvent::Connected { peer, bandwidth_hz } => {
                link.status.connected = true;
                link.status.state = format!("Connected to {peer} at {bandwidth_hz} Hz");
                link.status.peer = Some(peer.clone());
                link.status.bandwidth_hz = bandwidth_hz;
                let text = format!("\n[connected to {peer}]\n");
                self.event(now, Output::Text { text });
            }
            LinkEvent::Disconnected => {
                link.status.connected = false;
                link.status.state = "Disconnected".into();
                link.ended = true;
                self.event(now, Output::Text { text: "\n[disconnected]\n".into() });
            }
            LinkEvent::Data(bytes) => match link.mail.as_mut() {
                Some(mail) => {
                    let (reply, finished) = mail.receive(&bytes);
                    if !reply.is_empty() {
                        link.link.send(&reply);
                    } else if finished {
                        // Nothing of ours is waiting to go, so hang up.
                        if let Err(e) = self.link_disconnect() {
                            self.notice = Some(e.message);
                        }
                    }
                }
                None => {
                    let text = String::from_utf8_lossy(&bytes).replace('\r', "\n");
                    self.event(now, Output::Text { text });
                }
            },
            LinkEvent::Status(line) => {
                // A call that was never answered ends in the disconnected state.
                let gave_up = line.starts_with("STATUS END ARQ CALL") || line.trim() == "NEWSTATE DISC";
                if gave_up && !link.status.connected && !link.status.listening {
                    link.status.state =
                        format!("No answer from {}", link.status.peer.as_deref().unwrap_or(""));
                    link.ended = true;
                }
            }
            LinkEvent::Transmit { .. } => {}
        }
    }
}
