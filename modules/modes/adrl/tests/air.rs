//! Whole stations, audio and all, over simulated radio paths.

use shackstack_domain::module::base64;
use shackstack_domain::net::*;
use shackstack_mode_adrl::modem::{modulate, Burst, Mask, Receiver};
use shackstack_mode_adrl::radio_path::{carry, Path};
use shackstack_mode_adrl::NetStation;
use std::collections::VecDeque;

const TICK: usize = 1200;
const RATE: u32 = 12_000;

/// Runs stations that all hear each other over `path`, until `done`.
struct Air {
    now: f64,
    path: Path,
    stations: Vec<NetStation>,
    /// Audio each station is yet to hear.
    queued: Vec<VecDeque<f32>>,
    sending: Vec<usize>,
    airtime: f64,
    seed: u32,
}

impl Air {
    fn new(count: usize, path: Path) -> Self {
        let calls = ["N0CALL", "N1CALL", "N2CALL"];
        Air {
            now: 10_000.0,
            path,
            stations: (0..count).map(|i| NetStation::new(calls[i]).unwrap()).collect(),
            queued: vec![VecDeque::new(); count],
            sending: vec![0; count],
            airtime: 0.0,
            seed: 1,
        }
    }

    fn switch_on(&mut self, i: usize) {
        let facts = RadioFacts { dial_hz: Some(7_101_000), usable: true, ..RadioFacts::default() };
        self.stations[i].radio(self.now, facts);
        let settings = NetSettings {
            license: "general".into(),
            host: true,
            relay: true,
            repeater: false,
            listen: false,
        };
        self.stations[i].switch_on(self.now, settings).unwrap();
    }

    fn run(&mut self, seconds: f64, done: impl Fn(&Air) -> bool) -> bool {
        let mut random = 1u32;
        for tick in 0..(seconds * f64::from(RATE) / TICK as f64) as usize {
            self.now += TICK as f64 / f64::from(RATE);
            let facts = RadioFacts { dial_hz: Some(7_101_000), usable: true, ..RadioFacts::default() };
            for i in 0..self.stations.len() {
                // A little noise when nothing is arriving.
                let block: Vec<f32> = (0..TICK)
                    .map(|_| {
                        self.queued[i].pop_front().unwrap_or_else(|| {
                            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                            (random >> 20) as f32 / 4096.0 * 0.004 - 0.002
                        })
                    })
                    .collect();
                if self.sending[i] > 0 {
                    self.sending[i] = self.sending[i].saturating_sub(TICK);
                    continue;
                }
                self.stations[i].radio(self.now, facts);
                self.stations[i].feed(self.now, &block, RATE);
                let Some(burst) = self.stations[i].poll(self.now) else { continue };
                self.sending[i] = burst.samples.len();
                self.airtime += burst.samples.len() as f64 / f64::from(RATE);
                for other in (0..self.stations.len()).filter(|&o| o != i) {
                    self.seed += 1;
                    let audio = carry(&burst.samples, &self.path, self.seed);
                    // The path adds half a second of noise before; drop it.
                    let audio = &audio[RATE as usize / 2..];
                    let queue = &mut self.queued[other];
                    for (k, &v) in audio.iter().enumerate() {
                        match queue.get_mut(k) {
                            Some(sample) => *sample += v,
                            None => queue.push_back(v),
                        }
                    }
                }
            }
            if tick % 10 == 0 && done(self) {
                return true;
            }
        }
        false
    }

    fn role(&self, i: usize) -> String {
        self.stations[i].status(self.now).role
    }

    fn messages(&self, i: usize) -> Vec<NetMessage> {
        self.stations[i].messages()
    }
}

