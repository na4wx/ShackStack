//! ARDOP ARQ driven by the engine, every burst through the transmit
//! coordinator into test files. The other station is a second process (the
//! modem is one per process) joined by audio over its standard input and output.

mod common;

use common::Sim;
use shackstack_domain::module::Output;
use shackstack_domain::protocol::*;
use shackstack_mode_ardop::arq::{ArqConfig, ArqEvent, ArqLink};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command as Process, Stdio};
use std::sync::Mutex;

/// 20 ms of audio.
const TICK: usize = 240;
const ARDOP: &str = "shackstack.mode.ardop-fec";

/// The modem is one per process.
static MODEM: Mutex<()> = Mutex::new(());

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

/// The other station. With `gateway` it answers as a Winlink gateway would.
#[test]
fn answering_station_child() {
    let Some(role) = std::env::var_os("ARDOP_LINK_CHILD") else { return };
    let gateway = role == "gateway";
    let config = ArqConfig { my_call: "N1BBB".into(), grid: "FM18".into(), bandwidth_hz: 500, listen: true };
    let mut link = ArqLink::open(&config).unwrap();
    let mut outgoing: VecDeque<f32> = VecDeque::new();
    let mut heard: Vec<u8> = Vec::new();
    let mut step = 0;
    let stdout = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let mut audio = vec![0.0; TICK];
        let mut events = vec![];
        let incoming = unhex(&line.unwrap());
        if outgoing.is_empty() {
            events = link.feed(&incoming);
        } else {
            for s in audio.iter_mut() {
                *s = outgoing.pop_front().unwrap_or(0.0);
            }
        }
        let mut out = stdout.lock();
        for event in events {
            match event {
                ArqEvent::Transmit(samples) => outgoing.extend(samples),
                ArqEvent::Connected { .. } => {
                    writeln!(out, "@connected").unwrap();
                    if gateway {
                        link.send(b"[WL2K-5.0-B2FWIHJM$]\rCMS via N1BBB >\r");
                    }
                }
                ArqEvent::Data(bytes) => {
                    heard.extend(bytes);
                    let text = String::from_utf8_lossy(&heard).into_owned();
                    if !gateway && step == 0 && text.ends_with("HELLO FROM THE ENGINE\r") {
                        step = 1;
                        writeln!(out, "@received").unwrap();
                        link.send(b"REPLY HEARD\r");
                    }
                    if gateway && step == 0 && text.contains("\rF> ") && text.ends_with('\r') {
                        step = 1;
                        assert!(text.contains("FC EM "), "{text}");
                        heard.clear();
                        link.send(b"FS +\r");
                    } else if gateway && step == 1 && heard.len() > 2 && heard[heard.len() - 2] == 4 {
                        step = 2;
                        writeln!(out, "@received").unwrap();
                        link.send(b"FQ\r");
                    }
                }
                ArqEvent::Disconnected => writeln!(out, "@disconnected").unwrap(),
                ArqEvent::Status(_) => {}
            }
        }
        writeln!(out, "@audio {}", hex(&audio)).unwrap();
        out.flush().unwrap();
    }
}

struct Other {
    child: Child,
    to: ChildStdin,
    from: std::io::Lines<BufReader<ChildStdout>>,
    log: Vec<String>,
}

impl Other {
    fn start(role: &str) -> Self {
        let mut child = Process::new(std::env::current_exe().unwrap())
            .args(["answering_station_child", "--exact", "--nocapture", "--test-threads=1"])
            .env("ARDOP_LINK_CHILD", role)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let to = child.stdin.take().unwrap();
        let from = BufReader::new(child.stdout.take().unwrap()).lines();
        Self { child, to, from, log: Vec::new() }
    }

    fn exchange(&mut self, samples: &[f32]) -> Vec<f32> {
        writeln!(self.to, "{}", hex(samples)).unwrap();
        loop {
            let line = self.from.next().expect("child stopped").unwrap();
            let Some(at) = line.find('@') else { continue };
            match line[at..].strip_prefix("@audio ") {
                Some(samples) => return unhex(samples),
                None => self.log.push(line[at..].to_string()),
            }
        }
    }

    fn finish(mut self) {
        drop(self.to);
        assert!(self.child.wait().unwrap().success());
    }
}

/// The engine's station joined to the other one, 20 ms at a time.
struct Air {
    sim: Sim,
    other: Option<Other>,
    heard: Vec<f32>,
    on_air: VecDeque<f32>,
    bursts: usize,
}

impl Air {
    fn new(name: &str, role: Option<&str>) -> Self {
        let mut sim = Sim::new(name);
        sim.listen(ARDOP);
        let other = role.map(Other::start);
        Self { sim, other, heard: vec![0.0; TICK], on_air: VecDeque::new(), bursts: 0 }
    }

    fn arm(&mut self, minutes: u32) {
        self.sim.run(Command::ArmTestTransmit { dial_hz: 7_101_000, minutes });
    }

    fn call(&mut self, target: &str, winlink: bool) -> Result<Reply, StationError> {
        let generation = self.sim.generation();
        self.sim.station.handle(Command::LinkStart {
            target: Some(target.into()),
            bandwidth_hz: 500,
            listen: false,
            winlink,
            password: String::new(),
            generation,
        })
    }

