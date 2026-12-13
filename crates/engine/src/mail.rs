//! Winlink mail over its telnet service, run only when the operator presses
//! Connect. Drafts addressed with the `Winlink` transport are the outbox.
//! Passwords are used for that session and never stored.

use crate::Station;
use shackstack_domain::protocol::{MessageState, StationError};
use shackstack_winlink::message::{date, new_mid};
use shackstack_winlink::{telnet, Attachment, Config, Event, Exchange, Message};
use std::time::Duration;

const TRANSPORT: &str = "Winlink";

pub(crate) struct MailResult {
    /// Sender, recipient, subject and text, and files, of each message received.
    pub received: Vec<(String, String, String, Vec<Attachment>)>,
    /// Inbox ids of the drafts the gateway took.
    pub sent: Vec<u64>,
    pub summary: String,
}

fn fail(e: impl ToString) -> StationError {
    StationError::new("winlink", e.to_string())
}

impl Station {
    pub(crate) fn winlink(
        &mut self,
        address: &str,
        telnet_password: &str,
        password: &str,
    ) -> Result<(), StationError> {
        let my_call = self.profile.callsign.clone();
        if my_call.is_empty() {
            return Err(fail("Set your callsign first."));
        }
        let address = address.trim().to_string();
        if address.is_empty() {
            return Err(fail("Give the Winlink server as host:port."));
        }
        let (mut exchange, ids) = self.mail_exchange(String::new(), password)?;
        let telnet_password = telnet_password.to_string();
        self.background_mail(move || {
            let mut result = MailResult::new();
            let outcome = telnet::connect(
                address.as_str(),
                &telnet_password,
                &my_call,
                &mut exchange,
                Duration::from_secs(60),
                |event| mail_event(&mut result, &ids, event),
            );
            result.summarise(outcome);
            result
        });
        Ok(())
    }

    /// The drafts waiting for Winlink, ready to be offered to `target`.
    fn mail_exchange(
        &mut self,
        target: String,
        password: &str,
    ) -> Result<(Exchange, Vec<(String, u64)>), StationError> {
        let my_call = self.profile.callsign.clone();
        let now = self.utc();
        let mut ids = Vec::new();
        let mut outbox: Vec<Message> = Vec::new();
        for m in self.messages()? {
            if m.state != MessageState::Draft || m.transport != TRANSPORT {
                continue;
            }
            let mid = new_mid(format!("{my_call}-{}-{}", m.id, m.time_unix_s).as_bytes());
            ids.push((mid.clone(), m.id));
            let attachments = self.draft_attachments(&m)?;
            outbox.push(Message {
                mid,
                date: date(now as i64),
                from: my_call.clone(),
                to: vec![m.to],
                cc: vec![],
                subject: m.body.lines().next().unwrap_or_default().chars().take(60).collect(),
                mbo: my_call.clone(),
                body: m.body,
                attachments,
            });
        }
        let config = Config {
            my_call: my_call.clone(),
            target,
            locator: self.profile.grid.clone(),
            password: (!password.is_empty()).then(|| password.to_string()),
        };
        let exchange = Exchange::new(config, &outbox, Vec::new()).map_err(fail)?;
        Ok((exchange, ids))
    }

    /// Winlink to be run over a connected link.
    pub(crate) fn mail_session(
        &mut self,
        target: String,
        password: &str,
    ) -> Result<MailSession, StationError> {
        let (exchange, ids) = self.mail_exchange(target, password)?;
        Ok(MailSession { exchange, ids, unconfirmed: Vec::new(), result: MailResult::new(), error: None })
    }

    pub(crate) fn winlink_finished(&mut self, result: MailResult) {
        for id in result.sent {
            if let Err(e) = self.delete_message(id) {
                self.notice = Some(e.message);
            }
        }
        let mut summary = result.summary;
        // Everything fetched came from this station's mailbox, copies included.
        for (from, to, body, files) in result.received {
            if let Err(e) = self.keep_mail(from, to, body, files) {
                summary.push_str(&format!(" A message was not fully saved: {e}"));
            }
        }
        self.notice = Some(summary);
    }
}

impl MailResult {
    fn new() -> Self {
        Self { received: Vec::new(), sent: Vec::new(), summary: String::new() }
    }

    fn summarise(&mut self, outcome: Result<(), shackstack_winlink::Error>) {
        let counts = format!("{} sent, {} received", self.sent.len(), self.received.len());
        self.summary = match outcome {
            Ok(()) => format!("Winlink: {counts}."),
            Err(e) => format!("Winlink stopped after {counts}: {e}"),
        };
    }
}

fn mail_event(result: &mut MailResult, ids: &[(String, u64)], event: Event) {
    match event {
        Event::Sent(mid) => {
            result.sent.extend(ids.iter().filter(|i| i.0 == mid).map(|i| i.1));
        }
        Event::Received(m) => {
            result.received.push((
                m.from,
                m.to.join(", "),
                format!("{}\n{}", m.subject, m.body),
                m.attachments,
            ));
        }
        Event::Rejected(_) | Event::Deferred(_) | Event::Note(_) | Event::Done => {}
    }
}

/// A Winlink exchange fed by a link instead of a socket.
pub(crate) struct MailSession {
    exchange: Exchange,
    ids: Vec<(String, u64)>,
    /// Offered and accepted, but not yet answered by anything from the gateway,
    /// so perhaps still in the link's queue. They stay drafts until then.
    unconfirmed: Vec<String>,
    result: MailResult,
    error: Option<shackstack_winlink::Error>,
}

impl MailSession {
    /// Returns what to send back, and whether the exchange is over.
    pub(crate) fn receive(&mut self, bytes: &[u8]) -> (Vec<u8>, bool) {
        for mid in std::mem::take(&mut self.unconfirmed) {
            mail_event(&mut self.result, &self.ids, Event::Sent(mid));
        }
        if self.error.is_some() {
            return (Vec::new(), true);
        }
        let reply = self.exchange.receive(bytes);
        for event in self.exchange.events() {
            match event {
                Event::Sent(mid) => self.unconfirmed.push(mid),
                other => mail_event(&mut self.result, &self.ids, other),
            }
        }
        match reply {
            Ok(reply) => (reply, self.exchange.is_done()),
            Err(e) => {
                self.error = Some(e);
                (Vec::new(), true)
            }
        }
    }

    pub(crate) fn into_result(mut self) -> MailResult {
        let outcome = match self.error.take() {
            Some(e) => Err(e),
            None if self.exchange.is_done() => Ok(()),
            None => Err(shackstack_winlink::Error::Protocol("the link ended first".into())),
        };
        self.result.summarise(outcome);
        self.result
    }
}
