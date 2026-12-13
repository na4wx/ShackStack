//! Two stations in two processes (the modem is one per process), joined by
//! their audio over the child's standard input and output.

use shackstack_mode_ardop::arq::{ArqConfig, ArqEvent, ArqLink};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

/// 20 ms of audio.
const TICK: usize = 240;

struct Station {
    link: ArqLink,
    outgoing: VecDeque<f32>,
    noise: u32,
}

impl Station {
    fn open(call: &str, listen: bool) -> Self {
        let config = ArqConfig { my_call: call.into(), grid: "FM18".into(), bandwidth_hz: 500, listen };
        Self { link: ArqLink::open(&config).unwrap(), outgoing: VecDeque::new(), noise: call.len() as u32 }
    }

    /// One half-duplex tick: transmits what is queued, or else listens.
    fn tick(&mut self, heard: &[f32]) -> (Vec<f32>, Vec<ArqEvent>) {
        if !self.outgoing.is_empty() {
            let n = TICK.min(self.outgoing.len());
            let mut out: Vec<f32> = self.outgoing.drain(..n).collect();
            out.resize(TICK, 0.0);
            return (out, Vec::new());
        }
        let noisy: Vec<f32> = heard
            .iter()
            .map(|s| {
                self.noise = self.noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                s + ((self.noise >> 16) as f32 / 65_536.0 - 0.5) * 0.02
            })
            .collect();
        let mut events = self.link.feed(&noisy);
        for event in &mut events {
            if let ArqEvent::Transmit(samples) = event {
                self.outgoing.extend(std::mem::take(samples));
            }
        }
        (vec![0.0; TICK], events)
    }
}

fn hex(samples: &[f32]) -> String {
    samples.iter().map(|s| format!("{:04x}", (s * 32_767.0) as i16 as u16)).collect()
}

fn unhex(text: &str) -> Vec<f32> {
    text.as_bytes()
        .chunks(4)
        .map(|c| {
            let v = u16::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap();
            f32::from(v as i16) / 32_767.0
        })
        .collect()
}

const REQUEST: &[u8] = b"Hello from the calling station. 0123456789 0123456789 0123456789 end.";
const REPLY: &[u8] = b"Reply from the answering station.";

/// The answering station: audio in on stdin, audio and events out on stdout.
#[test]
fn answering_station_child() {
    if std::env::var_os("ARDOP_ARQ_CHILD").is_none() {
        return;
    }
    let mut station = Station::open("N0AAA", true);
    let mut received = Vec::new();
    let mut replied = false;
    let stdout = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let (audio, events) = station.tick(&unhex(&line.unwrap()));
        let mut out = stdout.lock();
        for event in events {
            match event {
                ArqEvent::Connected { peer, bandwidth_hz } => {
                    writeln!(out, "@connected {peer} {bandwidth_hz}").unwrap()
                }
                ArqEvent::Data(bytes) => received.extend(bytes),
                ArqEvent::Disconnected => writeln!(out, "@disconnected").unwrap(),
                _ => {}
            }
        }
        if received == REQUEST && !replied {
            replied = true;
            writeln!(out, "@received").unwrap();
            station.link.send(REPLY);
        }
        writeln!(out, "@audio {}", hex(&audio)).unwrap();
        out.flush().unwrap();
    }
}

#[test]
fn two_stations_connect_exchange_data_and_disconnect() {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["answering_station_child", "--exact", "--nocapture", "--test-threads=1"])
        .env("ARDOP_ARQ_CHILD", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut to_child = child.stdin.take().unwrap();
    let mut from_child = BufReader::new(child.stdout.take().unwrap()).lines();

    let mut station = Station::open("N0CALL", false);
    station.link.connect("N0AAA", 5).unwrap();
    let mut heard = vec![0.0; TICK];
    let mut log = Vec::new();
    let mut reply = Vec::new();
    let mut asked_to_disconnect = false;
    let (mut here, mut there) = (false, false);
    // At most five minutes of channel time.

    for _ in 0..15_000 {
        let (audio, events) = station.tick(&heard);
        writeln!(to_child, "{}", hex(&audio)).unwrap();
        loop {
            let line = from_child.next().expect("child stopped").unwrap();
            // libtest may print its own text on the same line.
            let Some(at) = line.find('@') else { continue };
            let line = &line[at..];
            if let Some(samples) = line.strip_prefix("@audio ") {
                heard = unhex(samples);
                break;
            }
            there |= line == "@disconnected";
            log.push(line.to_string());
        }
        for event in events {
            match event {
                ArqEvent::Connected { peer, bandwidth_hz } => {
                    assert_eq!((peer.as_str(), bandwidth_hz), ("N0AAA", 500));
                    log.push("connected".into());
                    station.link.send(REQUEST);
                }
                ArqEvent::Data(bytes) => reply.extend(bytes),
                ArqEvent::Disconnected => here = true,
                ArqEvent::Status(s) => log.push(s),
                ArqEvent::Transmit(_) => {}
            }
        }
        if reply == REPLY && !asked_to_disconnect {
            asked_to_disconnect = true;
            station.link.disconnect().unwrap();
        }
        if here && there {
            break;
        }
    }
    drop(to_child);
    child.wait().unwrap();
    assert!(log.iter().any(|l| l == "@connected N0CALL 500"), "{log:#?}");
    assert!(log.iter().any(|l| l == "@received"), "{log:#?}");
    assert_eq!(String::from_utf8_lossy(&reply), String::from_utf8_lossy(REPLY), "{log:#?}");
    assert!(here && there, "{log:#?}");
}
