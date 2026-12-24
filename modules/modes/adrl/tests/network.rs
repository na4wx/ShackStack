//! Many stations in a simulated channel: who hears whom, collisions, lost
//! blocks. Bursts are passed whole; the modem has its own tests.
// Station numbers index both the stations and their callsigns.
#![allow(clippy::needless_range_loop)]

use shackstack_mode_adrl::message::{Content, Kind, MAX_BYTES};
use shackstack_mode_adrl::modem::{Burst, Heard, Mask};
use shackstack_mode_adrl::node::{Config, Delivery, Event, Node, Role};
use std::collections::BTreeSet;

struct Station {
    node: Node,
    events: Vec<Event>,
    /// Without power: hears and sends nothing.
    off: bool,
}

struct Air {
    from: usize,
    start: f64,
    end: f64,
    burst: Burst,
}

struct Sim {
    now: f64,
    stations: Vec<Station>,
    /// (speaker, listener) pairs that cannot hear.
    deaf: BTreeSet<(usize, usize)>,
    air: Vec<Air>,
    /// Chance in 100 that a data block is lost, and that a whole burst is.
    block_loss: u64,
    burst_loss: u64,
    random: u64,
    log: Vec<(f64, usize, f64)>,
    /// The tones receivers report as usable, and those each transfer used.
    usable: Mask,
    used: Vec<Mask>,
    /// How well a listener hears a speaker, when not 25 dB.
    quality: std::collections::BTreeMap<(usize, usize), f32>,
    /// Who sent each transfer, and at which level.
    levels: Vec<(usize, u8)>,
}

const CALLS: [&str; 20] = [
    "N0CALL",
    "N0CALL-1",
    "N1CALL",
    "N2CALL",
    "N3CALL",
    "N4CALL",
    "N5CALL",
    "N6CALL",
    "N7CALL",
    "N8CALL",
    "N9CALL",
    "K0CALL",
    "K1CALL",
    "K2CALL",
    "K3CALL",
    "K4CALL",
    "VE3/N0CALL-9",
    "K6CALL",
    "K7CALL",
    "K8CALL",
];

fn config(i: usize) -> Config {
    Config { call: CALLS[i].into(), may_host: true, may_relay: true, repeater: false, wide: false }
}

impl Sim {
    fn new(count: usize) -> Self {
        let stations = (0..count)
            .map(|i| Station { node: Node::new(config(i), i as u32 + 1), events: Vec::new(), off: false })
            .collect();
        Sim {
            now: 1000.0,
            stations,
            deaf: BTreeSet::new(),
            air: Vec::new(),
            block_loss: 0,
            burst_loss: 0,
            random: 12345,
            log: Vec::new(),
            usable: Mask::wide(),
            used: Vec::new(),
            quality: Default::default(),
            levels: Vec::new(),
        }
    }

    fn cut(&mut self, a: usize, b: usize) {
        self.deaf.insert((a, b));
        self.deaf.insert((b, a));
    }

    fn hears(&self, listener: usize, speaker: usize) -> bool {
        listener != speaker && !self.deaf.contains(&(speaker, listener))
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.random = self.random.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (self.random >> 33) % 100 < percent
    }

