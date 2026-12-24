//! One station's behaviour on the net: finding or hosting it, turns, messages,
//! relaying and takeover. Knows nothing about audio or clocks: bursts and the
//! time are passed in, and bursts to send come out.

use crate::message::{self, Content};
use crate::modem::{Burst, Heard, Mask, TOP_LEVEL};
use crate::wire::{Body, Frame, Heartbeat, Stage, ALL, BLOCK, MAX_MEMBERS};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Timers, in seconds (section 6 of the specification).
pub const HEARTBEAT_S: f64 = 60.0;
const LISTEN_S: f64 = 10.0;
const CALL_WAIT_S: f64 = 18.0;
/// Nobody starts a net until this long without hearing one: more than a
/// heartbeat interval, so a busy net is not missed.
const QUIET_BEFORE_HOSTING_S: f64 = 75.0;
const CALLS: u32 = 3;
const RETRY_S: f64 = 300.0;
const JOIN_WAIT_S: f64 = 14.0;
const JOIN_TRIES: u32 = 3;
pub const TAKEOVER_S: f64 = 135.0;
const SUCCESSOR_STEP_S: f64 = 20.0;
const CHECK_WAIT_S: f64 = 14.0;
const HOST_RECENT_S: f64 = 75.0;
const MEMBER_EXPIRY_S: f64 = 15.0 * 60.0;
const HEARS_FOR_S: f64 = 10.0 * 60.0;
const REPORT_S: f64 = 5.0 * 60.0;
/// Turns: the request window after a heartbeat or a transfer.
pub const SLOT_S: f64 = 2.2;
pub const SLOTS: u32 = 4;
const WINDOW_LEAD_S: f64 = 0.3;
const WINDOW_S: f64 = WINDOW_LEAD_S + SLOT_S * SLOTS as f64;
const IDLE_S: f64 = 5.0;
/// How long a delivery mark may take after a transfer ends.
const ACK_WAIT_S: f64 = 10.0;
/// How long a relaying station leaves the addressee to answer first.
const STAND_IN_S: f64 = 4.5;
/// How long a sender waits for a relaying station to report delivery.
const HELD_WAIT_S: f64 = 10.0 * 60.0;
/// A message that makes no headway for this long is given up.
const STALLED_S: f64 = 20.0 * 60.0;
const ROUNDS: u32 = 4;
const INCOMPLETE_S: f64 = 5.0 * 60.0;
/// How long a message for everyone can still be made good for a member.
const MISSED_S: f64 = 10.0 * 60.0;
/// A station missing part of a message for everyone asks again after this long,
/// this many times without getting any of it; from the third time it asks the host.
const NEED_AGAIN_S: f64 = 60.0;
const NEEDS: u32 = 5;
/// How many times one station fills in what others missed of one message.
const REPAIRS: u32 = 10;
/// Messages for everyone kept in case part of one has to be sent again.
const KEPT: usize = 12;
/// A message that fits a transfer this long goes without asking for a turn.
const QUICK_S: f64 = 3.5;
/// Longest data transfer in one turn.
pub const GRANT_HF_S: f64 = 20.0;
pub const GRANT_FM_S: f64 = 30.0;
const INBOX: usize = 64;
/// Bytes of the bitmap in a delivery mark.
const ACK_BITMAP: usize = 25;
const OUTBOX: usize = 64;