    fn tick(&mut self) {
        let noise = self.sim.hiss(TICK, 0.02);
        let chunk: Vec<f32> = self.heard.iter().zip(noise).map(|(a, b)| a + b).collect();
        self.sim.step(&chunk);
        for burst in self.sim.transmitted() {
            assert!(self.on_air.is_empty(), "a burst while one is still on the air");
            self.on_air.extend(burst);
            self.bursts += 1;
        }
        let mut sending = vec![0.0; TICK];
        for s in sending.iter_mut() {
            *s = self.on_air.pop_front().unwrap_or(0.0);
        }
        if let Some(other) = self.other.as_mut() {
            self.heard = other.exchange(&sending);
        }
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&mut Self) -> bool) {
        for _ in 0..15_000 {
            self.tick();
            if done(self) {
                return;
            }
        }
        let snap = self.sim.snap();
        panic!("{what}: {:?} {:?} {:?}", snap.operating.link.map(|l| l.state), snap.notice, snap.tx.detail);
    }

    fn connected(&mut self) -> bool {
        self.sim.snap().operating.link.is_some_and(|l| l.connected)
    }

    fn transcript(&mut self) -> String {
        self.sim
            .snap()
            .events
            .into_iter()
            .filter_map(|e| match e.output {
                Output::Text { text } => Some(text),
                _ => None,
            })
            .collect()
    }
}

impl Drop for Air {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.sim.dir);
    }
}

#[test]
fn a_session_connects_exchanges_text_and_disconnects_through_the_coordinator() {
    let _one = MODEM.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut air = Air::new("link-chat", Some("chat"));
    assert_eq!(air.call("N1BBB", false).unwrap_err().code, "tx_not_armed");
    assert_eq!(air.bursts, 0);
    air.arm(15);
    air.call("N1BBB", false).unwrap();
    air.until("connect", Air::connected);
    air.sim.run(Command::LinkSend { text: "HELLO FROM THE ENGINE".into() });
    air.until("reply", |a| a.transcript().contains("REPLY HEARD"));
    air.sim.run(Command::LinkDisconnect);
    air.until("disconnect", |a| a.sim.snap().operating.link.is_none());
    for _ in 0..500 {
        air.tick();
    }
    let other = air.other.take().unwrap();
    assert_eq!(other.log, ["@connected", "@received", "@disconnected"]);
    other.finish();
    let snap = air.sim.snap();
    assert_eq!(snap.tx.state, TxState::Armed, "{:?}", snap.notice);
    assert!(air.transcript().contains("[disconnected]"), "the transcript survives the link closing");
    // The mode is receiving again, not faulted.
    let ardop = snap.modules.iter().find(|m| m.manifest.id == ARDOP).unwrap();
    assert!(ardop.enabled && ardop.fault.is_none());
}

#[test]
fn winlink_runs_over_the_link_and_hangs_up() {
    let _one = MODEM.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut air = Air::new("link-winlink", Some("gateway"));
    air.sim.run(Command::DraftMessage {
        to: "N2CCC".into(),
        body: "Test over ARDOP".into(),
        transport: "Winlink".into(),
    });
    air.arm(15);
    air.call("N1BBB", true).unwrap();
    air.until("mail", |a| a.sim.snap().operating.link.is_none());
    let snap = air.sim.snap();
    assert_eq!(snap.notice.as_deref(), Some("Winlink: 1 sent, 0 received."));
    assert!(air.sim.messages().is_empty(), "the sent draft is removed");
    let other = air.other.take().unwrap();
    assert!(other.log.contains(&"@received".to_string()), "{:?}", other.log);
    other.finish();
}

#[test]
fn stop_expiry_and_an_unanswered_call_end_the_link() {
    let _one = MODEM.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut air = Air::new("link-stop", None);

    air.arm(15);
    air.call("N9ZZZ", false).unwrap();
    air.until("first call", |a| a.bursts == 1);
    air.sim.run(Command::StopTx);
    let snap = air.sim.snap();
    assert!(snap.operating.link.is_none() && snap.tx.state == TxState::Disarmed);
    for _ in 0..1000 {
        air.tick();
    }
    assert_eq!(air.bursts, 1, "nothing is sent after STOP");

    // Listening never gives up by itself; the arm running out ends it.
    air.arm(1);
    let generation = air.sim.generation();
    air.sim.run(Command::LinkStart {
        target: None,
        bandwidth_hz: 500,
        listen: true,
        winlink: false,
        password: String::new(),
        generation,
    });
    let armed_at = air.sim.now();
    air.until("expiry", |a| a.sim.snap().operating.link.is_none());
    assert!((59.0..62.0).contains(&(air.sim.now() - armed_at)));
    assert_eq!(air.sim.snap().tx.state, TxState::Disarmed);

    air.arm(15);
    air.call("N9ZZZ", false).unwrap();
    air.bursts = 0;
    air.on_air.clear();
    air.until("no answer", |a| a.sim.snap().operating.link.is_none());
    assert!(air.bursts >= 2, "the request was repeated");
    let after = air.bursts;
    for _ in 0..1000 {
        air.tick();
    }
    assert_eq!(air.bursts, after);
}
