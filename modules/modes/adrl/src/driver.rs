//! The node joined to audio: what the engine drives. Enforces the rules that
//! depend on where the radio is, keeps the message list, and never transmits
//! by itself: it hands bursts to the engine.

use crate::channel::Channel;
use crate::message::{safe_name, Content, Kind};
use crate::modem::{modulate, Receiver, SAMPLE_RATE};
use crate::node::{Config, Delivery, Event, Node, Role};
use crate::rules::{self, License};
use crate::wire::{callsign, Body, Frame};
use shackstack_domain::module::base64;
use shackstack_domain::net::*;
use shackstack_dsp::Resampler;
use std::collections::VecDeque;

/// Held in memory; the engine stores more.
const KEPT_MESSAGES: usize = NET_RECENT;
/// The longest typed text, and the most of a received one that is shown.
const MAX_TEXT: usize = 4_000;
/// How long a goodbye has to get out.
const LEAVING_S: f64 = 20.0;
/// The most airtime in [`DUTY_WINDOW_S`], to spare the transmitter.
const DUTY: f64 = 0.5;
const DUTY_WINDOW_S: f64 = 300.0;
/// On a repeater: how long the channel must be quiet, and how long each
/// transmission waits for the repeater to key up before the signal starts.
const REPEATER_QUIET_S: f64 = 2.0;
const REPEATER_LEAD_S: f64 = 0.5;
/// Audio with this many times the usual power is a transmission not over yet.
const LOUD: f32 = 6.3;
/// Retuning by more than this makes it another channel.
const SAME_CHANNEL_HZ: u64 = 100;

struct Stored {
    message: NetMessage,
    /// The number it has on the net; `None` for one kept from before.
    number: Option<u16>,
    data: Vec<u8>,
    changed: bool,
}

pub struct NetStation {
    call: String,
    node: Option<Node>,
    settings: NetSettings,
    on: bool,
    /// Switched off, with the goodbye still to send until then.
    leaving: Option<f64>,
    line: String,
    receiver: Receiver,
    resampler: Option<(u32, Resampler)>,
    channel: Channel,
    heard_loud: f64,
    facts: RadioFacts,
    blocked: Option<String>,
    unattended: bool,
    last_operator: f64,
    messages: VecDeque<Stored>,
    next_id: u32,
    revision: u32,
    sent: VecDeque<(f64, f64)>,
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Text => "text",
        Kind::Bulletin => "bulletin",
        Kind::TextFile => "text_file",
        Kind::Image => "image",
        Kind::File => "file",
    }
}

/// Words fit to show: no control characters except line breaks.
fn printable(data: &[u8]) -> String {
    String::from_utf8_lossy(data).chars().filter(|&c| !c.is_control() || c == '\n').collect()
}

impl NetStation {
    pub fn new(call: &str) -> Option<Self> {
        Some(Self {
            call: callsign(call)?,
            node: None,
            settings: NetSettings::default(),
            on: false,
            leaving: None,
            line: "Off".into(),
            receiver: Receiver::new(),
            resampler: None,
            channel: Channel::default(),
            heard_loud: f64::MIN,
            facts: RadioFacts::default(),
            blocked: None,
            unattended: false,
            last_operator: 0.0,
            messages: VecDeque::new(),
            next_id: 0,
            revision: 0,
            sent: VecDeque::new(),
        })
    }

    /// Lowest and highest audio frequency of what is sent.
    fn audio_band(&self) -> (f64, f64) {
        (200.0, if self.facts.fm { 4_100.0 } else { 2_800.0 })
    }

    /// Why the rules or the radio forbid transmitting now.
    fn forbidden(&mut self) -> Option<String> {
        let Some(license) = License::parse(&self.settings.license) else {
            return Some("Choose your license class.".into());
        };
        let Some(dial) = self.facts.dial_hz else {
            return Some("The radio's frequency is not known; connect radio control.".into());
        };
        if !self.facts.usable {
            return Some("Set the radio to data USB or FM.".into());
        }
        let (low, high) = rules::occupied(dial, self.facts.fm, false, self.audio_band().1);
        self.unattended = rules::automatic_allowed(low, high);
        rules::check(license, low, high).err()
    }

    /// What was still on its way when the net ended goes no further.
    fn settle(&mut self) {
        for s in &mut self.messages {
            s.changed |= s.message.settle();
            s.number = None;
        }
        self.revision += 1;
    }