    fn step(&mut self) {
        self.now += 0.1;
        let now = self.now;
        // Bursts that have ended reach those who could copy them.
        let ended: Vec<usize> =
            (0..self.air.len()).filter(|&i| self.air[i].end <= now && self.air[i].end > now - 0.1).collect();
        for i in ended {
            let (from, start, end) = (self.air[i].from, self.air[i].start, self.air[i].end);
            for listener in 0..self.stations.len() {
                if !self.hears(listener, from) || self.stations[listener].off {
                    continue;
                }
                let spoiled = self.air.iter().enumerate().any(|(j, other)| {
                    j != i
                        && other.start < end
                        && other.end > start
                        && (other.from == listener || self.hears(listener, other.from))
                });
                if spoiled || self.chance(self.burst_loss) {
                    continue;
                }
                let burst = self.air[i].burst.clone();
                let length = burst.blocks.iter().map(Vec::len).max().unwrap_or(0);
                let blocks = burst
                    .blocks
                    .iter()
                    .map(|b| {
                        let mut padded = b.clone();
                        padded.resize(length, 0);
                        (!self.chance(self.block_loss)).then_some(padded)
                    })
                    .collect();
                let heard = Heard {
                    control: Some(burst.control),
                    level: burst.level,
                    blocks,
                    snr_db: self.quality.get(&(from, listener)).copied().unwrap_or(25.0),
                    tones: self.usable,
                };
                self.stations[listener].node.receive(now, &heard);
            }
        }
        self.air.retain(|a| a.end > now - 60.0);
        for i in 0..self.stations.len() {
            if self.stations[i].off {
                continue;
            }
            let busy = self.air.iter().any(|a| a.end > now && a.start < now - 0.15 && self.hears(i, a.from));
            if let Some(burst) = self.stations[i].node.poll(now, busy) {
                let end = now + burst.seconds();
                assert!(burst.seconds() <= 31.0, "too long: {}", burst.seconds());
                self.log.push((now, i, burst.seconds()));
                if !burst.blocks.is_empty() {
                    self.used.push(burst.mask);
                    self.levels.push((i, burst.level));
                }
                if std::env::var_os("TRACE").is_some() {
                    let frame = shackstack_mode_adrl::wire::Frame::decode(&burst.control).unwrap();
                    let what = format!("{:?}", frame.body);
                    eprintln!(
                        "{now:.1} #{i} {}>{} {}{} blocks={} {:.1}s",
                        frame.source,
                        frame.dest,
                        &what[..what.len().min(70)],
                        frame.origin.map_or(String::new(), |o| format!(" for {}", o.0)),
                        burst.blocks.len(),
                        burst.seconds()
                    );
                }
                self.air.push(Air { from: i, start: now, end, burst });
            }
            let events = self.stations[i].node.take_events();
            self.stations[i].events.extend(events);
        }
    }

    fn run(&mut self, seconds: f64) {
        let end = self.now + seconds;
        while self.now < end {
            self.step();
        }
    }

    fn until(&mut self, seconds: f64, done: impl Fn(&Sim) -> bool) -> bool {
        let end = self.now + seconds;
        while self.now < end {
            self.step();
            if done(self) {
                return true;
            }
        }
        false
    }

    fn start(&mut self, i: usize) {
        let now = self.now;
        self.stations[i].node.start(now);
    }

    /// Starts them one after another and waits for each to get in.
    fn assemble(&mut self) {
        for i in 0..self.stations.len() {
            self.start(i);
            let joined = self.until(400.0, |s| matches!(s.role(i), Role::Host | Role::Member));
            assert!(joined, "{} did not get in: {:?}", CALLS[i], self.role(i));
        }
        self.run(130.0);
    }

    fn role(&self, i: usize) -> Role {
        self.stations[i].node.role()
    }

    fn hosts(&self) -> Vec<usize> {
        (0..self.stations.len()).filter(|&i| !self.stations[i].off && self.role(i) == Role::Host).collect()
    }

    fn send(&mut self, from: usize, to: Option<usize>, content: Content) -> u16 {
        let now = self.now;
        self.stations[from].node.send(now, to.map(|i| CALLS[i]), &content).expect("accepted")
    }

    fn got(&self, i: usize, content: &Content) -> usize {
        self.stations[i]
            .events
            .iter()
            .filter(|e| matches!(e, Event::Message { content: c, .. } if c == content))
            .count()
    }

    fn state(&self, i: usize, number: u16) -> Option<Delivery> {
        self.stations[i].events.iter().rev().find_map(|e| match e {
            Event::Delivery { number: n, state } if *n == number => Some(*state),
            _ => None,
        })
    }
}

fn text(words: &str) -> Content {
    Content { kind: Kind::Text, name: String::new(), data: words.into() }
}

/// Bytes that do not compress.
fn file(bytes: usize) -> Content {
    let mut v = 9u64;
    let data = (0..bytes)
        .map(|_| {
            v = v.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(7);
            (v >> 40) as u8
        })
        .collect();
    Content { kind: Kind::File, name: "a.bin".into(), data }
}

#[test]
fn the_first_station_hosts_and_others_join() {
    let mut sim = Sim::new(4);
    sim.assemble();
    assert_eq!(sim.hosts(), [0]);
    for i in 0..4 {
        assert_eq!(sim.stations[i].node.members().len(), 4, "{}", CALLS[i]);
        assert_eq!(sim.stations[i].node.net(), sim.stations[0].node.net());
    }
}

