//! Received messages, operator drafts, heard positions and an optional KISS
//! TNC (receive only).

use crate::Station;
use shackstack_domain::module::Output;
use shackstack_domain::protocol::{Heard, Message, MessageState, StationError};
use shackstack_mode_packet::{ax25, outputs};
use std::io::Read;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{sync_channel, Receiver};
use std::time::Duration;

const STORE: &str = "station.messages";
const KEEP: usize = 100;

/// A KISS-over-TCP connection. Nothing is ever written to it.
pub(crate) struct Tnc {
    frames: Receiver<Result<Vec<u8>, String>>,
    error: Option<String>,
    address: String,
}

impl Tnc {
    pub fn status(&self) -> String {
        match &self.error {
            Some(e) => format!("{}: {e}", self.address),
            None => format!("{}: receiving", self.address),
        }
    }
}

impl Station {
    pub(crate) fn messages(&self) -> Result<Vec<Message>, StationError> {
        match self.kv().load_draft(STORE)? {
            Some(text) => {
                serde_json::from_str(&text).map_err(|e| StationError::new("messages", e.to_string()))
            }
            None => Ok(Vec::new()),
        }
    }

    /// Newest last; old entries fall off to stay within the store limit.
    fn keep(&mut self, mut list: Vec<Message>) -> Result<Vec<Message>, StationError> {
        loop {
            let text =
                serde_json::to_string(&list).map_err(|e| StationError::new("messages", e.to_string()))?;
            if list.len() <= KEEP && text.len() <= 20_000 || list.is_empty() {
                self.kv().save_draft(STORE, &text)?;
                return Ok(list);
            }
            list.remove(0);
        }
    }

    pub(crate) fn push(
        &mut self,
        from: String,
        to: String,
        body: String,
        transport: String,
        state: MessageState,
    ) -> Result<Vec<Message>, StationError> {
        self.push_numbered(from, to, body, transport, state, None)
    }

    fn push_numbered(
        &mut self,
        from: String,
        to: String,
        body: String,
        transport: String,
        state: MessageState,
        number: Option<String>,
    ) -> Result<Vec<Message>, StationError> {
        let mut list = self.messages()?;
        let same = |m: &Message| m.from == from && m.to == to && m.body == body && m.transport == transport;
        let now = self.utc();
        // Stations repeat unacknowledged messages; keep one copy.
        if matches!(state, MessageState::Received | MessageState::Held)
            && list.iter().any(|m| same(m) && m.state == state && now - m.time_unix_s < 1800.0)
        {
            return Ok(list);
        }
        let id = list.iter().map(|m| m.id).max().unwrap_or(0) + 1;
        let replayed =
            state == MessageState::Received && self.source.as_ref().is_some_and(|s| s.live.is_none());
        list.push(Message { id, time_unix_s: now, from, to, body, transport, state, replayed, number });
        self.keep(list)
    }

    /// Only messages addressed to this station reach the inbox. `number` is
    /// what to acknowledge the message by.
    pub(crate) fn received(
        &mut self,
        from: String,
        to: String,
        body: String,
        transport: String,
        number: Option<String>,
    ) {
        let me = self.profile.callsign.clone();
        let base = to.split('-').next().unwrap_or("");
        if me.is_empty() || !base.eq_ignore_ascii_case(&me) {
            return;
        }
        if let Err(e) = self.push_numbered(from, to, body, transport, MessageState::Received, number) {
            self.notice = Some(format!("Message not stored: {e}"));
        }
    }

    pub(crate) fn draft_message(
        &mut self,
        to: &str,
        body: &str,
        transport: &str,
    ) -> Result<Vec<Message>, StationError> {
        if to.trim().is_empty()
            || body.trim().is_empty()
            || body.len() > 500
            || to.len() > 20
            || transport.len() > 20
        {
            return Err(StationError::new("messages", "Give a recipient and 1-500 characters."));
        }
        let from = self.profile.callsign.clone();
        self.push(
            from,
            to.trim().to_ascii_uppercase(),
            body.to_string(),
            transport.to_string(),
            MessageState::Draft,
        )
    }