    fn take_events(&mut self, now: f64) {
        let Some(node) = self.node.as_mut() else { return };
        let events = node.take_events();
        if events.iter().any(|e| !matches!(e, Event::Notice(_))) {
            self.revision += 1;
        }
        for event in events {
            match event {
                Event::Notice(text) => self.line = text,
                Event::Delivery { number, state } => {
                    let state = match state {
                        Delivery::Waiting => "waiting",
                        Delivery::Sending => "sending",
                        Delivery::Held => "held",
                        Delivery::Delivered => "delivered",
                        Delivery::Sent => "sent",
                        Delivery::Failed => "failed",
                    };
                    if let Some(s) =
                        self.messages.iter_mut().find(|s| s.message.outgoing && s.number == Some(number))
                    {
                        s.message.state = state.into();
                        s.changed = true;
                    }
                }
                Event::Progress { number, from, have, total } => {
                    let s = incoming(&mut self.messages, &mut self.next_id, now, number, &from);
                    s.message.state = "receiving".into();
                    (s.message.have, s.message.total) = (have as u32, total as u32);
                }
                Event::Incomplete { number, from, have, total } => {
                    let s = incoming(&mut self.messages, &mut self.next_id, now, number, &from);
                    s.message.state = "incomplete".into();
                    (s.message.have, s.message.total) = (have as u32, total as u32);
                }
                Event::Message { number, from, direct, content } => {
                    let s = incoming(&mut self.messages, &mut self.next_id, now, number, &from);
                    fill(&mut s.message, &content);
                    s.message.to = if direct { self.call.clone() } else { String::new() };
                    s.message.state = "received".into();
                    s.data = content.data;
                }
            }
        }
        while self.messages.len() > KEPT_MESSAGES {
            self.messages.pop_front();
        }
    }
}

/// The entry for a message being received, made if there is none yet.
fn incoming<'a>(
    messages: &'a mut VecDeque<Stored>,
    next_id: &mut u32,
    now: f64,
    number: u16,
    from: &str,
) -> &'a mut Stored {
    let found = messages
        .iter()
        .position(|s| !s.message.outgoing && s.number == Some(number) && s.message.from == from);
    let at = found.unwrap_or_else(|| {
        *next_id += 1;
        messages.push_back(Stored {
            message: blank(*next_id, now, from),
            number: Some(number),
            data: Vec::new(),
            changed: true,
        });
        messages.len() - 1
    });
    messages[at].changed = true;
    &mut messages[at]
}

fn blank(id: u32, at: f64, from: &str) -> NetMessage {
    NetMessage {
        id,
        at,
        from: from.into(),
        to: String::new(),
        kind: "text".into(),
        text: String::new(),
        name: String::new(),
        size: 0,
        outgoing: false,
        state: String::new(),
        have: 0,
        total: 0,
        file: false,
    }
}

fn fill(message: &mut NetMessage, content: &Content) {
    message.kind = kind_name(content.kind).into();
    message.size = content.data.len() as u32;
    message.name = content.name.clone();
    let words = matches!(content.kind, Kind::Text | Kind::Bulletin);
    message.text =
        if words { printable(&content.data).chars().take(MAX_TEXT).collect() } else { String::new() };
    // A text too long to show whole can still be saved.
    message.file = !words || content.data.len() > MAX_TEXT;
}

impl NetDriver for NetStation {
    fn switch_on(&mut self, now: f64, settings: NetSettings) -> Result<(), String> {
        if settings.listen {
            if !self.settings.listen && !self.finished() {
                return Err("Switch the net off first, and let it say goodbye.".into());
            }
            self.settle();
            self.settings = settings;
            let config = Config {
                call: self.call.clone(),
                may_host: false,
                may_relay: false,
                repeater: self.settings.repeater,
                wide: self.facts.fm,
            };
            let mut node = Node::new(config, 1);
            node.watch();
            self.node = Some(node);
            (self.on, self.leaving, self.blocked) = (true, None, None);
            return Ok(());
        }
        License::parse(&settings.license).ok_or("Choose your license class.")?;
        let config = Config {
            call: self.call.clone(),
            may_host: settings.host,
            may_relay: settings.relay,
            repeater: settings.repeater,
            wide: self.facts.fm,
        };
        self.settings = settings;
        if let Some(problem) = self.forbidden() {
            return Err(problem);
        }
        let seed = (now * 1000.0) as u64 as u32
            ^ self.call.bytes().fold(0, |s: u32, b| s.wrapping_mul(31) + u32::from(b));
        self.settle();
        let mut node = Node::new(config, seed);
        node.start(now);
        self.node = Some(node);
        self.on = true;
        self.leaving = None;
        self.blocked = None;
        self.last_operator = now;
        self.line = "Looking for a net".into();
        Ok(())
    }