#[test]
fn stations_starting_together_end_up_on_one_net() {
    let mut sim = Sim::new(4);
    (0..4).for_each(|i| sim.start(i));
    sim.run(600.0);
    assert_eq!(sim.hosts().len(), 1, "{:?}", (0..4).map(|i| sim.role(i)).collect::<Vec<_>>());
    assert!((0..4).all(|i| sim.stations[i].node.net() == sim.stations[sim.hosts()[0]].node.net()));
}

#[test]
fn messages_reach_the_group_and_one_station() {
    let mut sim = Sim::new(3);
    sim.assemble();
    let hello = text("hello all");
    let number = sim.send(1, None, hello.clone());
    sim.run(90.0);
    assert_eq!((sim.got(0, &hello), sim.got(2, &hello)), (1, 1));
    assert_eq!(sim.state(1, number), Some(Delivery::Sent));
    let private = text("just you");
    let number = sim.send(1, Some(2), private.clone());
    let back = text("and you");
    let reply = sim.send(0, Some(1), back.clone());
    sim.run(120.0);
    assert_eq!((sim.got(2, &private), sim.got(0, &private)), (1, 0), "only shown to its addressee");
    assert_eq!(sim.got(1, &back), 1);
    assert_eq!(sim.state(1, number), Some(Delivery::Delivered));
    assert_eq!(sim.state(0, reply), Some(Delivery::Delivered));
}

#[test]
fn a_large_file_gets_through_losses() {
    let mut sim = Sim::new(3);
    sim.assemble();
    sim.block_loss = 15;
    sim.burst_loss = 5;
    let big = file(MAX_BYTES);
    let number = sim.send(1, Some(2), big.clone());
    assert!(
        sim.until(1800.0, |s| s.state(1, number) == Some(Delivery::Delivered)),
        "{:?}",
        sim.state(1, number)
    );
    assert_eq!(sim.got(2, &big), 1);
    assert_eq!(sim.hosts().len(), 1);
}

#[test]
fn a_short_text_gets_in_during_a_long_transfer() {
    let mut sim = Sim::new(3);
    sim.assemble();
    let big = file(MAX_BYTES);
    let slow = sim.send(1, None, big.clone());
    sim.run(20.0);
    let quick = text("quick one");
    sim.send(2, None, quick.clone());
    assert!(sim.until(90.0, |s| s.got(0, &quick) == 1));
    assert_ne!(sim.state(1, slow), Some(Delivery::Sent), "still sending");
}

#[test]
fn another_station_takes_over_when_the_host_loses_power() {
    let mut sim = Sim::new(4);
    sim.assemble();
    let net = sim.stations[0].node.net();
    sim.stations[0].off = true;
    let waiting = text("is anyone there");
    sim.send(2, None, waiting.clone());
    assert!(sim.until(300.0, |s| s.hosts().len() == 1), "nobody took over");
    sim.run(200.0);
    let host = sim.hosts();
    assert_eq!(host.len(), 1);
    for i in 1..4 {
        assert_eq!(sim.stations[i].node.net(), net, "the same net carries on");
    }
    let after = text("still here");
    sim.send(3, None, after.clone());
    sim.run(90.0);
    assert_eq!(sim.got(1, &after), 1);
    // The old host comes back as a member.
    sim.stations[0] = Station { node: Node::new(config(0), 77), events: Vec::new(), off: false };
    sim.start(0);
    sim.run(200.0);
    assert_eq!(sim.role(0), Role::Member);
    assert_eq!(sim.hosts(), host);
}

#[test]
fn the_next_successor_steps_up_when_two_disappear() {
    let mut sim = Sim::new(4);
    sim.assemble();
    sim.stations[0].off = true;
    sim.stations[1].off = true;
    sim.run(600.0);
    assert_eq!(sim.hosts().len(), 1);
    assert!(sim.hosts()[0] >= 2);
}

