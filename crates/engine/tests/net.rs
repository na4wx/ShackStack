//! The chat and file network driven by the engine, every burst through the
//! transmit coordinator into test files. Nothing is keyed. The other station is
//! the mode's own driver, joined by audio.

mod common;

use common::Sim;
use shackstack_domain::net::*;
use shackstack_domain::protocol::*;
use shackstack_mode_adrl::NetStation;
use std::collections::VecDeque;

const TICK: usize = 1200;
const RATE: u32 = 12_000;
const NET: &str = "shackstack.mode.adrl";

fn settings() -> NetSettings {
    NetSettings { license: "extra".into(), host: true, relay: true, repeater: false, listen: false }
}

fn words(text: &str) -> NetContent {
    NetContent { kind: "text".into(), text: text.into(), name: String::new(), data: String::new() }
}

struct Air {
    sim: Sim,
    other: NetStation,
    to_engine: VecDeque<f32>,
    to_other: VecDeque<f32>,
    /// Bursts the engine's station has sent.
    bursts: usize,
}

impl Air {
    fn new(name: &str) -> Self {
        let mut sim = Sim::new(name);
        sim.listen(NET);
        let other = NetStation::new("N1BBB").unwrap();
        Self { sim, other, to_engine: VecDeque::new(), to_other: VecDeque::new(), bursts: 0 }
    }

    fn start(&mut self) -> Result<Reply, StationError> {
        let generation = self.sim.generation();
        self.sim.station.handle(Command::NetStart { settings: settings(), generation })
    }

    fn start_other(&mut self) {
        let now = self.sim.now();
        let facts = RadioFacts { dial_hz: Some(7_101_000), usable: true, ..RadioFacts::default() };
        self.other.radio(now, facts);
        self.other.switch_on(now, settings()).unwrap();
    }

    fn tick(&mut self) {
        let noise = self.sim.hiss(TICK, 0.001);
        let chunk: Vec<f32> = noise.iter().map(|n| n + self.to_engine.pop_front().unwrap_or(0.0)).collect();
        self.sim.step(&chunk);
        for burst in self.sim.transmitted() {
            self.to_other.extend(burst);
            self.bursts += 1;
        }
        let now = self.sim.now();
        let heard: Vec<f32> = (0..TICK).map(|_| self.to_other.pop_front().unwrap_or(0.0)).collect();
        // A station does not hear while it is sending.
        if self.to_engine.is_empty() {
            self.other.feed(now, &heard, RATE);
            if let Some(burst) = self.other.poll(now) {
                self.to_engine.extend(burst.samples);
            }
        }
    }

    fn net(&mut self) -> NetStatus {
        self.sim.snap().operating.net.expect("the net mode is selected")
    }

    fn messages(&mut self, all: bool) -> Vec<NetMessage> {
        let Reply::NetMessages(list) = self.sim.run(Command::ListNetMessages { all }) else { panic!() };
        list
    }

    fn until(&mut self, what: &str, seconds: f64, mut done: impl FnMut(&mut Self) -> bool) {
        for tick in 0..(seconds * f64::from(RATE) / TICK as f64) as usize {
            self.tick();
            if tick % 10 == 0 && done(self) {
                return;
            }
        }
        let mine = self.net();
        let theirs = self.other.status(self.sim.now());
        let snap = self.sim.snap();
        panic!("{what}: {mine:?}\n{theirs:?}\n{:?} {:?}", snap.notice, snap.tx.detail);
    }
}

#[test]
fn nothing_is_sent_unless_armed_and_allowed() {
    let mut air = Air::new("net-refused");
    assert_eq!(air.net().role, "off");
    assert_eq!(air.start().unwrap_err().code, "tx_not_armed");
    // A frequency where no data is allowed.
    air.sim.run(Command::ArmTestTransmit { dial_hz: 7_200_000, minutes: 5 });
    let refused = air.start().unwrap_err();
    assert!(refused.message.contains("not a data segment"), "{}", refused.message);
    for _ in 0..200 {
        air.tick();
    }
    assert_eq!(air.bursts, 0);
}

#[test]
fn joins_a_net_chats_both_ways_and_stops_at_once() {
    let mut air = Air::new("net-chat");
    air.sim.run(Command::ArmTestTransmit { dial_hz: 7_101_000, minutes: 15 });
    air.start_other();
    air.until("the other station hosts", 150.0, |a| a.other.status(a.sim.now()).role == "host");
    assert_eq!(air.bursts, 0);
    air.start().unwrap();
    air.until("the engine's station joins", 200.0, |a| a.net().role == "member");

    air.sim.run(Command::NetSend { to: None, content: words("HELLO FROM THE ENGINE") });
    air.until("the group message arrives", 120.0, |a| {
        let theirs = a.other.messages();
        theirs.iter().any(|m| m.text == "HELLO FROM THE ENGINE" && m.state == "received")
    });

    let now = air.sim.now();
    air.other.send(now, Some("N0AAA"), words("and hello back")).unwrap();
    air.until("the reply arrives and is confirmed", 240.0, |a| {
        let (mine, theirs) = (a.messages(false), a.other.messages());
        mine.iter().any(|m| m.text == "and hello back")
            && theirs.iter().any(|m| m.outgoing && m.state == "delivered")
    });

    air.sim.run(Command::StopTx);
    assert!(!air.net().on, "STOP switches the net off");
    let sent = air.bursts;
    for _ in 0..2_000 {
        air.tick();
    }
    assert_eq!(air.bursts, sent, "nothing after STOP");

    // Leaving the mode, or closing the program, does not lose the messages.
    air.sim.run(Command::NetStop);
    air.sim.run(Command::SelectModule { id: "shackstack.mode.cw".into() });
    let kept = air.messages(true);
    assert!(kept.iter().any(|m| m.text == "HELLO FROM THE ENGINE" && m.outgoing));
    air.sim.run(Command::SelectModule { id: NET.into() });
    assert!(air.messages(false).iter().any(|m| m.text == "and hello back" && m.state == "received"));
    air.sim.run(Command::ClearNetMessages);
    assert!(air.messages(false).is_empty() && air.messages(true).is_empty());
}

#[test]
fn listening_only_needs_no_transmitter_and_uses_none() {
    let mut air = Air::new("net-listen");
    let generation = air.sim.generation();
    let listen = NetSettings { listen: true, ..NetSettings::default() };
    air.sim.run(Command::NetStart { settings: listen, generation });
    assert_eq!(air.net().role, "watching");
    air.start_other();
    air.until("the other station hosts", 150.0, |a| a.other.status(a.sim.now()).role == "host");
    let now = air.sim.now();
    air.other.send(now, None, words("CQ all listeners")).unwrap();
    air.until("the text arrives", 120.0, |a| a.messages(false).iter().any(|m| m.text == "CQ all listeners"));
    assert!(air.net().members.iter().any(|m| m.call == "N1BBB"));
    // STOP has nothing to stop, and nothing can be sent.
    air.sim.run(Command::StopTx);
    assert!(air.net().on);
    let refused = air.sim.station.handle(Command::NetSend { to: None, content: words("no") });
    assert!(refused.is_err());
    assert_eq!(air.bursts, 0);
}