    fn switch_off(&mut self, now: f64) {
        if let Some(node) = self.node.as_mut() {
            node.stop();
            self.leaving = (!self.settings.listen).then_some(now + LEAVING_S);
        }
        self.settle();
        self.on = false;
        self.line = "Off".into();
    }

    fn halt(&mut self, why: &str) {
        if let Some(node) = self.node.as_mut() {
            node.halt();
        }
        if self.on {
            self.line = format!("Switched off: {why}");
            self.settle();
        }
        self.on = false;
        self.leaving = None;
    }

    fn operator_present(&mut self, now: f64) {
        self.last_operator = now;
    }

    fn radio(&mut self, now: f64, facts: RadioFacts) {
        let moved = |a: u64, b: u64| a.abs_diff(b) > SAME_CHANNEL_HZ;
        if self.facts.dial_hz.zip(facts.dial_hz).is_some_and(|(a, b)| moved(a, b)) {
            self.channel = Channel::default();
        }
        self.facts = facts;
        if !self.on || self.settings.listen {
            return;
        }
        self.blocked = self.forbidden();
        let attended = now - self.last_operator < rules::ATTENDANCE_S;
        if self.blocked.is_none() && !self.unattended && !attended {
            self.halt("nobody has been at the controls for 30 minutes, and here the net needs an operator.");
            return;
        }
        if let Some(node) = self.node.as_mut() {
            node.set_wide(facts.fm);
        }
    }

    fn feed(&mut self, now: f64, samples: &[f32], sample_rate: u32) {
        if sample_rate == 0 || samples.is_empty() {
            return;
        }
        let audio = if sample_rate == SAMPLE_RATE {
            samples.to_vec()
        } else {
            if self.resampler.as_ref().is_none_or(|r| r.0 != sample_rate) {
                self.resampler = Some((sample_rate, Resampler::new(sample_rate, SAMPLE_RATE, 5_500.0)));
            }
            self.resampler.as_mut().map_or_else(Vec::new, |r| r.1.push(samples))
        };
        let heard = self.receiver.push(&audio);
        if self.receiver.busy() || !heard.is_empty() {
            self.channel.was_ours();
        } else {
            self.channel.feed(now, &audio, self.facts.meter);
        }
        let power = samples.iter().map(|v| v * v).sum::<f32>() / samples.len() as f32;
        if self.channel.usual().is_some_and(|usual| power > usual.max(1e-10) * LOUD) {
            self.heard_loud = now;
        }
        if let Some(node) = self.node.as_mut() {
            for burst in &heard {
                node.receive(now, burst);
            }
            // Nothing is asked for a burst while listening, so time passes here.
            if self.settings.listen {
                node.poll(now, true);
            }
        }
        self.take_events(now);
    }

    fn poll(&mut self, now: f64) -> Option<NetBurst> {
        if self.leaving.is_some_and(|until| now > until) {
            self.leaving = None;
        }
        if self.settings.listen || (!self.on && self.leaving.is_none()) {
            return None;
        }
        let node = self.node.as_mut()?;
        if self.blocked.is_some() {
            node.discard_pending();
            return None;
        }
        while self.sent.front().is_some_and(|s| now - s.0 > DUTY_WINDOW_S) {
            self.sent.pop_front();
        }
        let resting = self.sent.iter().map(|s| s.1).sum::<f64>() > DUTY * DUTY_WINDOW_S;
        let hold = if self.settings.repeater { REPEATER_QUIET_S } else { 0.4 };
        let in_use = self.channel.in_use(now) || now - self.heard_loud < hold;
        let busy = resting || self.receiver.busy() || in_use;
        let burst = node.poll(now, busy);
        self.take_events(now);
        let burst = burst?;
        self.sent.push_back((now, burst.seconds()));
        let what = Frame::decode(&burst.control).map_or("net", |f| match f.body {
            Body::Call { .. } => "looking for a net",
            Body::Heartbeat(_) => "heartbeat",
            Body::Data { .. } => "message",
            Body::Ack { .. } => "delivery mark",
            Body::Leave { .. } => "goodbye",
            _ => "net housekeeping",
        });
        if self.leaving.is_some() && what == "goodbye" {
            self.leaving = None;
        }
        let (low, high) = self.audio_band();
        let mut samples = modulate(&burst);
        if self.settings.repeater {
            let lead = (REPEATER_LEAD_S * f64::from(SAMPLE_RATE)) as usize;
            samples.splice(0..0, std::iter::repeat_n(0.0, lead));
        }
        Some(NetBurst {
            samples,
            sample_rate: SAMPLE_RATE,
            band_hz: (low, high),
            label: format!("ADRL: {what}"),
        })
    }