#[test]
fn a_member_that_missed_heartbeats_does_not_take_over_from_a_live_host() {
    let mut sim = Sim::new(3);
    sim.assemble();
    // Station 1 stops hearing the host; station 2 still does.
    sim.deaf.insert((0, 1));
    sim.run(900.0);
    assert_eq!(sim.role(0), Role::Host);
    assert_eq!(sim.role(2), Role::Member);
    assert!(!sim.hosts().contains(&2));
    // It ends up on the net again through the member it can hear.
    assert_eq!(sim.hosts(), [0], "{:?}", sim.role(1));
}

#[test]
fn a_station_out_of_the_hosts_reach_joins_through_a_go_between() {
    let mut sim = Sim::new(3);
    sim.cut(0, 2);
    sim.assemble();
    assert_eq!(sim.stations[2].node.via(), Some(CALLS[1]));
    assert_eq!(sim.hosts(), [0]);
    let up = text("from behind");
    let number = sim.send(2, None, up.clone());
    sim.run(150.0);
    assert_eq!((sim.got(0, &up), sim.got(1, &up)), (1, 1));
    assert_ne!(sim.state(2, number), Some(Delivery::Failed));
    let down = text("to behind");
    let number = sim.send(0, Some(2), down.clone());
    sim.run(200.0);
    assert_eq!(sim.got(2, &down), 1);
    assert_eq!(sim.state(0, number), Some(Delivery::Delivered));
    let group = text("to everyone from the host");
    sim.send(0, None, group.clone());
    sim.run(150.0);
    assert_eq!(sim.got(2, &group), 1);
    let private = text("behind to host");
    let number = sim.send(2, Some(0), private.clone());
    sim.run(200.0);
    assert_eq!(sim.got(0, &private), 1);
    assert_eq!(sim.state(2, number), Some(Delivery::Delivered));
}

#[test]
fn the_host_relays_between_members_that_cannot_hear_each_other() {
    let mut sim = Sim::new(3);
    sim.assemble();
    sim.cut(1, 2);
    let private = text("through the host");
    let number = sim.send(1, Some(2), private.clone());
    sim.run(200.0);
    assert_eq!(sim.got(2, &private), 1);
    assert_eq!(sim.state(1, number), Some(Delivery::Delivered));
    sim.run(400.0);
    let group = text("to all of you");
    sim.send(2, None, group.clone());
    sim.run(200.0);
    assert_eq!((sim.got(0, &group), sim.got(1, &group)), (1, 1));
}

#[test]
fn two_nets_that_meet_become_one() {
    let mut sim = Sim::new(5);
    for a in 0..2 {
        for b in 2..5 {
            sim.cut(a, b);
        }
    }
    (0..5).for_each(|i| sim.start(i));
    sim.run(600.0);
    assert_eq!(sim.hosts().len(), 2);
    sim.deaf.clear();
    sim.run(600.0);
    assert_eq!(sim.hosts().len(), 1);
    let net = sim.stations[sim.hosts()[0]].node.net();
    assert!((0..5).all(|i| sim.stations[i].node.net() == net), "one net");
}

#[test]
fn a_host_that_switches_off_hands_over_at_once() {
    let mut sim = Sim::new(3);
    sim.assemble();
    sim.stations[0].node.stop();
    sim.run(20.0);
    assert_eq!(sim.hosts().len(), 1);
}

#[test]
fn a_member_that_leaves_is_removed_and_stop_is_immediate() {
    let mut sim = Sim::new(3);
    sim.assemble();
    sim.stations[2].node.stop();
    sim.run(120.0);
    assert_eq!(sim.stations[0].node.members().len(), 2);
    sim.stations[1].node.halt();
    let before = sim.log.iter().filter(|l| l.1 == 1).count();
    sim.run(1000.0);
    assert_eq!(sim.log.iter().filter(|l| l.1 == 1).count(), before, "nothing after STOP");
    assert_eq!(sim.stations[0].node.members().len(), 1, "dropped for silence");
}