    /// A message kept for another station until it asks for it.
    pub(crate) fn hold_message(
        &mut self,
        from: String,
        to: String,
        body: String,
        transport: String,
    ) -> Result<(), StationError> {
        self.push(from, to, body, transport, MessageState::Held).map(|_| ())
    }

    pub(crate) fn mark_delivered(&mut self, id: u64) -> Result<(), StationError> {
        let mut list = self.messages()?;
        for m in list.iter_mut().filter(|m| m.id == id && m.state == MessageState::Held) {
            m.state = MessageState::Delivered;
        }
        self.keep(list).map(|_| ())
    }

    pub(crate) fn delete_message(&mut self, id: u64) -> Result<Vec<Message>, StationError> {
        let mut list = self.messages()?;
        list.retain(|m| m.id != id);
        self.keep(list)
    }

    pub(crate) fn heard_at(&mut self, station: String, lat: f64, lon: f64) {
        if self.source.as_ref().is_some_and(|s| s.live.is_none()) {
            return; // recordings must not appear as stations on the air
        }
        let time_unix_s = self.utc();
        self.heard.retain(|h| h.station != station);
        self.heard.push(Heard { station, lat, lon, time_unix_s });
        if self.heard.len() > 500 {
            self.heard.remove(0);
        }
    }

    pub(crate) fn connect_tnc(&mut self, address: &str) -> Result<(), StationError> {
        let bad = |e: String| StationError::new("tnc", e);
        let address = address.trim().to_string();
        if address.is_empty() || address.len() > 200 {
            return Err(bad("Give the TNC address as host:port.".into()));
        }
        let target = address
            .to_socket_addrs()
            .map_err(|e| bad(e.to_string()))?
            .next()
            .ok_or_else(|| bad("no address".into()))?;
        let (tx, rx) = sync_channel(256);
        std::thread::spawn(move || {
            let result =
                TcpStream::connect_timeout(&target, Duration::from_secs(3)).and_then(|mut stream| {
                    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
                    let mut kiss = ax25::Kiss::default();
                    let mut buf = [0u8; 1024];
                    loop {
                        match stream.read(&mut buf) {
                            Ok(0) => return Err(std::io::Error::other("TNC closed the connection")),
                            Ok(n) => {
                                for frame in kiss.push(&buf[..n]) {
                                    // A full queue drops frames rather than blocking.
                                    let _ = tx.try_send(Ok(frame));
                                }
                            }
                            Err(e)
                                if matches!(
                                    e.kind(),
                                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                                ) =>
                            {
                                // Stop when the engine has dropped the link.
                                if tx.try_send(Ok(Vec::new())).is_err_and(|e| {
                                    matches!(e, std::sync::mpsc::TrySendError::Disconnected(_))
                                }) {
                                    return Ok(());
                                }
                            }
                            Err(e) => return Err(e),
                        }
                    }
                });
            if let Err(e) = result {
                let _ = tx.send(Err(e.to_string()));
            }
        });
        self.tnc = Some(Tnc { frames: rx, error: None, address });
        Ok(())
    }

    pub(crate) fn poll_tnc(&mut self) {
        let Some(tnc) = self.tnc.as_mut() else { return };
        let mut bodies = Vec::new();
        for item in tnc.frames.try_iter() {
            match item {
                Ok(body) if !body.is_empty() => bodies.push(body),
                Ok(_) => {}
                Err(e) => tnc.error = Some(e),
            }
        }
        for frame in bodies.iter().filter_map(|b| ax25::parse(b)) {
            for output in outputs(&frame) {
                match output {
                    Output::Message { from, to, body, transport, number } => {
                        self.received(from, to, body, transport, number)
                    }
                    Output::Position { station, lat, lon } => self.heard_at(station, lat, lon),
                    output @ Output::Text { .. } => self.event(self.seconds_now(), output),
                    _ => {}
                }
            }
        }
    }
}