    fn send(&mut self, now: f64, to: Option<&str>, content: NetContent) -> Result<(), String> {
        if !self.on {
            return Err("Switch the net on first.".into());
        }
        let kind = match content.kind.as_str() {
            "text" => Kind::Text,
            "bulletin" => Kind::Bulletin,
            "text_file" => Kind::TextFile,
            "image" => Kind::Image,
            "file" => Kind::File,
            _ => return Err("That kind of message is not known.".into()),
        };
        let data = if content.data.is_empty() {
            content.text.into_bytes()
        } else {
            unbase64(&content.data).ok_or("The file did not arrive whole from the screen.")?
        };
        if matches!(kind, Kind::Text | Kind::Bulletin) && data.len() > MAX_TEXT {
            return Err(format!("A message can be up to {MAX_TEXT} characters; send a text file instead."));
        }
        let content = Content { kind, name: safe_name(&content.name), data };
        let node = self.node.as_mut().ok_or("Switch the net on first.")?;
        let number = node.send(now, to, &content)?;
        self.last_operator = now;
        self.next_id += 1;
        let mut message = blank(self.next_id, now, &self.call);
        fill(&mut message, &content);
        message.outgoing = true;
        message.to = to.unwrap_or("").into();
        message.state = "waiting".into();
        self.messages.push_back(Stored { message, number: Some(number), data: content.data, changed: true });
        self.revision += 1;
        self.take_events(now);
        Ok(())
    }

    fn file(&self, id: u32) -> Option<NetFile> {
        let s = self.messages.iter().find(|s| s.message.id == id && s.message.file && !s.data.is_empty())?;
        let name = if s.message.name.is_empty() { "received.bin".into() } else { s.message.name.clone() };
        Some(NetFile { name, data: base64(&s.data) })
    }

    fn status(&self, now: f64) -> NetStatus {
        let node = self.node.as_ref().filter(|_| self.on);
        let role = node.map_or(Role::Off, Node::role);
        let members: Vec<NetMember> = node
            .map(|n| {
                n.members()
                    .into_iter()
                    .map(|m| NetMember {
                        me: m.address == n.address(),
                        call: m.call,
                        host: m.host,
                        behind: m.sponsored,
                        snr_db: m.snr_db,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let state = match role {
            Role::Off => self.line.clone(),
            Role::Searching => "Looking for a net".into(),
            Role::Joining => "Joining".into(),
            Role::Member => members
                .iter()
                .find(|m| m.host)
                .map_or_else(|| "On the net".into(), |h| format!("On the net hosted by {}", h.call)),
            Role::Host => "Hosting the net".into(),
            Role::Listening | Role::Watching => "Listening only".into(),
        };
        let role = match role {
            Role::Off => "off",
            Role::Searching => "searching",
            Role::Joining => "joining",
            Role::Member => "member",
            Role::Host => "host",
            Role::Listening => "listening",
            Role::Watching => "watching",
        };
        let attended_left = (self.last_operator + rules::ATTENDANCE_S - now).max(0.0);
        NetStatus {
            on: self.on,
            state,
            role: role.into(),
            settings: self.settings.clone(),
            members,
            revision: self.revision,
            in_use: self.on && self.channel.in_use(now),
            blocked: self.blocked.clone(),
            unattended: self.unattended,
            minutes_left: (self.on && !self.unattended && !self.settings.listen)
                .then(|| (attended_left / 60.0).ceil() as u32),
        }
    }

    fn listening(&self) -> bool {
        self.on && self.settings.listen
    }

    fn messages(&self) -> Vec<NetMessage> {
        self.messages.iter().map(|s| s.message.clone()).collect()
    }

    fn restore(&mut self, saved: Vec<(NetMessage, Vec<u8>)>, last_id: u32) {
        self.next_id = self.next_id.max(last_id);
        self.revision += 1;
        let saved = saved.into_iter().map(|(mut message, data)| {
            let changed = message.settle();
            Stored { message, number: None, data, changed }
        });
        self.messages = saved.chain(std::mem::take(&mut self.messages)).collect();
    }

    fn take_changed(&mut self) -> Vec<(NetMessage, Vec<u8>)> {
        self.messages
            .iter_mut()
            .filter_map(|s| std::mem::take(&mut s.changed).then(|| (s.message.clone(), s.data.clone())))
            .collect()
    }

    fn forget(&mut self) {
        self.messages.retain_mut(|s| {
            s.changed = true;
            matches!(s.message.state.as_str(), "waiting" | "sending" | "held" | "receiving")
        });
        self.revision += 1;
    }

    fn finished(&self) -> bool {
        !self.on && self.leaving.is_none()
    }
}