#[test]
fn a_full_net_turns_newcomers_away_and_heartbeats_stay_short() {
    let mut sim = Sim::new(17);
    sim.assemble_up_to(16);
    sim.start(16);
    sim.run(200.0);
    assert_eq!(sim.role(16), Role::Listening);
    assert_eq!(sim.stations[0].node.members().len(), 16);
    let hello = text("can the listener read this");
    sim.send(3, None, hello.clone());
    sim.run(200.0);
    assert_eq!(sim.got(16, &hello), 1);
    // Heartbeats, long callsign and all, stay within 5 seconds.
    let started = sim.now;
    sim.run(600.0);
    let longest = sim.log.iter().filter(|l| l.0 > started && l.1 == 0).map(|l| l.2).fold(0.0, f64::max);
    assert!(longest <= 5.0, "{longest}");
    for i in 1..16 {
        assert_eq!(sim.stations[i].node.members().len(), 16, "{} has every callsign", CALLS[i]);
    }
}

impl Sim {
    fn assemble_up_to(&mut self, count: usize) {
        for i in 0..count {
            self.start(i);
            let joined = self.until(600.0, |s| matches!(s.role(i), Role::Host | Role::Member));
            assert!(joined, "{} did not get in: {:?}", CALLS[i], self.role(i));
        }
    }
}

#[test]
fn a_station_that_may_not_host_only_listens() {
    let mut sim = Sim::new(1);
    sim.stations[0].node.set_permissions(false, false);
    sim.start(0);
    sim.run(300.0);
    assert_eq!(sim.role(0), Role::Listening);
}

#[test]
fn everything_still_works_through_a_repeater() {
    let mut sim = Sim::new(3);
    for (i, s) in sim.stations.iter_mut().enumerate() {
        s.node = Node::new(Config { repeater: true, ..config(i) }, i as u32 + 1);
    }
    sim.assemble();
    let hello = text("over the repeater");
    let number = sim.send(1, Some(2), hello.clone());
    sim.run(120.0);
    assert_eq!(sim.got(2, &hello), 1);
    assert_eq!(sim.state(1, number), Some(Delivery::Delivered));
}

#[test]
fn a_message_to_a_station_that_has_gone_is_reported_undelivered() {
    let mut sim = Sim::new(3);
    sim.assemble();
    sim.stations[2].off = true;
    let number = sim.send(1, Some(2), text("are you there"));
    assert!(sim.until(900.0, |s| s.state(1, number) == Some(Delivery::Failed)), "{:?}", sim.state(1, number));
}

#[test]
fn an_idle_net_uses_little_airtime() {
    let mut sim = Sim::new(6);
    sim.assemble();
    sim.run(600.0);
    let started = sim.now;
    sim.run(1800.0);
    let used: f64 = sim.log.iter().filter(|l| l.0 > started).map(|l| l.2).sum();
    assert!(used / 1800.0 < 0.15, "{:.0}%", 100.0 * used / 1800.0);
}