fn chat(path: Path) {
    let mut air = Air::new(3, path);
    air.switch_on(0);
    assert!(air.run(150.0, |a| a.role(0) == "host"));
    air.switch_on(1);
    assert!(air.run(200.0, |a| a.role(1) == "member"), "{}", air.role(1));
    air.switch_on(2);
    assert!(air.run(300.0, |a| a.role(2) == "member"), "{}", air.role(2));

    // The member list reaches everyone with the next heartbeat.
    let listed = air.run(200.0, |a| {
        (0..3).all(|i| a.stations[i].status(a.now).members.iter().filter(|m| !m.call.is_empty()).count() == 3)
    });
    assert!(listed);

    let picture: Vec<u8> = (0..4_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    let content = NetContent {
        kind: "image".into(),
        text: String::new(),
        name: "p.jpg".into(),
        data: base64(&picture),
    };
    let now = air.now;
    air.stations[1].send(now, Some("N2CALL"), content).unwrap();
    let started = air.now;
    assert!(
        air.run(900.0, |a| a.messages(1).iter().any(|m| m.state == "delivered")),
        "{:?} {:?}",
        air.messages(1),
        air.messages(2)
    );
    println!("4 KB picture delivered in {:.0} s", air.now - started);
    let got = air.messages(2).into_iter().find(|m| m.state == "received").expect("received");
    let file = air.stations[2].file(got.id).unwrap();
    assert_eq!((file.name.as_str(), file.data), ("p.jpg", base64(&picture)));
}

#[test]
fn a_net_works_over_a_clean_path() {
    chat(Path::clean(30.0));
}

#[test]
fn a_net_works_over_a_fading_path() {
    chat(Path::hf_good(18.0));
}

#[test]
fn a_net_works_over_a_poor_path() {
    chat(Path::hf_poor(16.0));
}

/// What the receiver reports for known paths, to set the speed thresholds.
#[test]
#[ignore = "a measurement, not a check"]
fn reported_quality() {
    let burst = Burst { control: vec![7; 30], level: 1, mask: Mask::narrow(), blocks: vec![vec![1; 130]; 6] };
    let audio = modulate(&burst);
    for (name, path) in
        [("clean", Path::clean as fn(f32) -> Path), ("good", Path::hf_good), ("poor", Path::hf_poor)]
    {
        for snr in [5.0, 10.0, 15.0, 20.0, 25.0, 30.0] {
            let got: Vec<f32> = (0..6)
                .filter_map(|seed| {
                    let mut receiver = Receiver::new();
                    let heard = receiver.push(&carry(&audio, &path(snr), seed + 1));
                    heard.first().map(|h| h.snr_db)
                })
                .collect();
            println!("{name} {snr} dB: reported {:.1}", got.iter().sum::<f32>() / got.len().max(1) as f32);
        }
    }
}

/// Two stations' worth of rules: a station never starts over a steady signal,
/// however long it lasts, and gets going once it ends.
#[test]
fn nothing_is_sent_over_another_signal() {
    let mut station = NetStation::new("N0CALL").unwrap();
    let facts = RadioFacts { dial_hz: Some(7_101_000), usable: true, ..RadioFacts::default() };
    let settings =
        NetSettings { license: "general".into(), host: true, relay: true, repeater: false, listen: false };
    station.radio(0.0, facts);
    station.switch_on(0.0, settings).unwrap();
    let (mut random, mut first) = (1u32, None);
    for tick in 0..6_000usize {
        let now = tick as f64 / 10.0;
        let block: Vec<f32> = (0..TICK)
            .map(|k| {
                random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (random >> 20) as f32 / 4096.0 * 0.02 - 0.01;
                let t = (tick * TICK + k) as f64 / f64::from(RATE);
                let tone = (std::f64::consts::TAU * (1000.0 * t).fract()).sin() as f32;
                // From 5 s to 400 s, no louder than the noise was.
                if (5.0..400.0).contains(&now) {
                    noise * 0.5 + tone * 0.005
                } else {
                    noise
                }
            })
            .collect();
        station.radio(now, facts);
        station.feed(now, &block, RATE);
        if station.poll(now).is_some() {
            first = Some(now);
            break;
        }
        assert!(!(6.0..400.0).contains(&now) || station.status(now).in_use, "{now}");
    }
    assert!(first.is_some_and(|t| t > 402.0), "{first:?}");
}
