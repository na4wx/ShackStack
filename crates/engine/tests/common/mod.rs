//! A station on a virtual clock, hearing what the test feeds it and
//! transmitting only into test files.
#![allow(dead_code)]

use shackstack_domain::protocol::*;
use shackstack_engine::live::{AudioBackend, Capture, CaptureHealth};
use shackstack_engine::{Registry, Station};
use std::collections::BTreeSet;
use std::net::UdpSocket;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Feed(Arc<Mutex<Vec<f32>>>);

impl AudioBackend for Feed {
    fn inputs(&self) -> Result<Vec<AudioDevice>, String> {
        Ok(vec![])
    }
    fn open(&self, _: &str) -> Result<Box<dyn Capture>, String> {
        Ok(Box::new(Feed(self.0.clone())))
    }
}

impl Capture for Feed {
    fn name(&self) -> String {
        "sim".into()
    }
    fn sample_rate(&self) -> u32 {
        12_000
    }
    fn channels(&self) -> u16 {
        1
    }
    fn read(&mut self, out: &mut Vec<f32>) -> CaptureHealth {
        out.append(&mut self.0.lock().unwrap());
        CaptureHealth { dropped: 0, error: None }
    }
}

pub struct Sim {
    pub station: Station,
    pub dir: PathBuf,
    pub time: Arc<Mutex<f64>>,
    feed: Arc<Mutex<Vec<f32>>>,
    seen: BTreeSet<PathBuf>,
    noise: u32,
}

impl Sim {
    /// Station `N0AAA` in `AA00`, clock two seconds before an even FT8 slot.
    pub fn new(name: &str) -> Self {
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let dir = std::env::temp_dir().join(format!("shackstack-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let registry = Registry::new(shackstack_builtins::providers()).unwrap();
        let mut station = Station::new(registry, dir.clone(), fixtures).unwrap();
        let real = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
        let time = Arc::new(Mutex::new((real / 60.0).floor() * 60.0 - 2.0));
        let clock = time.clone();
        station.set_clock(Box::new(move || *clock.lock().unwrap()));
        let feed = Arc::new(Mutex::new(Vec::new()));
        station.set_audio(Box::new(Feed(feed.clone())));
        let profile =
            Profile { name: "T".into(), callsign: "N0AAA".into(), grid: "AA00".into(), ..Profile::default() };
        station.handle(Command::SaveProfile { profile }).unwrap();
        Self { station, dir, time, feed, seen: BTreeSet::new(), noise: 7 }
    }

    pub fn run(&mut self, command: Command) -> Reply {
        self.station.handle(command).unwrap()
    }

    pub fn snap(&mut self) -> Snapshot {
        self.station.snapshot(0)
    }

    pub fn generation(&mut self) -> u64 {
        self.snap().generation
    }

    pub fn listen(&mut self, mode: &str) {
        self.run(Command::SelectModule { id: mode.into() });
        self.run(Command::StartLive { device_id: "sim".into() });
    }

    pub fn now(&self) -> f64 {
        *self.time.lock().unwrap()
    }

    /// Moves time on by the length of `audio` (12 kHz) and hands it over.
    pub fn step(&mut self, audio: &[f32]) {
        let seconds = audio.len() as f64 / 12_000.0;
        *self.time.lock().unwrap() += seconds;
        self.feed.lock().unwrap().extend_from_slice(audio);
        self.station.tick(seconds);
    }

    pub fn hiss(&mut self, n: usize, level: f32) -> Vec<f32> {
        (0..n)
            .map(|_| {
                self.noise = self.noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((self.noise >> 16) as f32 / 65_536.0 - 0.5) * level
            })
            .collect()
    }

    /// A tenth of a second of quiet band.
    pub fn idle(&mut self) {
        let quiet = self.hiss(1200, 0.02);
        self.step(&quiet);
    }

    pub fn check_clock(&mut self) {
        self.run(Command::CheckClock { server: ntp_server() });
        let end = Instant::now() + Duration::from_secs(5);
        while self.snap().clock.is_none() {
            assert!(Instant::now() < end);
            self.station.tick(0.0);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Test transmissions written since the last call, oldest first.
    pub fn transmitted(&mut self) -> Vec<Vec<f32>> {
        let Ok(entries) = std::fs::read_dir(self.dir.join("tx-test")) else { return vec![] };
        let mut new: Vec<PathBuf> =
            entries.map(|e| e.unwrap().path()).filter(|p| !self.seen.contains(p)).collect();
        new.sort();
        new.into_iter()
            .map(|p| {
                let audio = shackstack_dsp::load_wav(&p).unwrap();
                assert_eq!(audio.sample_rate, 12_000);
                self.seen.insert(p);
                audio.samples
            })
            .collect()
    }

    pub fn messages(&mut self) -> Vec<Message> {
        let Reply::Messages(list) = self.run(Command::ListMessages) else { panic!() };
        list
    }
}

fn ntp_server() -> String {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    let address = socket.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        let mut buf = [0u8; 48];
        let (_, from) = socket.recv_from(&mut buf).unwrap();
        let mut reply = [0u8; 48];
        (reply[0], reply[1]) = (0x24, 2);
        reply[24..32].copy_from_slice(&buf[40..48]);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        let mut ts = [0u8; 8];
        ts[..4].copy_from_slice(&((now.as_secs() + 2_208_988_800) as u32).to_be_bytes());
        ts[4..].copy_from_slice(&((u64::from(now.subsec_nanos()) << 32) / 1_000_000_000).to_be_bytes()[4..]);
        reply[32..40].copy_from_slice(&ts);
        reply[40..48].copy_from_slice(&ts);
        socket.send_to(&reply, from).unwrap();
    });
    address
}