/// Long runs with random deaf links, losses, power cuts and returns. Whatever
/// happens: no panic, every direct message ends up delivered or failed, and
/// once conditions are good again there is one net with one host.
#[test]
fn random_trouble_always_settles() {
    for seed in std::env::var("SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(0u64)
        ..std::env::var("SOAK").ok().and_then(|v| v.parse().ok()).unwrap_or(30u64)
    {
        let mut sim = Sim::new(5);
        sim.random = seed * 7919 + 1;
        for (i, s) in sim.stations.iter_mut().enumerate() {
            s.node = Node::new(config(i), (seed * 100 + i as u64) as u32);
        }
        (0..5).for_each(|i| sim.start(i));
        sim.block_loss = seed % 4 * 8;
        sim.burst_loss = seed % 5 * 4;
        let mut sent = Vec::new();
        for round in 0..12 {
            sim.run(150.0);
            let pick = |s: &mut Sim, n: u64| {
                s.chance(50);
                ((s.random >> 17) % n) as usize
            };
            match pick(&mut sim, 5) {
                0 => {
                    let (a, b) = (pick(&mut sim, 5), pick(&mut sim, 5));
                    sim.cut(a, b);
                }
                1 => {
                    let a = pick(&mut sim, 5);
                    sim.stations[a].off = !sim.stations[a].off;
                }
                2 => sim.deaf.clear(),
                _ => {}
            }
            let (from, to) = (pick(&mut sim, 5), pick(&mut sim, 5));
            let now = sim.now;
            if !sim.stations[from].off {
                let to = (to != from && round % 2 == 0).then(|| CALLS[to]);
                let size = 10 + pick(&mut sim, 1500);
                if let Ok(number) = sim.stations[from].node.send(now, to, &file(size)) {
                    sent.push((from, number, to.is_some()));
                }
            }
        }
        sim.deaf.clear();
        sim.block_loss = 0;
        sim.burst_loss = 0;
        sim.stations.iter_mut().for_each(|s| s.off = false);
        sim.run(2400.0);
        // A station dropped for lost check-ins may be on its way back in.
        sim.until(600.0, |s| (0..5).all(|i| matches!(s.role(i), Role::Host | Role::Member)));
        let roles: Vec<Role> = (0..5).map(|i| sim.role(i)).collect();
        assert_eq!(sim.hosts().len(), 1, "seed {seed}: {roles:?}");
        let net = sim.stations[sim.hosts()[0]].node.net();
        for i in 0..5 {
            assert!(sim.role(i) == Role::Host || sim.role(i) == Role::Member, "seed {seed}: {roles:?}");
            assert_eq!(sim.stations[i].node.net(), net, "seed {seed}");
        }
        for (from, number, direct) in sent {
            let state = sim.state(from, number);
            // Messages queued by a station whose power stayed off are moot.
            assert!(
                matches!(state, Some(Delivery::Delivered | Delivery::Failed) if direct)
                    || !direct && matches!(state, Some(Delivery::Sent | Delivery::Failed)),
                "seed {seed}: {} message {number} direct {direct} stuck at {state:?}",
                CALLS[from]
            );
        }
    }
}

#[test]
fn junk_and_forged_frames_do_no_harm() {
    use shackstack_mode_adrl::wire::{Body, Frame, Heartbeat, Stage};
    let mut sim = Sim::new(3);
    sim.assemble();
    let net = sim.stations[0].node.net();
    let mut v = 1u64;
    let mut next = || {
        v = v.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(11);
        v >> 24
    };
    for round in 0..20_000u64 {
        let r = next();
        let author = if r & 1 == 0 { "N9BAD" } else { CALLS[(r % 3) as usize] }.to_string();
        let body = match r % 10 {
            0 => Body::Heartbeat(Heartbeat {
                members: next() as u16,
                sponsored: next() as u16,
                succession: [next() as u8, next() as u8, next() as u8],
                listed: 0,
                calls: Vec::new(),
                latest: (next() % 2 == 0).then(|| ("N9BAD".into(), next() as u16 % 5)),
            }),
            1 => Body::Data {
                author,
                to: String::new(),
                number: next() as u16,
                total: next() as u16,
                left: next() as u16,
            },
            2 => Body::Ack {
                author,
                number: next() as u16,
                stage: Stage::Held,
                base: next() as u16,
                have: vec![0xFF; (next() % 30) as usize],
                tones: [next() as u8; 8],
                level: next() as u8,
            },
            3 => Body::Grant { holder: next() as u8, seconds: 255 },
            4 => Body::Welcome { call: author, address: next() as u8, level: next() as u8 },
            5 => Body::Join { willing: true },
            6 => Body::Report {
                hears: next() as u16,
                missed: next() as u16,
                willing: true,
                levels: vec![next() as u8 % 16; 16],
            },
            7 => Body::Request { bytes: next() as u32 },
            8 => Body::Need {
                author,
                number: next() as u16,
                base: next() as u16 % 9,
                have: vec![next() as u8; (next() % 3) as usize],
                tones: [next() as u8; 8],
                level: next() as u8,
            },
            _ => Body::Heard { seconds: next() as u8 },
        };
        let frame = Frame {
            net,
            source: next() as u8,
            dest: next() as u8 % 4,
            repeater: false,
            call: "N9BAD".into(),
            origin: (next() % 4 == 0).then(|| (next() as u8, "N8BAD".into())),
            body,
        };
        let mut control = frame.encode();
        if round % 3 == 0 {
            let at = next() as usize % control.len();
            control[at] ^= next() as u8;
        }
        let blocks = (0..next() % 4).map(|_| Some(vec![next() as u8; (next() % 200) as usize])).collect();
        let heard = Heard { control: Some(control), level: 1, blocks, snr_db: 20.0, tones: Mask::wide() };
        let now = sim.now;
        sim.stations[(round % 3) as usize].node.receive(now, &heard);
        if round % 50 == 0 {
            sim.step();
        }
    }
    // A hostile station can disturb a net, but it recovers when it stops.
    sim.run(3600.0);
    assert_eq!(sim.hosts().len(), 1);
}

/// Random frames at a station in every state, from switching on: no panic, and
/// it never transmits more than a little.
#[test]
fn junk_from_the_start_does_no_harm() {
    use shackstack_mode_adrl::wire::{Body, Frame, Heartbeat, Stage};
    let mut v = 5u64;
    let mut next = move || {
        v = v.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(13);
        v >> 24
    };
    for run in 0..60u32 {
        let mut node = Node::new(config((run % 3) as usize), run);
        let mut now = 1000.0;
        node.start(now);
        let mut airtime = 0.0;
        for _ in 0..3000 {
            now += (next() % 100) as f64 / 20.0;
            let call = CALLS[(next() % 4) as usize].to_string();
            let small = |v: u64| (v % 20) as u8;
            let body = match next() % 12 {
                0 => Body::Heartbeat(Heartbeat {
                    members: next() as u16,
                    sponsored: next() as u16,
                    succession: [small(next()), small(next()), small(next())],
                    listed: 0,
                    calls: Vec::new(),
                    latest: (next() % 2 == 0).then(|| ("N9BAD".into(), next() as u16 % 5)),
                }),
                1 => Body::Data {
                    author: call,
                    to: String::new(),
                    number: (next() % 5) as u16,
                    total: small(next()) as u16,
                    left: small(next()) as u16 % 2,
                },
                2 => Body::Ack {
                    author: call,
                    number: (next() % 5) as u16,
                    stage: Stage::Partial,
                    base: next() as u16,
                    have: vec![next() as u8; 4],
                    tones: [next() as u8; 8],
                    level: next() as u8,
                },
                3 => Body::Grant { holder: small(next()), seconds: next() as u8 },
                4 => Body::Welcome { call, address: next() as u8, level: next() as u8 },
                5 => Body::Join { willing: true },
                6 => Body::Report {
                    hears: next() as u16,
                    missed: next() as u16,
                    willing: true,
                    levels: vec![next() as u8 % 16; 16],
                },
                7 => Body::Net { heard_db: 3, hears_host: true, can_relay: true },
                8 => Body::Leave { successor: small(next()), merge: (next() % 2) as u16 },
                9 => Body::Call { willing: true },
                10 => Body::Need {
                    author: call,
                    number: (next() % 5) as u16,
                    base: (next() % 3) as u16,
                    have: vec![next() as u8; (next() % 3) as usize],
                    tones: [next() as u8; 8],
                    level: next() as u8,
                },
                _ => Body::Check,
            };
            let frame = Frame {
                net: (next() % 3) as u16,
                source: small(next()),
                dest: small(next()),
                repeater: false,
                call: CALLS[(next() % 6) as usize].into(),
                origin: (next() % 4 == 0).then(|| (small(next()), CALLS[(next() % 6) as usize].into())),
                body,
            };
            let blocks =
                (0..next() % 4).map(|_| Some(vec![small(next()); (next() % 150) as usize])).collect();
            let heard =
                Heard { control: Some(frame.encode()), level: 1, blocks, snr_db: 15.0, tones: Mask::wide() };
            node.receive(now, &heard);
            if next() % 7 == 0 {
                let _ = node.send(now, None, &text("x"));
            }
            if let Some(burst) = node.poll(now, next() % 5 == 0) {
                airtime += burst.seconds();
            }
            node.take_events();
        }
        assert!(airtime < (now - 1000.0) * 0.6, "run {run}: {airtime}");
    }
}

/// Tones a receiver finds unusable are left out of what is sent to it next.
#[test]
fn tones_the_receiver_reports_as_bad_are_not_used_again() {
    let mut sim = Sim::new(2);
    sim.assemble();
    sim.usable.0[0] = 0;
    for words in ["first", "second"] {
        let message = text(words);
        sim.send(1, Some(0), message.clone());
        assert!(sim.until(200.0, |s| s.got(0, &message) == 1));
        sim.run(60.0);
    }
    assert_eq!(sim.used.first().map(|m| m.0[0]), Some(0xFF), "nothing was known yet");
    assert_eq!(sim.used.last().map(|m| m.0[0]), Some(0), "the report was used");
}

#[test]
fn everyone_gets_the_whole_of_a_group_file_over_a_lossy_channel() {
    let mut sim = Sim::new(5);
    sim.assemble();
    sim.block_loss = 25;
    sim.burst_loss = 10;
    let picture = file(12_000);
    sim.send(1, None, picture.clone());
    let all = |s: &Sim| [0, 2, 3, 4].iter().all(|&i| s.got(i, &picture) == 1);
    let missing: Vec<usize> = if sim.until(900.0, all) { Vec::new() } else { (0..5).collect() };
    assert!(missing.is_empty(), "{:?}", (0..5).map(|i| sim.got(i, &picture)).collect::<Vec<_>>());
}

#[test]
fn a_group_text_nobody_knew_was_missed_is_asked_for() {
    let mut sim = Sim::new(4);
    sim.assemble();
    // Station 3 hears nothing at all while it is sent, by the host or a member.
    for (from, words) in [(0, "from the host"), (1, "from a member")] {
        let message = text(words);
        (0..3).for_each(|i| {
            sim.deaf.insert((i, 3));
        });
        sim.send(from, None, message.clone());
        assert!(sim.until(60.0, |s| s.got(2, &message) == 1));
        sim.deaf.clear();
        assert!(sim.until(200.0, |s| s.got(3, &message) == 1), "{words}");
        sim.run(60.0);
    }
}

#[test]
fn what_was_said_before_joining_is_not_asked_for() {
    let mut sim = Sim::new(3);
    sim.assemble_up_to(2);
    let early = text("before you came");
    sim.send(0, None, early.clone());
    sim.run(60.0);
    sim.start(2);
    sim.run(400.0);
    assert_eq!((sim.role(2), sim.got(1, &early), sim.got(2, &early)), (Role::Member, 1, 0));
}

#[test]
fn a_short_text_goes_out_without_asking_for_a_turn() {
    let mut sim = Sim::new(3);
    sim.assemble();
    let question = text("how do you copy?");
    let number = sim.send(1, None, question.clone());
    let sent = sim.now;
    assert!(sim.until(20.0, |s| s.got(2, &question) == 1));
    // The answer comes at once, in the window after the question.
    let answer = text("loud and clear");
    let asked = sim.now;
    sim.send(2, None, answer.clone());
    assert!(sim.until(12.0, |s| s.got(1, &answer) == 1));
    println!("text {:.1} s, answer {:.1} s", asked - sent, sim.now - asked);
    sim.run(20.0);
    assert_eq!(sim.state(1, number), Some(Delivery::Sent));
}

#[test]
fn speed_follows_what_the_other_end_hears() {
    let mut sim = Sim::new(2);
    // Station 1 is strong and hears a weak station 0.
    sim.quality.insert((1, 0), 25.0);
    sim.quality.insert((0, 1), 6.0);
    sim.assemble();
    let (up, down) = (file(3000), file(2990));
    sim.send(1, Some(0), up.clone());
    assert!(sim.until(300.0, |s| s.got(0, &up) == 1));
    sim.send(0, Some(1), down.clone());
    assert!(sim.until(300.0, |s| s.got(1, &down) == 1));
    let first = |i: usize| sim.levels.iter().find(|l| l.0 == i).unwrap().1;
    assert_eq!((first(1), first(0)), (8, 1), "{:?}", sim.levels);
}

#[test]
fn a_station_that_only_listens_follows_the_net_and_never_transmits() {
    let mut sim = Sim::new(4);
    sim.assemble_up_to(3);
    sim.stations[3].node.watch();
    let now = sim.now;
    assert!(sim.stations[3].node.send(now, None, &text("no")).is_err());
    sim.run(70.0);
    let hello = text("for all to read");
    let private = text("between us");
    sim.send(1, None, hello.clone());
    sim.send(1, Some(2), private.clone());
    sim.run(200.0);
    assert_eq!((sim.got(3, &hello), sim.got(3, &private)), (1, 0));
    assert_eq!(sim.role(3), Role::Watching);
    assert_eq!(sim.stations[3].node.members().len(), 3);
    assert!(sim.log.iter().all(|l| l.1 != 3));
}