#[derive(Debug, Clone)]
pub struct Config {
    pub call: String,
    /// The operator agrees to host, and the rules allow it here.
    pub may_host: bool,
    /// The operator agrees to pass messages on for others.
    pub may_relay: bool,
    pub repeater: bool,
    /// FM: use the wider set of tones.
    pub wide: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Waiting,
    Sending,
    /// A relaying station has it.
    Held,
    Delivered,
    /// Sent to everyone; nobody confirms those.
    Sent,
    Failed,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Message {
        number: u16,
        from: String,
        direct: bool,
        content: Content,
    },
    /// Blocks received so far of a message for us.
    Progress {
        number: u16,
        from: String,
        have: usize,
        total: usize,
    },
    /// A message that stopped arriving.
    Incomplete {
        number: u16,
        from: String,
        have: usize,
        total: usize,
    },
    Delivery {
        number: u16,
        state: Delivery,
    },
    Notice(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Role {
    Off,
    Searching,
    Joining,
    Member,
    Host,
    /// The net is full or cannot be reached; receiving only for now.
    Listening,
    /// Receiving only, because the operator chose that.
    Watching,
}

#[derive(Debug, Clone)]
pub struct MemberInfo {
    pub address: u8,
    pub call: String,
    /// Joined through a go-between.
    pub sponsored: bool,
    pub host: bool,
    pub snr_db: Option<f32>,
}

#[derive(Debug, Clone, Default)]
struct Member {
    call: String,
    sponsored: bool,
    willing: bool,
    joined: f64,
    last_seen: f64,
    hears: u16,
}

#[derive(Debug, Clone, Default)]
struct Link {
    /// How well we hear them.
    snr_db: Option<f32>,
    /// The speed they say they can copy from us.
    told: Option<u8>,
    /// Adjustment learnt from what arrived.
    offset: i8,
    tones: Option<Mask>,
}

enum State {
    Off,
    Searching {
        calls: u32,
        next: f64,
        answers: Vec<(u8, String, f32, u16)>,
    },
    Joining {
        via: Option<(u8, String)>,
        tries: u32,
        next: f64,
    },
    Member,
    Host,
    /// `full` when turned away: a heartbeat then is no reason to ask again.
    Listening {
        retry: f64,
        full: bool,
    },
    /// Never transmits.
    Watching,
}

#[derive(Clone, PartialEq, Debug)]
enum Tag {
    Call,
    Heartbeat,
    Answer,
    Join,
    Welcome(String),
    Request,
    Report,
    Grant,
    Ack(String, u16),
    Need(String, u16),
    Check,
    Heard,
    Leave,
    Forward(u32),
    /// A grant passed on to the station behind us, which cannot wait.
    PassGrant,
    Data,
}

struct Pending {
    at: f64,
    tag: Tag,
    /// `None` for data, which is put together when it is sent.
    frame: Option<Frame>,
}

/// Something to send: our own message, or one passed on.
struct Job {
    author: String,
    to: String,
    number: u16,
    /// Address the next transmission is for, and whose it was when queued.
    hop: u8,
    hop_call: String,
    /// When it last made headway.
    touched: f64,
    blocks: Arc<Vec<Vec<u8>>>,
    /// Blocks the next hop has (or, for everyone, that have been sent).
    done: Vec<bool>,
    /// Sent in the transmission awaiting a delivery mark.
    flight: Vec<usize>,
    wait_until: Option<f64>,
    held_until: Option<f64>,
    rounds: u32,
    short: bool,
    created: f64,
    relay: bool,
    /// Who to tell what became of a passed-on message.
    report_to: Option<u8>,
    /// How many times missing blocks have been sent again to everyone.
    repairs: u32,
}

impl Job {
    fn everyone(&self) -> bool {
        self.hop == ALL
    }
    fn ready(&self) -> bool {
        self.wait_until.is_none() && self.held_until.is_none() && self.done.iter().any(|d| !d)
    }
    fn bytes(&self) -> u32 {
        (self.done.iter().filter(|d| !**d).count() * BLOCK) as u32
    }
}

struct Incoming {
    to: String,
    blocks: Vec<Option<Vec<u8>>>,
    last: f64,
    shown: bool,
    gave_up: bool,
    /// Passing it on has been arranged.
    relaying: BTreeSet<u8>,
    /// The addressee has answered for itself.
    answered: bool,
    /// Tones that arrived well in the latest transfer, to tell the sender.
    tones: Mask,
    /// Who sent the latest transfer, and when to ask them for what is missing.
    source: u8,
    source_call: String,
    ask_at: f64,
    asked: u32,
}

impl Incoming {
    fn complete(&self) -> bool {
        self.blocks.iter().all(Option::is_some)
    }
    /// As for [`Incoming::received`], but covering every block after the first
    /// missing one, so that the rest are known to be missing.
    fn missing(&self) -> (u16, Vec<u8>) {
        let (base, mut have) = self.received();
        have.resize((self.blocks.len() - usize::from(base)).div_ceil(8).min(ACK_BITMAP), 0);
        (base, have)
    }
    /// How many blocks from the start have arrived, then which of those after.
    fn received(&self) -> (u16, Vec<u8>) {
        let base = self.blocks.iter().position(Option::is_none).unwrap_or(self.blocks.len());
        let mut out = vec![0u8; ACK_BITMAP];
        for (i, _) in
            self.blocks.iter().skip(base).take(ACK_BITMAP * 8).enumerate().filter(|(_, b)| b.is_some())
        {
            out[i / 8] |= 1 << (i % 8);
        }
        while out.last() == Some(&0) {
            out.pop();
        }
        (base as u16, out)
    }
}

/// A transfer overheard, whose addressee may need us to answer for it.
struct Watch {
    key: (String, u16),
    until: f64,
    author_address: u8,
    target: u8,
}

pub struct Node {
    config: Config,
    state: State,
    random: crate::fec::Sequence,
    net: u16,
    address: u8,
    host: u8,
    /// Our go-between, if we joined through one.
    via: Option<u8>,
    members: BTreeMap<u8, Member>,
    links: BTreeMap<String, Link>,
    succession: [u8; 3],
    /// Addresses heard directly, and when.
    heard: BTreeMap<u8, f64>,
    /// Stations we are go-between for.
    sponsoring: BTreeMap<u8, String>,
    sponsoring_wait: BTreeSet<String>,
    last_host: f64,
    /// When any station of any net was last heard, and when looking began.
    heard_net: f64,
    searched_since: f64,
    last_heartbeat: f64,
    next_heartbeat: f64,
    /// Where the next heartbeat's callsign list starts.
    rotate: usize,
    check_until: Option<f64>,
    /// How many times we have asked whether the host is still there.
    checks: u32,
    queue: Vec<Pending>,
    /// Our own transmission is on the air until this.
    sending_until: f64,
    /// Someone else has been granted the channel until this.
    quiet_until: f64,
    last_activity: f64,
    window: f64,
    requests: Vec<(u8, f64, u32)>,
    granted_until: f64,
    requested_at: Option<f64>,
    turn_until: f64,
    /// The data waiting to go is short enough to need no turn.
    unasked: bool,
    /// Who we, as host, last gave a turn.
    granted_to: u8,
    /// Our messages for everyone, and those we passed on, already sent.
    kept: Vec<Job>,
    /// The latest message for everyone that we have whole.
    latest: Option<(String, u16, f64)>,
    /// Messages for everyone the host has and we never heard, with how often
    /// we asked. `None` until the first heartbeat after joining, so that what
    /// was sent before is not asked for.
    wanted: Option<Vec<(String, u16, u32)>>,
    last_report: f64,
    reported_hears: u16,
    /// A station granted a turn, not yet heard.
    expected: Option<(u8, f64)>,
    missed: u16,
    outbox: Vec<Job>,
    inbox: BTreeMap<(String, u16), Incoming>,
    watches: Vec<Watch>,
    next_number: u16,
    forwards: u32,
    events: Vec<Event>,
}

impl Node {
    pub fn new(config: Config, seed: u32) -> Self {
        let mut random = crate::fec::Sequence::new(seed.wrapping_mul(2_654_435_761));
        for _ in 0..16 {
            random.word();
        }
        let next_number = random.word() as u16;
        Self {
            config,
            state: State::Off,
            random,
            net: 0,
            address: 0,
            host: 0,
            via: None,
            members: BTreeMap::new(),
            links: BTreeMap::new(),
            succession: [0; 3],
            heard: BTreeMap::new(),
            sponsoring: BTreeMap::new(),
            sponsoring_wait: BTreeSet::new(),
            last_host: 0.0,
            heard_net: f64::MIN,
            searched_since: 0.0,
            last_heartbeat: f64::MIN,
            next_heartbeat: f64::MIN,
            rotate: 0,
            check_until: None,
            checks: 0,
            queue: Vec::new(),
            sending_until: 0.0,
            quiet_until: 0.0,
            last_activity: 0.0,
            window: f64::MIN,
            requests: Vec::new(),
            granted_until: 0.0,
            requested_at: None,
            turn_until: 0.0,
            unasked: false,
            granted_to: 0,
            kept: Vec::new(),
            latest: None,
            wanted: None,
            last_report: f64::MIN,
            reported_hears: 0,
            expected: None,
            missed: 0,
            outbox: Vec::new(),
            inbox: BTreeMap::new(),
            watches: Vec::new(),
            next_number,
            forwards: 0,
            events: Vec::new(),
        }
    }

    pub fn role(&self) -> Role {
        match self.state {
            State::Off => Role::Off,
            State::Searching { .. } => Role::Searching,
            State::Joining { .. } => Role::Joining,
            State::Member => Role::Member,
            State::Host => Role::Host,
            State::Listening { .. } => Role::Listening,
            State::Watching => Role::Watching,
        }
    }

    pub fn net(&self) -> u16 {
        self.net
    }
    pub fn address(&self) -> u8 {
        self.address
    }
    pub fn call(&self) -> &str {
        &self.config.call
    }
    pub fn via(&self) -> Option<&str> {
        self.via.and_then(|a| self.members.get(&a)).map(|m| m.call.as_str())
    }

    pub fn members(&self) -> Vec<MemberInfo> {
        self.members
            .iter()
            .filter(|(_, m)| !m.call.is_empty())
            .map(|(&address, m)| MemberInfo {
                address,
                call: m.call.clone(),
                sponsored: m.sponsored,
                host: address == self.host,
                snr_db: self.links.get(&m.call).and_then(|l| l.snr_db),
            })
            .collect()
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// Changes what the station may do, for instance when the radio is moved.
    pub fn set_permissions(&mut self, may_host: bool, may_relay: bool) {
        self.config.may_host = may_host;
        self.config.may_relay = may_relay;
        if !may_relay {
            self.sponsoring.clear();
        }
        if !may_host && matches!(self.state, State::Host) {
            self.leave();
            self.state = State::Listening { retry: self.sending_until + 60.0, full: false };
        }
    }

    pub fn set_wide(&mut self, wide: bool) {
        self.config.wide = wide;
    }

    /// Drops anything waiting to be sent, while transmitting is not allowed.
    pub fn discard_pending(&mut self) {
        self.queue.clear();
    }

    pub fn start(&mut self, now: f64) {
        if matches!(self.state, State::Off) {
            self.queue.clear();
            self.search(now);
        }
    }

    /// Follows what is sent and never transmits.
    pub fn watch(&mut self) {
        self.halt();
        self.state = State::Watching;
    }

    /// Switches off politely: says goodbye, then nothing more.
    pub fn stop(&mut self) {
        self.leave();
        self.state = State::Off;
    }

    /// The operator's STOP: nothing further is sent.
    pub fn halt(&mut self) {
        self.queue.clear();
        self.state = State::Off;
    }

    fn leave(&mut self) {
        self.queue.clear();
        let successor = match self.state {
            State::Host => self.succession[0],
            State::Member => 0,
            _ => return,
        };
        let frame = self.frame(ALL, Body::Leave { successor, merge: 0 });
        self.push(0.0, Tag::Leave, Some(frame));
    }

    /// Queues a message to one member, or to everyone when `to` is `None`.
    pub fn send(&mut self, now: f64, to: Option<&str>, content: &Content) -> Result<u16, String> {
        if matches!(self.state, State::Off) {
            return Err("The net is switched off.".into());
        }
        if matches!(self.state, State::Watching) {
            return Err("You are only listening. Switch the net on to send.".into());
        }
        let (to, hop) = match to {
            None => (String::new(), ALL),
            Some(call) => {
                let found = self.members.iter().find(|(_, m)| m.call == call);
                let Some((&address, _)) = found.filter(|(&a, _)| a != self.address) else {
                    return Err(format!("{call} is not on the net."));
                };
                (call.to_string(), address)
            }
        };
        if self.outbox.iter().filter(|j| !j.relay).count() >= OUTBOX {
            return Err("Too many messages are waiting.".into());
        }
        let blocks = message::pack(content)?;
        self.next_number = self.next_number.wrapping_add(1);
        let number = self.next_number;
        self.outbox.push(Job {
            author: self.config.call.clone(),
            hop_call: to.clone(),
            touched: now,
            to,
            number,
            hop,
            done: vec![false; blocks.len()],
            blocks: Arc::new(blocks),
            flight: Vec::new(),
            wait_until: None,
            held_until: None,
            rounds: 0,
            short: content.kind.is_short(),
            created: now,
            relay: false,
            report_to: None,
            repairs: 0,
        });
        self.events.push(Event::Delivery { number, state: Delivery::Waiting });
        Ok(number)
    }

    fn frame(&self, dest: u8, body: Body) -> Frame {
        Frame {
            net: self.net,
            source: self.address,
            dest,
            repeater: self.config.repeater,
            call: self.config.call.clone(),
            origin: None,
            body,
        }
    }

    fn push(&mut self, at: f64, tag: Tag, frame: Option<Frame>) {
        self.queue.retain(|p| p.tag != tag);
        self.queue.push(Pending { at, tag, frame });
    }

    fn cancel(&mut self, tag: &Tag) {
        self.queue.retain(|p| p.tag != *tag);
    }

    fn queued(&self, tag: &Tag) -> bool {
        self.queue.iter().any(|p| p.tag == *tag)
    }

    /// A random time between `low` and `high` seconds.
    fn random(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * f64::from(self.random.word()) / f64::from(u32::MAX)
    }

    fn slot(&mut self) -> f64 {
        WINDOW_LEAD_S + f64::from(self.random.word() % SLOTS) * SLOT_S
    }

    fn search(&mut self, now: f64) {
        self.net = 0;
        self.address = 0;
        self.host = 0;
        self.via = None;
        self.members.clear();
        self.heard.clear();
        self.sponsoring.clear();
        self.sponsoring_wait.clear();
        self.requests.clear();
        self.watches.clear();
        self.check_until = None;
        self.requested_at = None;
        self.wanted = None;
        self.queue.retain(|p| p.tag == Tag::Leave);
        let wait = LISTEN_S + self.random(0.0, 4.0);
        self.searched_since = now;
        self.state = State::Searching { calls: 0, next: now + wait, answers: Vec::new() };
    }

    fn join(&mut self, now: f64, net: u16, via: Option<(u8, String)>, host: u8) {
        self.net = net;
        self.address = 0;
        self.host = host;
        self.queue.clear();
        let wait = self.random(0.5, 4.0);
        self.state = State::Joining { via, tries: 0, next: now + wait };
    }

    fn become_host(&mut self, now: f64) {
        if self.net == 0 {
            self.net = (self.random.word() as u16).max(1);
            self.address = 1;
            self.members.clear();
        } else {
            self.members.remove(&self.host);
        }
        self.host = self.address;
        self.via = None;
        let me = self.members.entry(self.address).or_default();
        me.call = self.config.call.clone();
        me.sponsored = false;
        me.willing = true;
        for member in self.members.values_mut() {
            member.last_seen = now;
        }
        self.state = State::Host;
        self.check_until = None;
        self.requests.clear();
        self.queue.retain(|p| !matches!(p.tag, Tag::Request | Tag::Report | Tag::Check));
        self.push(now + 1.0, Tag::Heartbeat, None);
        self.events.push(Event::Notice("You are now the host of this net.".into()));
    }

    /// Hosts choose who would take over: willing members that hear the most.
    fn choose_successors(&mut self) {
        let mut willing: Vec<(u32, u64, u8)> = self
            .members
            .iter()
            .filter(|(&a, m)| a != self.address && m.willing && !m.sponsored)
            .map(|(&a, m)| (u32::MAX - m.hears.count_ones(), (m.joined * 1000.0) as u64, a))
            .collect();
        willing.sort_unstable();
        self.succession = std::array::from_fn(|i| willing.get(i).map_or(0, |w| w.2));
    }

    fn heartbeat(&mut self, now: f64) -> Frame {
        self.choose_successors();
        let bit = |a: u8| 1u16 << (a - 1);
        let mut h = Heartbeat {
            members: self.members.keys().fold(0, |m, &a| m | bit(a)),
            sponsored: self.members.iter().filter(|(_, m)| m.sponsored).fold(0, |m, (&a, _)| m | bit(a)),
            succession: self.succession,
            listed: 0,
            calls: Vec::new(),
            latest: self.latest.as_ref().filter(|l| now - l.2 < MISSED_S).map(|l| (l.0.clone(), l.1)),
        };
        // As many callsigns as keep the heartbeat short; the rest go next time.
        let addresses: Vec<u8> = self.members.keys().copied().collect();
        let mut chosen = BTreeSet::new();
        for i in 0..addresses.len() {
            let at = (self.rotate + i) % addresses.len();
            chosen.insert(addresses[at]);
            h.listed = chosen.iter().fold(0, |m, &a| m | bit(a));
            h.calls = chosen.iter().map(|a| self.members[a].call.clone()).collect();
            let frame = self.frame(ALL, Body::Heartbeat(h.clone()));
            if Burst::control(frame.encode()).seconds() > 5.0 {
                chosen.remove(&addresses[at]);
                break;
            }
        }
        self.rotate = (self.rotate + chosen.len()) % addresses.len().max(1);
        h.listed = chosen.iter().fold(0, |m, &a| m | bit(a));
        h.calls = chosen.iter().map(|a| self.members[a].call.clone()).collect();
        self.frame(ALL, Body::Heartbeat(h))
    }

    fn hears(&self, now: f64) -> u16 {
        self.heard
            .iter()
            .filter(|(&a, &t)| now - t < HEARS_FOR_S && (1..=MAX_MEMBERS as u8).contains(&a))
            .fold(0, |m, (&a, _)| m | 1 << (a - 1))
    }

    fn sponsored(&self, address: u8) -> bool {
        self.members.get(&address).is_some_and(|m| m.sponsored)
    }

    /// Takes a burst as the modem made it out. `now` is when it ended.
    pub fn receive(&mut self, now: f64, heard: &Heard) {
        if matches!(self.state, State::Off) {
            return;
        }
        self.last_activity = now;
        let Some(frame) = heard.control.as_deref().and_then(Frame::decode) else { return };
        // Addresses out of range are from nothing that follows the specification.
        let bad = |a: u8| usize::from(a) > MAX_MEMBERS;
        let (origin, _) = frame.from();
        let welcomed = matches!(&frame.body, Body::Welcome { address, .. } if *address == 0 || bad(*address));
        if frame.call == self.config.call
            || frame.repeater != self.config.repeater
            || bad(frame.source)
            || bad(origin)
            || welcomed
        {
            return;
        }
        let link = self.links.entry(frame.call.clone()).or_default();
        link.snr_db = Some(link.snr_db.map_or(heard.snr_db, |s| 0.5 * (s + heard.snr_db)));
        if frame.net != 0 {
            self.heard_net = now;
        }
        if matches!(self.state, State::Watching) {
            self.watched(now, &frame, heard);
            return;
        }
        let ours = self.net != 0 && frame.net == self.net;
        if ours && frame.source != 0 {
            self.heard.insert(frame.source, now);
            if self.expected.is_some_and(|e| e.0 == frame.from().0 || e.0 == frame.source) {
                self.expected = None;
            }
            if let Some(m) = self.members.get_mut(&frame.from().0) {
                m.last_seen = now;
            }
            if let Some(m) = self.members.get_mut(&frame.source) {
                m.last_seen = now;
            }
        }
        match &frame.body {
            Body::Call { .. } => self.on_call(now, &frame, heard.snr_db),
            Body::Heartbeat(h) => self.on_heartbeat(now, &frame, h),
            Body::Net { hears_host, can_relay, heard_db } => {
                if frame.dest == self.address {
                    self.tell(&frame, level_for_snr(f32::from(*heard_db)));
                }
                if *hears_host && *can_relay {
                    // One answer is enough.
                    self.cancel(&Tag::Answer);
                }
                if let State::Searching { answers, .. } = &mut self.state {
                    if *hears_host && *can_relay {
                        answers.push((frame.source, frame.call.clone(), heard.snr_db, frame.net));
                    }
                }
            }
            Body::Join { willing } => {
                // The caller got in, so needs no answer from us.
                self.cancel(&Tag::Answer);
                self.on_join(now, &frame, *willing)
            }
            Body::Welcome { call, address, level } => {
                if *call == self.config.call {
                    self.tell(&frame, *level);
                }
                self.on_welcome(now, &frame, call, *address)
            }
            Body::Full { call } => {
                if *call == self.config.call {
                    self.events.push(Event::Notice("The net is full. Listening.".into()));
                    self.queue.clear();
                    self.state = State::Listening { retry: now + RETRY_S, full: true };
                } else if self.sponsoring_wait.remove(call) {
                    self.forward(now + 0.5, &frame);
                }
            }
            Body::Data { author, to, number, total, left } => {
                let size = (usize::from(*total), usize::from(*left));
                self.on_data(now, &frame, (author.clone(), *number), to, size, heard)
            }
            _ if !ours => {}
            Body::Request { bytes } => self.on_request(now, &frame, *bytes),
            Body::Grant { holder, seconds } => self.on_grant(now, &frame, *holder, f64::from(*seconds)),
            Body::Ack { author, number, stage, base, have, tones, level } => {
                let received = (usize::from(*base), have.as_slice());
                if frame.dest == self.address {
                    self.tell(&frame, *level);
                }
                self.on_ack(now, &frame, (author.clone(), *number), *stage, received, Mask(*tones))
            }
            Body::Need { author, number, base, have, tones, level } => {
                let key = (author.clone(), *number);
                self.on_need(now, &frame, &key, (usize::from(*base), have), Mask(*tones), *level)
            }
            Body::Report { hears, missed, willing, levels } => {
                let (from, _) = frame.from();
                // The report is for the host, but everyone learns from it.
                let mine = 1u16.checked_shl(u32::from(self.address).wrapping_sub(1)).unwrap_or(0);
                if hears & mine != 0 {
                    let before = (hears & (mine - 1)).count_ones() as usize;
                    let level = levels.get(before).copied().unwrap_or(0);
                    let call = frame.from().1.to_string();
                    if level > 0 {
                        self.links.entry(call).or_default().told = Some(level.min(TOP_LEVEL));
                    }
                }
                if let Some(m) = self.members.get_mut(&from) {
                    m.hears = *hears;
                    m.willing = *willing;
                }
                self.make_up(now, from, *missed);
                self.pass_up(now, &frame);
            }
            Body::Check => {
                if matches!(self.state, State::Host) {
                    self.push(now + 0.5, Tag::Heartbeat, None);
                } else if now - self.last_host < HOST_RECENT_S {
                    let at = now + self.random(1.0, 6.0);
                    let seconds = (now - self.last_host) as u8;
                    let frame = self.frame(ALL, Body::Heard { seconds });
                    self.push(at, Tag::Heard, Some(frame));
                }
            }
            Body::Heard { seconds } => {
                if matches!(self.state, State::Host) && frame.dest == self.address {
                    if f64::from(*seconds) < HOST_RECENT_S {
                        self.events
                            .push(Event::Notice("The host is still on the air; standing down.".into()));
                        self.search(now);
                    }
                } else if matches!(self.state, State::Member) {
                    self.check_until = None;
                    self.cancel(&Tag::Check);
                    self.last_host = self.last_host.max(now - f64::from(*seconds));
                    // Do not ask again at once.
                    self.last_host = self.last_host.max(now - HOST_RECENT_S);
                }
            }
            Body::Leave { successor, merge } => self.on_leave(now, &frame, *successor, *merge),
        }
    }

    /// A station says which speed it can copy from us. Passed on for another,
    /// it would describe a different path.
    fn tell(&mut self, frame: &Frame, level: u8) {
        if frame.origin.is_none() && level > 0 {
            self.links.entry(frame.call.clone()).or_default().told = Some(level.min(TOP_LEVEL));
        }
    }

    /// The speed a station should use to us, for telling it.
    fn copies(&self, call: &str) -> u8 {
        self.links.get(call).and_then(|l| l.snr_db).map_or(0, level_for_snr)
    }

    /// What a station that only listens makes of a frame.
    fn watched(&mut self, now: f64, frame: &Frame, heard: &Heard) {
        match &frame.body {
            Body::Heartbeat(h) if frame.origin.is_none() => {
                if frame.net != self.net {
                    self.members.clear();
                    self.net = frame.net;
                }
                (self.host, self.last_host) = (frame.source, now);
                self.list_members(h);
            }
            Body::Data { author, to, number, total, left } => {
                let size = (usize::from(*total), usize::from(*left));
                self.on_data(now, frame, (author.clone(), *number), to, size, heard)
            }
            Body::Leave { .. } if frame.net == self.net => {
                self.members.remove(&frame.from().0);
            }
            _ => {}
        }
    }

    /// Takes the member list from a heartbeat.
    fn list_members(&mut self, h: &Heartbeat) {
        let mut calls = h.calls.iter();
        for i in 0..MAX_MEMBERS {
            let (address, bit) = (i as u8 + 1, 1u16 << i);
            let call = (h.listed & bit != 0).then(|| calls.next()).flatten();
            if h.members & bit == 0 {
                self.members.remove(&address);
                continue;
            }
            let member = self.members.entry(address).or_default();
            member.sponsored = h.sponsored & bit != 0;
            if let Some(call) = call {
                member.call = call.clone();
            }
        }
    }

    fn on_call(&mut self, now: f64, frame: &Frame, snr: f32) {
        match self.state {
            State::Searching { .. } => {
                let wait = self.random(5.0, 10.0);
                if let State::Searching { next, calls, .. } = &mut self.state {
                    // Someone else is looking too; let one of us go first.
                    if *calls < CALLS {
                        *next = next.max(now + wait);
                    }
                }
            }
            State::Host => {
                if now - self.last_heartbeat > 10.0 {
                    let at = now + self.random(0.8, 3.0);
                    self.push(at, Tag::Heartbeat, None);
                }
            }
            State::Member if self.via.is_none() => {
                // The host answers first; members only if it does not.
                let at = now + self.random(6.0, 14.0);
                let body = Body::Net {
                    heard_db: snr.clamp(-20.0, 60.0) as i8,
                    hears_host: now - self.last_host < HOST_RECENT_S,
                    can_relay: self.config.may_relay && !self.config.repeater,
                };
                let answer = self.frame(frame.source, body);
                self.push(at, Tag::Answer, Some(answer));
            }
            _ => {}
        }
    }

    fn on_heartbeat(&mut self, now: f64, frame: &Frame, h: &Heartbeat) {
        let relayed = frame.origin.is_some();
        let (host, _) = frame.from();
        match &self.state {
            State::Searching { .. } | State::Listening { full: false, .. } if !relayed => {
                self.join(now, frame.net, None, host);
                return;
            }
            State::Joining { via: Some(_), .. } if !relayed => {
                // The host itself can be heard after all.
                self.join(now, frame.net, None, host);
                return;
            }
            State::Host => {
                self.two_hosts(now, frame, h);
                return;
            }
            State::Member => {}
            _ => return,
        }
        if frame.net != self.net {
            return;
        }
        if self.via.is_some() && !relayed {
            self.join(now, frame.net, None, host);
            return;
        }
        if relayed && self.via != Some(frame.source) {
            return;
        }
        if !relayed && host != self.host && now - self.last_host < HOST_RECENT_S {
            // Someone took over from a host we still hear: tell them.
            let seconds = (now - self.last_host) as u8;
            let at = now + self.random(1.0, 8.0);
            let answer = self.frame(host, Body::Heard { seconds });
            self.push(at, Tag::Heard, Some(answer));
            return;
        }
        self.host = host;
        self.last_host = now;
        self.window = now;
        self.check_until = None;
        self.cancel(&Tag::Check);
        self.succession = h.succession;
        self.list_members(h);
        let mine = self.members.get(&self.address);
        if mine.is_none_or(|m| !m.call.is_empty() && m.call != self.config.call) {
            let via = self.via.and_then(|a| self.members.get(&a).map(|m| (a, m.call.clone())));
            self.join(now, frame.net, via, host);
            return;
        }
        if self.via.is_none() {
            self.missed_one(now, h);
        }
        // A go-between passes it on.
        if !self.sponsoring.is_empty() && !relayed {
            self.sponsoring
                .retain(|a, _| h.members & (1 << (*a - 1)) != 0 && h.sponsored & (1 << (*a - 1)) != 0);
            if !self.sponsoring.is_empty() {
                self.forward(now + 0.5, frame);
            }
        }
        self.ask_for_turn(now);
    }

    /// Asks for the host's latest message for everyone if we never heard it.
    fn missed_one(&mut self, now: f64, h: &Heartbeat) {
        let first = self.wanted.is_none();
        let wanted = self.wanted.get_or_insert_with(Vec::new);
        let Some((author, number)) = &h.latest else { return };
        let key = (author.clone(), *number);
        if *author == self.config.call || self.inbox.contains_key(&key) {
            return;
        }
        let at = wanted.iter().position(|w| (&w.0, w.1) == (author, *number)).unwrap_or_else(|| {
            if wanted.len() >= INBOX {
                wanted.remove(0);
            }
            // What was sent before we joined is left alone.
            wanted.push((author.clone(), *number, if first { NEEDS } else { 0 }));
            wanted.len() - 1
        });
        if wanted[at].2 >= NEEDS {
            return;
        }
        wanted[at].2 += 1;
        let at = now + self.slot();
        self.ask_missing(at, &key, self.host, (0, Vec::new()), Mask::wide());
    }

    fn ask_missing(&mut self, at: f64, key: &(String, u16), of: u8, have: (u16, Vec<u8>), tones: Mask) {
        let level = self.members.get(&of).map_or(0, |m| self.copies(&m.call));
        let (base, have) = have;
        let body = Body::Need { author: key.0.clone(), number: key.1, base, have, tones: tones.0, level };
        let frame = self.frame(of, body);
        self.push(at, Tag::Need(key.0.clone(), key.1), Some(frame));
    }

    /// Another station misses part of a message for everyone.
    fn on_need(
        &mut self,
        now: f64,
        frame: &Frame,
        key: &(String, u16),
        (base, have): (usize, &[u8]),
        tones: Mask,
        level: u8,
    ) {
        let missing = |i: usize| {
            i >= base
                && (have.is_empty()
                    || have.get((i - base) / 8).is_some_and(|b| b & (1 << ((i - base) % 8)) == 0))
        };
        if frame.dest != self.address {
            // If that covers what we miss, one question is enough.
            if let Some(entry) = self.inbox.get_mut(key) {
                if entry.blocks.iter().enumerate().all(|(i, b)| b.is_some() || missing(i)) {
                    entry.ask_at = now + NEED_AGAIN_S;
                    self.cancel(&Tag::Need(key.0.clone(), key.1));
                }
            } else {
                self.cancel(&Tag::Need(key.0.clone(), key.1));
            }
            return;
        }
        self.window = now;
        self.tell(frame, level);
        if frame.origin.is_none() {
            self.links.entry(frame.call.clone()).or_default().tones = Some(tones);
        }
        let same = |j: &Job| j.everyone() && j.author == key.0 && j.number == key.1;
        if let Some(job) = self.outbox.iter_mut().find(|j| same(j)) {
            // Still going out: add what this station lost.
            job.done.iter_mut().enumerate().filter(|(i, _)| missing(*i)).for_each(|(_, d)| *d = false);
        } else if let Some(at) = self.kept.iter().position(same) {
            if self.kept[at].repairs >= REPAIRS {
                return;
            }
            let mut job = self.kept.remove(at);
            job.repairs += 1;
            job.rounds = 0;
            job.touched = now;
            job.done.iter_mut().enumerate().filter(|(i, _)| missing(*i)).for_each(|(_, d)| *d = false);
            job.short = job.done.iter().filter(|d| !**d).count() <= 8;
            self.outbox.push(job);
        } else if self.inbox.get(key).is_some_and(|e| e.to.is_empty()) {
            // Not ours, but we have it.
            let before = self.outbox.len();
            self.pass_on(now, key, ALL, None);
            if let Some(job) = self.outbox.get_mut(before) {
                job.done.iter_mut().enumerate().for_each(|(i, d)| *d = !missing(i));
                job.repairs = 1;
            }
        }
        self.ask_for_turn(now);
    }

    fn two_hosts(&mut self, now: f64, frame: &Frame, h: &Heartbeat) {
        if frame.origin.is_some() {
            return;
        }
        let theirs = h.members.count_ones() as usize;
        let lose = if frame.net == self.net {
            // Two successors at once: the higher address steps down. The same
            // address can be held twice after a split, so callsigns decide then.
            (frame.source, frame.call.as_str()) < (self.address, self.config.call.as_str())
        } else {
            (theirs, self.net) > (self.members.len(), frame.net) || theirs > self.members.len()
        };
        if !lose {
            // At a random moment: several rivals answering at once would collide.
            let at = now + self.random(1.0, 9.0);
            self.push(at, Tag::Heartbeat, None);
            return;
        }
        self.events.push(Event::Notice(format!("{} is also hosting; joining them.", frame.call)));
        if frame.net == self.net {
            // Join again, so that no two stations share an address.
            self.members.clear();
            self.join(now, frame.net, None, frame.source);
            return;
        }
        let goodbye = self.frame(ALL, Body::Leave { successor: 0, merge: frame.net });
        self.members.clear();
        self.join(now + 3.0, frame.net, None, frame.source);
        self.push(now + 0.5, Tag::Leave, Some(goodbye));
    }

    fn on_join(&mut self, now: f64, frame: &Frame, willing: bool) {
        let (_, newcomer) = frame.from();
        let newcomer = newcomer.to_string();
        if matches!(self.state, State::Host) {
            if frame.dest != self.address || (frame.net != self.net) {
                return;
            }
            let sponsored = frame.origin.is_some();
            let existing = self.members.iter().find(|(_, m)| m.call == newcomer).map(|(&a, _)| a);
            let free = (1..=MAX_MEMBERS as u8).find(|a| !self.members.contains_key(a));
            let back = if sponsored { frame.source } else { 0 };
            let Some(address) = existing.or(free) else {
                let reply = self.frame(back, Body::Full { call: newcomer.clone() });
                self.push(now + 1.0, Tag::Welcome(newcomer), Some(reply));
                return;
            };
            let member = self.members.entry(address).or_default();
            member.call = newcomer.clone();
            member.sponsored = sponsored;
            member.willing = willing;
            member.last_seen = now;
            if member.joined == 0.0 {
                member.joined = now;
            }
            let level = if sponsored { 0 } else { self.copies(&newcomer) };
            let reply = self.frame(back, Body::Welcome { call: newcomer.clone(), address, level });
            self.push(now + 1.0, Tag::Welcome(newcomer), Some(reply));
        } else if matches!(self.state, State::Member)
            && frame.dest == self.address
            && frame.origin.is_none()
            && self.via.is_none()
            && self.config.may_relay
            && !self.config.repeater
        {
            self.sponsoring_wait.insert(newcomer);
            let mut onward = frame.clone();
            onward.net = self.net;
            self.pass_up_as(now + 0.5, &onward);
        }
    }

    fn on_welcome(&mut self, now: f64, frame: &Frame, call: &str, address: u8) {
        if *call == self.config.call {
            let State::Joining { via, .. } = &self.state else { return };
            let via = via.clone();
            if frame.net != self.net || via.as_ref().is_some_and(|v| v.0 != frame.source) {
                return;
            }
            self.address = address;
            self.host = frame.from().0;
            self.via = via.as_ref().map(|v| v.0);
            let me = self.members.entry(address).or_default();
            me.call = self.config.call.clone();
            me.sponsored = via.is_some();
            if let Some((a, call)) = via {
                self.members.entry(a).or_default().call = call;
            }
            self.members.entry(self.host).or_default().call = frame.from().1.to_string();
            self.state = State::Member;
            self.last_host = now;
            self.cancel(&Tag::Join);
            self.last_report = f64::MIN;
            self.reported_hears = 0;
            self.wanted = None;
            self.window = now;
            self.events.push(Event::Notice("Joined the net.".into()));
        } else if self.sponsoring_wait.remove(call) && frame.dest == self.address && frame.net == self.net {
            self.sponsoring.insert(address, call.to_string());
            let member = self.members.entry(address).or_default();
            member.call = call.to_string();
            member.sponsored = true;
            self.forward(now + 0.5, frame);
        }
    }

    fn on_request(&mut self, now: f64, frame: &Frame, bytes: u32) {
        let (from, _) = frame.from();
        if matches!(self.state, State::Host) {
            if frame.dest != self.address || !self.members.contains_key(&from) {
                return;
            }
            match self.requests.iter_mut().find(|r| r.0 == from) {
                Some(r) => r.2 = bytes,
                None => self.requests.push((from, now, bytes)),
            }
        } else {
            self.pass_up(now, frame);
        }
    }

    fn on_grant(&mut self, now: f64, frame: &Frame, holder: u8, seconds: f64) {
        if frame.origin.is_some() && self.via != Some(frame.source) {
            return;
        }
        // No turn is longer than this, whatever a frame claims.
        let seconds = seconds.min(GRANT_FM_S);
        if holder == self.address && matches!(self.state, State::Member) {
            self.cancel(&Tag::Request);
            self.requested_at = None;
            self.turn_until = now + seconds;
            self.quiet_until = 0.0;
            self.unasked = false;
            self.push(now + 0.5, Tag::Data, None);
            return;
        }
        self.quiet_until = now + seconds + 2.0;
        if matches!(self.state, State::Member) && (1..=MAX_MEMBERS as u8).contains(&holder) {
            self.expected = Some((holder, now + seconds + 3.0));
        }
        if self.sponsoring.contains_key(&holder) && frame.origin.is_none() {
            self.forward(now + 0.3, frame);
            if let Some(p) = self.queue.last_mut() {
                p.tag = Tag::PassGrant;
            }
            self.quiet_until += 4.0;
        }
    }

    fn on_leave(&mut self, now: f64, frame: &Frame, successor: u8, merge: u16) {
        let (from, _) = frame.from();
        match self.state {
            State::Host => {
                self.members.remove(&from);
                self.requests.retain(|r| r.0 != from);
            }
            State::Member if from == self.host => {
                if !self.sponsoring.is_empty() && frame.origin.is_none() {
                    self.forward(now + 0.3, frame);
                }
                if merge != 0 {
                    self.search(now);
                } else if successor == self.address {
                    self.become_host(now + 1.0);
                } else {
                    self.members.remove(&from);
                    // The successor takes over now; others wait as for silence.
                    self.last_host = now - TAKEOVER_S + 30.0;
                }
            }
            State::Member => {
                self.members.remove(&from);
                self.sponsoring.remove(&from);
                self.pass_up(now, frame);
            }
            _ => {}
        }
    }

    /// Relays recent messages for everyone from stations a member could not hear.
    fn make_up(&mut self, now: f64, member: u8, missed: u16) {
        if !matches!(self.state, State::Host) || self.config.repeater || missed == 0 {
            return;
        }
        let authors: Vec<&str> = self
            .members
            .iter()
            .filter(|(&a, _)| a != member && a != self.address && missed & (1 << (a - 1)) != 0)
            .map(|(_, m)| m.call.as_str())
            .collect();
        let due: Vec<(String, u16)> = self
            .inbox
            .iter()
            .filter(|(k, e)| e.to.is_empty() && now - e.last < MISSED_S && authors.contains(&k.0.as_str()))
            .map(|(k, _)| k.clone())
            .collect();
        for key in due {
            self.pass_on(now, &key, ALL, None);
        }
    }

    /// Sends a frame on as it was received, under our own callsign.
    fn forward(&mut self, at: f64, frame: &Frame) {
        let mut copy = frame.clone();
        copy.origin = Some(frame.origin.clone().unwrap_or((frame.source, frame.call.clone())));
        copy.source = self.address;
        copy.call = self.config.call.clone();
        // What was for us as go-between is for the station behind us.
        if let Body::Welcome { .. } | Body::Full { .. } = copy.body {
            copy.dest = 0;
        }
        self.forwards = self.forwards.wrapping_add(1);
        self.push(at, Tag::Forward(self.forwards), Some(copy));
    }

    /// Passes a frame from the station behind us on to the host.
    fn pass_up_as(&mut self, at: f64, frame: &Frame) {
        let mut copy = frame.clone();
        copy.dest = self.host;
        self.forward(at, &copy);
    }

    fn pass_up(&mut self, now: f64, frame: &Frame) {
        if frame.origin.is_none() && self.sponsoring.contains_key(&frame.source) {
            self.pass_up_as(now + 0.4, frame);
        }
    }

    fn on_data(
        &mut self,
        now: f64,
        frame: &Frame,
        key: (String, u16),
        to: &str,
        (total, left): (usize, usize),
        heard: &Heard,
    ) {
        let ours = frame.net == self.net && self.net != 0;
        if ours {
            // A turn has been used; the next request window follows.
            let direct = frame.dest != ALL;
            self.window = now + if direct { 4.0 } else { 0.0 };
            self.quiet_until = 0.0;
            self.granted_until = now;
        }
        let granted = ours && std::mem::take(&mut self.granted_to) == frame.source;
        let for_me = to.is_empty() || to == self.config.call;
        if total == 0 || total > crate::modem::MAX_BLOCKS || key.0 == self.config.call {
            return;
        }
        if !self.inbox.contains_key(&key) && self.inbox.len() >= INBOX {
            let oldest = self.inbox.iter().min_by(|a, b| a.1.last.total_cmp(&b.1.last)).map(|e| e.0.clone());
            oldest.map(|k| self.inbox.remove(&k));
        }
        let entry = self.inbox.entry(key.clone()).or_insert_with(|| Incoming {
            to: to.to_string(),
            blocks: vec![None; total],
            last: now,
            shown: false,
            gave_up: false,
            relaying: BTreeSet::new(),
            answered: false,
            tones: Mask::wide(),
            source: frame.source,
            source_call: frame.call.clone(),
            ask_at: f64::MAX,
            asked: 0,
        });
        if entry.blocks.len() != total || entry.to != to {
            return;
        }
        if !heard.blocks.is_empty() {
            entry.tones = heard.tones;
        }
        (entry.source, entry.source_call) = (frame.source, frame.call.clone());
        // With more to come there is no hurry to ask for what is missing.
        entry.ask_at = if left == 0 { now } else { now + NEED_AGAIN_S };
        for block in heard.blocks.iter().flatten() {
            if block.len() < 2 {
                continue;
            }
            let index = usize::from(u16::from_be_bytes([block[0], block[1]]));
            if index < total && entry.blocks[index].is_none() {
                entry.blocks[index] = Some(block[2..].to_vec());
                entry.asked = 0;
                entry.last = now;
            }
        }
        let have = entry.blocks.iter().filter(|b| b.is_some()).count();
        if to.is_empty()
            && entry.complete()
            && self.latest.as_ref().is_none_or(|l| (&l.0, l.1) != (&key.0, key.1))
        {
            self.latest = Some((key.0.clone(), key.1, now));
        }
        if for_me && !entry.shown {
            if entry.complete() {
                let blocks: Vec<Vec<u8>> = entry.blocks.iter().flatten().cloned().collect();
                match message::unpack(&blocks) {
                    Some(content) => {
                        entry.shown = true;
                        self.events.push(Event::Message {
                            number: key.1,
                            from: key.0.clone(),
                            direct: !to.is_empty(),
                            content,
                        });
                    }
                    None => {
                        entry.blocks.iter_mut().for_each(|b| *b = None);
                        self.events.push(Event::Notice(format!("A message from {} was damaged.", key.0)));
                    }
                }
            } else {
                self.events.push(Event::Progress { number: key.1, from: key.0.clone(), have, total });
            }
        }
        if !ours || !matches!(self.state, State::Member | State::Host) {
            return;
        }
        self.relay_data(now, frame, &key, granted);
        self.ask_for_turn(now);
    }

    /// Delivery marks for a transfer, and arranging to pass it on.
    fn relay_data(&mut self, now: f64, frame: &Frame, key: &(String, u16), granted: bool) {
        let Some(entry) = self.inbox.get(key) else { return };
        let complete = entry.complete();
        let author_address = self.members.iter().find(|(_, m)| m.call == key.0).map_or(0, |(&a, _)| a);
        let from_sponsored = frame.origin.is_none() && self.sponsoring.contains_key(&frame.source);
        if frame.dest == ALL {
            let host = matches!(self.state, State::Host);
            // Sent without asking, so it may have collided: say what came through.
            if host && frame.source != 0 && !granted {
                let stage = if complete { Stage::Held } else { Stage::Partial };
                self.mark(now + 0.5, key, frame.source, stage, None);
                if let Some(entry) = self.inbox.get_mut(key) {
                    entry.ask_at = now + NEED_AGAIN_S;
                }
            }
            if !complete || self.config.repeater {
                return;
            }
            if host {
                let bit = if frame.source == 0 { 0 } else { 1u16 << (frame.source - 1) };
                let needed = self.members.iter().any(|(&a, m)| {
                    a != self.address
                        && a != frame.source
                        && m.call != key.0
                        && !m.sponsored
                        && m.hears & bit == 0
                });
                if needed {
                    self.pass_on(now, key, ALL, None);
                }
                // Those behind a go-between are its business.
            } else if from_sponsored {
                self.pass_on(now, key, ALL, None);
            }
            let behind: Vec<u8> = self
                .sponsoring
                .iter()
                .filter(|(&a, c)| a != frame.source && **c != key.0)
                .map(|(&a, _)| a)
                .collect();
            for address in behind {
                self.pass_on(now, key, address, None);
            }
            return;
        }
        let target = frame.dest;
        // A station behind us cannot hear the host, so we answer for it at once.
        let behind_us = self.sponsoring.contains_key(&target) && frame.source == self.host;
        if target == self.address {
            let stage = if !complete { Stage::Partial } else { Stage::Delivered };
            self.mark(now + 0.5, key, frame.source, stage, None);
        } else if behind_us {
            let stage = if complete { Stage::Held } else { Stage::Partial };
            self.mark(now + 0.5, key, frame.source, stage, None);
            if complete {
                self.pass_on(now, key, target, Some(author_address));
            }
        } else if !self.config.repeater {
            let mine = match self.state {
                // A go-between answers for those behind it.
                State::Member => from_sponsored || self.sponsoring.contains_key(&target),
                // For a station behind a go-between, only if nobody who
                // could be its go-between hears the author.
                State::Host => {
                    !self.sponsored(target)
                        || frame.source == 0
                        || !self
                            .members
                            .values()
                            .any(|m| !m.sponsored && m.hears & (1 << (frame.source - 1)) != 0)
                }
                _ => false,
            };
            if mine {
                // Give the addressee its chance to answer first.
                let wait =
                    if self.sponsored(target) && matches!(self.state, State::Host) { 2.0 } else { 0.0 };
                self.watches.retain(|w| w.key != *key);
                self.watches.push(Watch {
                    key: key.clone(),
                    until: now + STAND_IN_S + wait,
                    author_address: frame.source,
                    target,
                });
            }
        }
    }

    fn mark(&mut self, at: f64, key: &(String, u16), dest: u8, stage: Stage, origin: Option<(u8, String)>) {
        let Some(entry) = self.inbox.get(key) else { return };
        let (base, have) = entry.received();
        let level = self.copies(&entry.source_call);
        let tones = entry.tones.0;
        let body = Body::Ack { author: key.0.clone(), number: key.1, stage, base, have, tones, level };
        let mut frame = self.frame(dest, body);
        frame.origin = origin;
        self.push(at, Tag::Ack(key.0.clone(), key.1), Some(frame));
    }

    /// Queues a received message for another hop.
    fn pass_on(&mut self, now: f64, key: &(String, u16), hop: u8, report_to: Option<u8>) {
        let Some(entry) = self.inbox.get_mut(key) else { return };
        if !entry.complete() || !entry.relaying.insert(hop) {
            return;
        }
        let blocks: Vec<Vec<u8>> = entry.blocks.iter().flatten().cloned().collect();
        let short = blocks.len() <= 8;
        let to = entry.to.clone();
        let hop_call = self.members.get(&hop).map_or_else(String::new, |m| m.call.clone());
        self.outbox.push(Job {
            author: key.0.clone(),
            hop_call,
            touched: now,
            to,
            number: key.1,
            hop,
            done: vec![false; blocks.len()],
            blocks: Arc::new(blocks),
            flight: Vec::new(),
            wait_until: None,
            held_until: None,
            rounds: 0,
            short,
            created: now,
            relay: true,
            report_to,
            repairs: 0,
        });
    }

    fn on_ack(
        &mut self,
        now: f64,
        frame: &Frame,
        key: (String, u16),
        stage: Stage,
        (base, have): (usize, &[u8]),
        tones: Mask,
    ) {
        if frame.net != self.net {
            return;
        }
        // Someone answered, so we need not.
        if let Some(entry) = self.inbox.get_mut(&key) {
            entry.answered |= entry.to == frame.from().1;
        }
        let watched = self.watches.iter().position(|w| w.key == key && w.target == frame.from().0);
        if let Some(at) = watched {
            let watch = self.watches.remove(at);
            let unheard = self
                .members
                .get(&watch.author_address)
                .is_some_and(|m| watch.target == 0 || m.hears & (1 << (watch.target - 1)) == 0);
            if unheard && matches!(self.state, State::Host) {
                let mut onward = frame.clone();
                onward.dest = watch.author_address;
                self.forward(now + 1.0, &onward);
            }
        }
        if frame.dest != self.address {
            // Answers to stations behind us, and from them.
            if frame.origin.is_none() {
                if self.sponsoring.contains_key(&frame.dest) {
                    self.forward(now + 0.4, frame);
                } else {
                    self.pass_up(now, frame);
                }
            }
            if matches!(self.state, State::Member | State::Host) {
                self.window = now;
            }
            return;
        }
        let from_call = frame.from().1.to_string();
        let found = self.outbox.iter().position(|j| {
            j.author == key.0
                && j.number == key.1
                // A relaying station may answer in the addressee's place.
                && (j.hop == frame.from().0 || j.hop == frame.source || j.everyone() || stage == Stage::Held)
        });
        let Some(index) = found else {
            self.pass_up(now, frame);
            return;
        };
        self.window = now;
        // A mark passed on for another station describes a different path.
        if frame.origin.is_none() {
            self.links.entry(from_call.clone()).or_default().tones = Some(tones);
        }
        let job = &mut self.outbox[index];
        let before = job.done.iter().filter(|d| **d).count();
        for (i, done) in job.done.iter_mut().enumerate() {
            let after = i.checked_sub(base);
            if after.is_none_or(|a| have.get(a / 8).is_some_and(|b| b & (1 << (a % 8)) != 0)) {
                *done = true;
            }
        }
        let progress = job.done.iter().filter(|d| **d).count() > before;
        let lost = job.flight.iter().filter(|&&i| !job.done[i]).count();
        let sent = job.flight.len();
        job.flight.clear();
        job.wait_until = None;
        job.rounds = if progress { 0 } else { job.rounds + 1 };
        if progress {
            job.touched = now;
        }
        let (number, relay) = (job.number, job.relay);
        if sent > 0 {
            let link = self.links.entry(from_call).or_default();
            if lost == 0 {
                link.offset = (link.offset + 1).min(3);
            } else if lost * 4 > sent {
                link.offset = (link.offset - 1).max(-6);
            }
        }
        match stage {
            // The host has it, and sees to those who do not.
            Stage::Held | Stage::Delivered if self.outbox[index].everyone() => self.sent_to_all(now, index),
            Stage::Delivered => self.finish_job(now, index, Delivery::Delivered),
            Stage::Failed => self.finish_job(now, index, Delivery::Failed),
            Stage::Held if !relay => {
                let job = &mut self.outbox[index];
                job.done.iter_mut().for_each(|d| *d = true);
                if job.held_until.is_none() {
                    job.held_until = Some(now + HELD_WAIT_S);
                    self.events.push(Event::Delivery { number, state: Delivery::Held });
                }
            }
            _ => {
                if self.outbox[index].rounds >= ROUNDS {
                    self.finish_job(now, index, Delivery::Failed);
                }
            }
        }
        self.ask_for_turn(now);
    }

    /// A message for everyone has gone out whole. It is kept for a while, for
    /// stations that missed some of it.
    fn sent_to_all(&mut self, now: f64, index: usize) {
        let mut job = self.outbox.remove(index);
        if !job.relay && job.repairs == 0 {
            self.events.push(Event::Delivery { number: job.number, state: Delivery::Sent });
        }
        if job.repairs == 0 {
            self.latest = Some((job.author.clone(), job.number, now));
        }
        job.done.iter_mut().for_each(|d| *d = true);
        job.flight.clear();
        job.wait_until = None;
        self.kept.push(job);
        if self.kept.len() > KEPT {
            self.kept.remove(0);
        }
    }

    fn finish_job(&mut self, now: f64, index: usize, state: Delivery) {
        let job = self.outbox.remove(index);
        if job.everyone() && job.repairs > 0 {
            return;
        }
        if !job.relay {
            self.events.push(Event::Delivery { number: job.number, state });
        } else if let Some(author) = job.report_to.filter(|_| job.hop != ALL) {
            let key = (job.author.clone(), job.number);
            let stage = if state == Delivery::Delivered { Stage::Delivered } else { Stage::Failed };
            let origin = self.members.get(&job.hop).map(|m| (job.hop, m.call.clone()));
            self.mark(now + 1.0, &key, author, stage, origin);
        }
    }

    /// Arranges to ask for a turn when something is waiting.
    fn ask_for_turn(&mut self, now: f64) {
        if !matches!(self.state, State::Member) {
            return;
        }
        let waiting: u32 = self.outbox.iter().filter(|j| j.ready()).map(Job::bytes).sum();
        if waiting == 0 || self.turn_until > now || self.queued(&Tag::Data) {
            return;
        }
        if self.queued(&Tag::Request) || self.requested_at.is_some_and(|t| now - t < 25.0) {
            return;
        }
        let in_window = self.window + WINDOW_S > now;
        let idle = now - self.last_activity >= IDLE_S && now >= self.quiet_until;
        if !in_window && !idle {
            return;
        }
        let at = if in_window { self.window.max(now) + self.slot() } else { now + self.random(0.0, 3.0) };
        // Asking for a turn takes as long as a short message does.
        if self.via.is_none() && self.next_job().is_some_and(|i| self.quick(&self.outbox[i])) {
            self.unasked = true;
            self.push(at, Tag::Data, None);
            return;
        }
        let short = self.outbox.iter().any(|j| j.ready() && j.short);
        let bytes = if short { waiting.min(512) } else { waiting.max(2048) };
        let frame = self.frame(self.host, Body::Request { bytes });
        self.push(at, Tag::Request, Some(frame));
    }

    /// The speed and tones for a transfer to `hop`.
    fn speed(&self, hop: u8) -> (u8, Mask) {
        let one = |address: u8| {
            let link = self.members.get(&address).and_then(|m| self.links.get(&m.call));
            // What they say they copy; until they have, what we copy from them.
            let base = link.and_then(|l| l.told.or_else(|| l.snr_db.map(level_for_snr))).unwrap_or(1);
            let offset = link.map_or(0, |l| l.offset);
            let level = (base as i8 + offset).clamp(1, TOP_LEVEL as i8) as u8;
            let full = if self.config.wide { Mask::wide() } else { Mask::narrow() };
            let mask = link.and_then(|l| l.tones).map_or(full, |t| full.and(&t));
            (level, if mask.usable() { mask } else { Mask::narrow() })
        };
        if hop != ALL {
            return one(hop);
        }
        // Everyone: what the weakest member can copy, one step to spare.
        let full = if self.config.wide { Mask::wide() } else { Mask::narrow() };
        let mut level = TOP_LEVEL;
        let mut mask = full;
        let mut any = false;
        for (&address, _) in self.members.iter().filter(|(&a, m)| a != self.address && !m.sponsored) {
            let (l, m) = one(address);
            level = level.min(l.saturating_sub(1).max(1));
            mask = mask.and(&m);
            any = true;
        }
        (if any { level } else { 1 }, if mask.usable() { mask } else { Mask::narrow() })
    }

    /// Which message goes next: short ones first, then in the order written.
    fn next_job(&self) -> Option<usize> {
        self.outbox
            .iter()
            .enumerate()
            .filter(|(_, j)| j.ready())
            .min_by(|a, b| {
                (!a.1.short, a.1.created)
                    .partial_cmp(&(!b.1.short, b.1.created))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|j| j.0)
    }

    /// Short enough to send without a turn, and not yet tried that way.
    fn quick(&self, job: &Job) -> bool {
        let left = job.done.iter().filter(|d| !**d).count();
        job.rounds == 0 && self.compose(job, QUICK_S).1.len() == left && {
            self.compose(job, QUICK_S).0.seconds() <= QUICK_S
        }
    }

    /// As much of a message as fits, and which blocks those are.
    fn compose(&self, job: &Job, seconds: f64) -> (Burst, Vec<usize>) {
        let (level, mask) = self.speed(job.hop);
        // What did not get through goes slower the next time.
        let level = level.saturating_sub(job.repairs.min(3) as u8).max(1);
        let waiting: Vec<usize> = (0..job.blocks.len()).filter(|&i| !job.done[i]).collect();
        let body = |left: usize| Body::Data {
            author: job.author.clone(),
            to: job.to.clone(),
            number: job.number,
            total: job.blocks.len() as u16,
            left: left as u16,
        };
        let control = self.frame(job.hop, body(0)).encode();
        let mut burst = Burst { control, level, mask, blocks: Vec::new() };
        let mut flight = Vec::new();
        for &i in &waiting {
            let mut block = (i as u16).to_be_bytes().to_vec();
            block.extend_from_slice(&job.blocks[i]);
            burst.blocks.push(block);
            if burst.seconds() > seconds && burst.blocks.len() > 1 {
                burst.blocks.pop();
                break;
            }
            flight.push(i);
        }
        burst.control = self.frame(job.hop, body(waiting.len() - flight.len())).encode();
        (burst, flight)
    }

    /// Puts the next transfer together. One sent without a turn is confirmed
    /// even when it is for everyone, because it may have collided.
    fn transfer(&mut self, now: f64, seconds: f64, confirmed: bool) -> Option<Burst> {
        let index = self.next_job()?;
        // Addresses change when a station joins afresh.
        let job = &mut self.outbox[index];
        if !job.everyone() {
            if let Some((&address, _)) = self.members.iter().find(|(_, m)| m.call == job.hop_call) {
                job.hop = address;
            }
        }
        let (burst, flight) = self.compose(&self.outbox[index], seconds);
        let ends = now + burst.seconds();
        let job = &mut self.outbox[index];
        let (number, tell) = (job.number, !job.relay && job.repairs == 0);
        if tell {
            self.events.push(Event::Delivery { number, state: Delivery::Sending });
        }
        if job.everyone() && !confirmed {
            flight.iter().for_each(|&i| job.done[i] = true);
            job.touched = now;
            if job.done.iter().all(|d| *d) {
                self.sent_to_all(now, index);
            }
        } else {
            job.flight = flight;
            job.wait_until = Some(ends + ACK_WAIT_S);
        }
        Some(burst)
    }

    fn grant_limit(&self) -> f64 {
        if self.config.wide {
            GRANT_FM_S
        } else {
            GRANT_HF_S
        }
    }

    /// Timers. Called from [`Node::poll`].
    fn tick(&mut self, now: f64) {
        // Delivery marks that never came.
        let mut index = 0;
        while index < self.outbox.len() {
            let job = &mut self.outbox[index];
            // Every block thought received but no word of delivery: the marks
            // came from different stations. Send it all again.
            if job.wait_until.is_none() && job.held_until.is_none() && job.done.iter().all(|d| *d) {
                job.done.iter_mut().for_each(|d| *d = false);
                job.rounds += 1;
            }
            let stalled = job.held_until.is_none() && now - job.touched > STALLED_S;
            if stalled || job.rounds >= ROUNDS || job.held_until.is_some_and(|t| now > t) {
                self.finish_job(now, index, Delivery::Failed);
                continue;
            }
            if job.wait_until.is_some_and(|t| now > t) {
                job.wait_until = None;
                job.flight.clear();
                job.rounds += 1;
                let (rounds, hop) = (job.rounds, job.hop);
                if let Some(call) = self.members.get(&hop).map(|m| m.call.clone()) {
                    let link = self.links.entry(call).or_default();
                    link.offset = (link.offset - 2).max(-6);
                    link.tones = None;
                }
                // A relay may be about to answer for them.
                if rounds >= ROUNDS {
                    self.finish_job(now, index, Delivery::Failed);
                    continue;
                }
            }
            index += 1;
        }
        // Stand in for an addressee that did not answer.
        let due: Vec<usize> =
            (0..self.watches.len()).rev().filter(|&i| now >= self.watches[i].until).collect();
        for i in due {
            let watch = self.watches.remove(i);
            let Some(entry) = self.inbox.get_mut(&watch.key) else { continue };
            // With all of it, we take it on. With part, we say so only for an
            // addressee never heard to answer: otherwise the sender would
            // count as received what only we have.
            let (complete, answered) = (entry.complete(), entry.answered);
            if complete {
                self.mark(now, &watch.key, watch.author_address, Stage::Held, None);
                self.pass_on(now, &watch.key, watch.target, Some(watch.author_address));
            } else if !answered {
                self.mark(now, &watch.key, watch.author_address, Stage::Partial, None);
            }
        }
        self.ask_for_missing(now);
        self.kept.retain(|j| now - j.touched < MISSED_S);
        for (key, entry) in &mut self.inbox {
            let for_me = entry.to.is_empty() || entry.to == self.config.call;
            if for_me && !entry.shown && !entry.gave_up && now - entry.last > INCOMPLETE_S {
                entry.gave_up = true;
                self.events.push(Event::Incomplete {
                    number: key.1,
                    from: key.0.clone(),
                    have: entry.blocks.iter().filter(|b| b.is_some()).count(),
                    total: entry.blocks.len(),
                });
            }
        }
        match &mut self.state {
            State::Off | State::Watching => {}
            State::Listening { retry, .. } => {
                if now >= *retry {
                    self.search(now);
                }
            }
            State::Searching { calls, next, answers } => {
                if now < *next {
                    return;
                }
                let best = answers.iter().max_by(|a, b| a.2.total_cmp(&b.2)).cloned();
                if let Some((address, call, _, net)) = best {
                    self.join(now, net, Some((address, call)), 0);
                } else if *calls < CALLS {
                    *calls += 1;
                    let wait = CALL_WAIT_S + self.random(0.0, 4.0);
                    if let State::Searching { next, .. } = &mut self.state {
                        *next = now + wait;
                    }
                    let frame = self.frame(ALL, Body::Call { willing: self.config.may_host });
                    self.push(now, Tag::Call, Some(frame));
                } else if self.config.may_host {
                    let quiet = (self.heard_net + QUIET_BEFORE_HOSTING_S)
                        .max(self.searched_since + QUIET_BEFORE_HOSTING_S);
                    if now < quiet {
                        let again = now - self.heard_net < QUIET_BEFORE_HOSTING_S;
                        let wait = self.random(0.0, 6.0);
                        if let State::Searching { calls, next, .. } = &mut self.state {
                            // A net was heard: ask it again.
                            if again {
                                *calls = 1;
                                *next = now + CALL_WAIT_S + wait;
                            } else {
                                *next = quiet + wait;
                            }
                        }
                        return;
                    }
                    self.net = 0;
                    self.become_host(now);
                } else {
                    self.events.push(Event::Notice("No net was found, and hosting is off.".into()));
                    self.state = State::Listening { retry: now + RETRY_S, full: false };
                }
            }
            State::Joining { via, tries, next } => {
                if now < *next {
                    return;
                }
                if *tries >= JOIN_TRIES {
                    self.search(now);
                    return;
                }
                *tries += 1;
                let via = via.clone();
                *next = now + JOIN_WAIT_S * if via.is_some() { 1.5 } else { 1.0 };
                let dest = via.as_ref().map_or(self.host, |v| v.0);
                let frame = self.frame(dest, Body::Join { willing: self.config.may_host });
                let at = now;
                self.push(at, Tag::Join, Some(frame));
            }
            State::Member => self.tick_member(now),
            State::Host => self.tick_host(now),
        }
    }

    /// Messages for everyone that arrived with holes.
    fn ask_for_missing(&mut self, now: f64) {
        if !matches!(self.state, State::Member | State::Host) || now < self.quiet_until {
            return;
        }
        let due: Vec<(String, u16)> = self
            .inbox
            .iter()
            .filter(|(_, e)| {
                e.to.is_empty() && !e.complete() && !e.gave_up && e.asked < NEEDS && now >= e.ask_at
            })
            .map(|(k, _)| k.clone())
            .collect();
        for key in due {
            let at = self.window.max(now) + self.slot();
            let (host, me) = (self.host, self.address);
            let known = |a: u8, call: &str| self.members.get(&a).is_some_and(|m| m.call == call);
            let Some(entry) = self.inbox.get(&key) else { continue };
            let of =
                if known(entry.source, &entry.source_call) && entry.asked < 2 { entry.source } else { host };
            let (have, tones) = (entry.missing(), entry.tones);
            if let Some(entry) = self.inbox.get_mut(&key) {
                entry.asked += 1;
                entry.ask_at = now + NEED_AGAIN_S;
            }
            if of != me && of != 0 {
                self.ask_missing(at, &key, of, have, tones);
            }
        }
    }

    fn check(&mut self, now: f64) {
        self.checks += 1;
        let wait = self.random(0.0, 4.0);
        self.check_until = Some(now + wait + CHECK_WAIT_S);
        let frame = self.frame(ALL, Body::Check);
        self.push(now + wait, Tag::Check, Some(frame));
    }

    fn tick_member(&mut self, now: f64) {
        if self.turn_until != 0.0 && now > self.turn_until {
            self.turn_until = 0.0;
        }
        let silent = now - self.last_host;
        let place = self.succession.iter().position(|&a| a == self.address && a != 0);
        if let Some(until) = self.check_until {
            if now >= until && !self.queued(&Tag::Check) {
                self.check_until = None;
                if now - self.last_host > HOST_RECENT_S && self.config.may_host {
                    // Ask twice: one question can be lost under a transmission
                    // that only the others hear.
                    if self.checks < 2 {
                        self.check(now);
                    } else {
                        self.become_host(now);
                        return;
                    }
                }
            }
        } else if let Some(place) = place.filter(|_| self.config.may_host && self.via.is_none()) {
            let due = TAKEOVER_S + SUCCESSOR_STEP_S * place as f64;
            if silent > due && silent < due + SUCCESSOR_STEP_S && now >= self.quiet_until {
                self.checks = 0;
                self.check(now);
            }
        }
        if silent > TAKEOVER_S + SUCCESSOR_STEP_S * 3.0 + 60.0 && self.check_until.is_none() {
            self.events.push(Event::Notice("The net has gone quiet; looking again.".into()));
            self.search(now);
            return;
        }
        if let Some((address, until)) = self.expected {
            if now > until {
                self.expected = None;
                self.heard.remove(&address);
                self.missed |= 1 << (address - 1);
            }
        }
        let hears = self.hears(now);
        let changed = hears != self.reported_hears && now - self.last_report > 60.0;
        let due = changed || self.missed != 0 || now - self.last_report > REPORT_S;
        if due && now >= self.quiet_until && silent < HOST_RECENT_S && !self.queued(&Tag::Report) {
            self.last_report = now;
            self.reported_hears = hears;
            let spread = if self.missed != 0 { 4.0 } else { 20.0 };
            let at = self.window.max(now) + self.slot() + self.random(0.0, spread);
            let missed = std::mem::take(&mut self.missed);
            let levels = (1..=MAX_MEMBERS as u8)
                .filter(|a| hears & (1 << (a - 1)) != 0)
                .map(|a| self.members.get(&a).map_or(0, |m| self.copies(&m.call)))
                .collect();
            let body = Body::Report { hears, missed, willing: self.config.may_host, levels };
            let frame = self.frame(self.host, body);
            self.push(at, Tag::Report, Some(frame));
        }
        self.ask_for_turn(now);
    }

    fn tick_host(&mut self, now: f64) {
        self.members.entry(self.address).or_default().last_seen = now;
        let gone: Vec<u8> = self
            .members
            .iter()
            .filter(|(_, m)| now - m.last_seen > MEMBER_EXPIRY_S)
            .map(|(&a, _)| a)
            .collect();
        for address in gone {
            self.members.remove(&address);
            self.requests.retain(|r| r.0 != address);
        }
        let hears = self.hears(now);
        if let Some(me) = self.members.get_mut(&self.address) {
            me.hears = hears;
        }
        if now >= self.next_heartbeat && !self.queued(&Tag::Heartbeat) {
            self.push(now, Tag::Heartbeat, None);
        }
        let free = now >= self.quiet_until
            && now >= self.sending_until
            && now >= self.window + if self.members.len() > 1 { WINDOW_S } else { 0.0 }
            && !self.queued(&Tag::Grant)
            && !self.queued(&Tag::Data)
            && !self.queued(&Tag::Heartbeat);
        if !free {
            return;
        }
        let own = self
            .outbox
            .iter()
            .filter(|j| j.ready())
            .map(|j| (!j.short, j.created))
            .min_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let asked = self
            .requests
            .iter()
            .enumerate()
            .map(|(i, r)| ((r.2 > 1024, r.1), i))
            .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        match (own, asked) {
            (Some(own), asked) if asked.is_none_or(|a| own <= a.0) => {
                self.turn_until = now + self.grant_limit();
                self.unasked = false;
                self.push(now, Tag::Data, None);
            }
            (_, Some((_, index))) => {
                let (holder, _, _) = self.requests.remove(index);
                let seconds = self.grant_limit();
                self.granted_to = holder;
                let frame = self.frame(ALL, Body::Grant { holder, seconds: seconds as u8 });
                self.push(now, Tag::Grant, Some(frame));
            }
            _ => {}
        }
    }

    /// The next burst to put on the air now, if any. `busy` says the channel
    /// is in use; nothing is started then.
    pub fn poll(&mut self, now: f64, busy: bool) -> Option<Burst> {
        if busy {
            self.last_activity = now;
        }
        self.tick(now);
        if now < self.sending_until || matches!(self.state, State::Watching) {
            return None;
        }
        if busy {
            // Come back a little after the channel clears, not all at once.
            for i in 0..self.queue.len() {
                if self.queue[i].at <= now {
                    self.queue[i].at = now + self.random(0.3, 1.5);
                }
            }
            return None;
        }
        // Marks and grants go first; then whatever has waited longest. While
        // another station holds a turn, only delivery marks may go.
        let urgent = |t: &Tag| matches!(t, Tag::Ack(..) | Tag::Grant | Tag::PassGrant | Tag::Leave);
        let quiet = now < self.quiet_until;
        let index = self
            .queue
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                p.at <= now && (!quiet || matches!(p.tag, Tag::Ack(..) | Tag::Leave | Tag::PassGrant))
            })
            .min_by(|a, b| {
                (!urgent(&a.1.tag), a.1.at)
                    .partial_cmp(&(!urgent(&b.1.tag), b.1.at))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })?
            .0;
        let pending = self.queue.remove(index);
        let burst = match (&pending.tag, pending.frame) {
            (Tag::Heartbeat, _) => {
                if !matches!(self.state, State::Host) {
                    return None;
                }
                self.last_heartbeat = now;
                // Never quite regular: two hosts in step would collide for ever.
                self.next_heartbeat = now + HEARTBEAT_S - self.random(0.0, 6.0);
                Burst::control(self.heartbeat(now).encode())
            }
            (Tag::Data, _) => {
                let unasked = std::mem::take(&mut self.unasked);
                let turn = (self.turn_until - now).min(self.grant_limit());
                self.turn_until = 0.0;
                self.transfer(now, if unasked { QUICK_S } else { turn }, unasked)?
            }
            (_, Some(mut frame)) => {
                if matches!(pending.tag, Tag::Request) {
                    self.requested_at = Some(now);
                }
                // Forwarded and queued frames carry our present address.
                if frame.origin.is_some() || !matches!(pending.tag, Tag::Leave) {
                    frame.source = self.address;
                }
                Burst::control(frame.encode())
            }
            _ => return None,
        };
        let seconds = burst.seconds();
        self.sending_until = now + seconds + 0.3;
        self.last_activity = now + seconds;
        match pending.tag {
            Tag::Grant => {
                // Nothing of ours until the turn is over.
                self.granted_until = now + seconds + self.grant_limit();
                self.quiet_until = self.granted_until + 2.0;
                let holder_behind = self.members.values().any(|m| m.sponsored);
                if holder_behind {
                    self.quiet_until += 4.0;
                }
                self.window = self.quiet_until - WINDOW_S;
            }
            Tag::Heartbeat | Tag::Data => {
                let extra = if pending.tag == Tag::Data { 4.0 } else { 0.0 };
                self.window = now + seconds + extra;
            }
            _ => {}
        }
        Some(burst)
    }
}

/// The level to start at for a signal quality as the modem reports it. Its
/// estimate levels off near 22 dB, so the fastest is reached only by stepping up.
pub fn level_for_snr(snr_db: f32) -> u8 {
    const NEEDS: [f32; 7] = [7.0, 11.0, 12.5, 15.5, 17.0, 20.0, 21.5];
    1 + NEEDS.iter().filter(|&&n| snr_db >= n).count() as u8
}
