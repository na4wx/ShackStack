//! TX-01..TX-03 on the coordinator with a fake output, then a full two-station
//! exchange through the engine into the test-file sink.

use shackstack_domain::protocol::*;
use shackstack_engine::live::{AudioBackend, Capture, CaptureHealth};
use shackstack_engine::tx::{Authorisation, Conditions, Coordinator, Job, TxSink};
use shackstack_engine::{Registry, Station};
use std::net::UdpSocket;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Calls {
    key: u32,
    unkey: u32,
    /// Samples in the last thing played.
    played: usize,
}

struct Fake(Arc<Mutex<Calls>>, bool);

impl TxSink for Fake {
    fn describe(&self) -> String {
        "fake".into()
    }
    fn key(&mut self) -> Result<(), String> {
        self.0.lock().unwrap().key += 1;
        Ok(())
    }
    fn play(&mut self, samples: &[f32], _: u32) -> Result<(), String> {
        self.0.lock().unwrap().played = samples.len();
        Ok(())
    }
    fn unkey(&mut self) -> Result<(), String> {
        self.0.lock().unwrap().unkey += 1;
        if self.1 {
            Ok(())
        } else {
            Err("no reply".into())
        }
    }
}

fn good() -> Conditions {
    Conditions {
        interlock: None,
        now: 1000.0,
        callsign: "N0AAA".into(),
        active_mode: Some("m".into()),
        ..Conditions::default()
    }
}

fn auth() -> Authorisation {
    Authorisation { mode_id: "m".into(), dial_hz: 14_074_000, expires_at: 1300.0 }
}

fn job(start_at: f64) -> Job {
    Job {
        limit_s: shackstack_engine::tx::MAX_TX_S,
        memory: false,
        message: "CQ".into(),
        samples: vec![0.0; 12_000],
        sample_rate: 12_000,
        start_at,
        audio_low_hz: 1000.0,
        audio_high_hz: 1050.0,
        slotted: true,
        late_s: 0.0,
    }
}

fn armed(ok_release: bool) -> (Coordinator, Arc<Mutex<Calls>>) {
    let calls = Arc::new(Mutex::new(Calls::default()));
    let mut c = Coordinator::with_sink(Box::new(Fake(calls.clone(), ok_release)));
    c.arm(auth(), &good()).unwrap();
    (c, calls)
}

fn at(now: f64) -> Conditions {
    Conditions { now, ..good() }
}

type Change = Box<dyn Fn(&mut Conditions, &mut Job)>;

#[test]
fn every_bad_condition_is_refused_without_keying() {
    let cases: Vec<(&str, Change)> = vec![
        ("tx_replay", Box::new(|c, _| c.replay = true)),
        ("tx_expired", Box::new(|c, _| c.now = 1301.0)),
        ("tx_mode", Box::new(|c, _| c.active_mode = Some("other".into()))),
        ("tx_frequency", Box::new(|_, j| j.audio_high_hz = 400_000.0)),
        ("tx_duration", Box::new(|_, j| j.samples = vec![0.0; 181 * 12_000])),
        ("tx_rig", Box::new(|c, _| c.rig_dial_hz = Some(7_074_000))),
        ("tx_rig", Box::new(|c, _| c.rig_ptt = Some(true))),
        ("tx_interlock", Box::new(|c, _| c.interlock = Some("antenna".into()))),
        ("tx_late", Box::new(|_, j| j.start_at = 990.0)),
    ];
    for (code, change) in cases {
        let (mut tx, calls) = armed(true);
        let (mut c, mut j) = (good(), job(1005.0));
        change(&mut c, &mut j);
        assert_eq!(tx.schedule(j, &c).unwrap_err().code, code);
        assert_eq!(calls.lock().unwrap().key, 0);
    }
    let mut none = Coordinator::receive_only();
    assert_eq!(none.arm(auth(), &good()).unwrap_err().code, "tx_unavailable");
    assert_eq!(none.schedule(job(1005.0), &good()).unwrap_err().code, "tx_unavailable");
    let (mut tx, _) = armed(true);
    let anonymous = Conditions { callsign: String::new(), ..good() };
    assert_eq!(tx.arm(auth(), &anonymous).unwrap_err().code, "tx_identity");
}

#[test]
fn only_a_voice_memory_is_sent_while_a_recording_is_open() {
    let (mut tx, _) = armed(true);
    let replaying = Conditions { replay: true, ..good() };
    assert_eq!(tx.schedule(job(1005.0), &replaying).unwrap_err().code, "tx_replay");
    let memory = Job { memory: true, ..job(1005.0) };
    tx.schedule(memory, &replaying).unwrap();
}

#[test]
fn a_fault_is_reported_once_and_an_expiry_is_not_one() {
    let (mut tx, _) = armed(true);
    tx.tick(&at(1301.0));
    assert!(!tx.take_tripped(), "running out is normal");
    let (mut tx, _) = armed(true);
    tx.tick(&good());
    tx.tick(&at(2000.0));
    assert!(tx.take_tripped() && !tx.take_tripped(), "a clock jump");
}

#[test]
fn sends_once_on_time_and_never_late() {
    let (mut tx, calls) = armed(true);
    tx.schedule(job(1002.0), &good()).unwrap();
    for t in [1001.0, 1001.9] {
        tx.tick(&at(t));
    }
    assert_eq!(calls.lock().unwrap().key, 0);
    tx.tick(&at(1002.1));
    assert_eq!(tx.state(), TxState::Transmitting);
    tx.tick(&at(1003.2));
    assert_eq!(tx.state(), TxState::Armed);
    assert_eq!(tx.take_sent(), vec!["CQ".to_string()]);

    tx.schedule(job(1005.0), &at(1003.3)).unwrap();
    tx.tick(&at(1006.0));
    assert_eq!(calls.lock().unwrap().key, 1, "a late frame must not be sent");
    assert_eq!(tx.state(), TxState::Armed);
}

#[test]
fn a_job_that_may_start_late_is_joined_in_step_or_dropped() {
    let slotted = |start_at| Job { late_s: 5.0, samples: vec![0.1; 12 * 12_000], ..job(start_at) };
    let (mut tx, calls) = armed(true);
    // Four seconds into its slot: what is left goes out at once and ends when the whole would have.
    tx.schedule(slotted(996.0), &good()).unwrap();
    tx.tick(&good());
    assert_eq!(tx.state(), TxState::Transmitting);
    assert_eq!(calls.lock().unwrap().played, 8 * 12_000);
    for t in [1004.0, 1007.9] {
        tx.tick(&at(t));
        assert_eq!(tx.state(), TxState::Transmitting);
    }
    tx.tick(&at(1008.1));
    assert_eq!(tx.state(), TxState::Armed);
    // On time, nothing is left out.
    tx.schedule(slotted(1010.0), &at(1009.0)).unwrap();
    tx.tick(&at(1010.05));
    assert_eq!(calls.lock().unwrap().played, 12 * 12_000);
    tx.tick(&at(1014.0));
    tx.tick(&at(1018.0));
    tx.tick(&at(1022.1));
    // Too little left to be decoded.
    assert_eq!(tx.schedule(slotted(1017.0), &at(1022.2)).unwrap_err().code, "tx_late");
    assert_eq!(calls.lock().unwrap().key, 2);
}

#[test]
fn an_interlock_stops_a_transmission_in_progress() {
    let (mut tx, calls) = armed(true);
    tx.schedule(job(1000.0), &good()).unwrap();
    tx.tick(&at(1000.0));
    assert_eq!(tx.state(), TxState::Transmitting);
    tx.tick(&Conditions { interlock: Some("The antenna switch moved.".into()), ..at(1000.5) });
    assert_eq!(tx.state(), TxState::Disarmed);
    assert!(calls.lock().unwrap().unkey >= 1);
}

#[test]
fn stop_jump_watchdog_expiry_and_stuck_ptt() {
    // Stop while scheduled, then nothing fires later.
    let (mut tx, calls) = armed(true);
    tx.schedule(job(1002.0), &good()).unwrap();
    assert_eq!(tx.stop().state, TxState::Disarmed);
    tx.tick(&at(1002.1));
    assert_eq!(calls.lock().unwrap().key, 0);

    // Clock jump while scheduled.
    let (mut tx, calls) = armed(true);
    tx.schedule(job(1050.0), &good()).unwrap();
    tx.tick(&at(1000.0));
    tx.tick(&at(1050.0));
    assert_eq!(tx.state(), TxState::Disarmed);
    assert_eq!(calls.lock().unwrap().key, 0);

    // Watchdog after a stall while keyed.
    let (mut tx, calls) = armed(true);
    tx.schedule(job(1000.0), &good()).unwrap();
    tx.tick(&at(1000.0));
    tx.tick(&at(1004.0));
    assert_eq!(tx.state(), TxState::Disarmed);
    assert!(calls.lock().unwrap().unkey >= 1 && tx.take_sent().is_empty());

    // Authorisation expiry.
    let (mut tx, _) = armed(true);
    tx.tick(&at(1299.0));
    tx.tick(&at(1300.5));
    assert_eq!(tx.state(), TxState::Disarmed);

    // Release that cannot be confirmed latches a fault.
    let (mut tx, _) = armed(false);
    tx.schedule(job(1000.0), &good()).unwrap();
    tx.tick(&at(1000.0));
    let status = tx.stop();
    assert_eq!(status.state, TxState::Fault);
    assert!(status.detail.contains("UNCONFIRMED"));
    assert!(tx.arm(auth(), &good()).is_err());
    assert_eq!(tx.stop().state, TxState::Fault);
}

// --- full exchange through the engine -----------------------------------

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

/// The other station: decodes what we put in the test files and answers.
fn partner_audio(message: &str) -> Vec<f32> {
    let (_, tones) = shackstack_mode_ft8::encode(message, false).unwrap();
    let signal = shackstack_mode_ft8::synthesize(&tones, false, 1500.0, 12_000);
    let mut state = 3u32;
    let mut slot: Vec<f32> = (0..180_000)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((state >> 16) as f32 / 65_536.0 - 0.5) * 0.05
        })
        .collect();
    for (i, s) in signal.iter().enumerate() {
        slot[6000 + i] += s * 0.2;
    }
    slot
}

#[test]
fn a_full_exchange_runs_through_the_test_sink_and_logs_once() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let dir = std::env::temp_dir().join(format!("shackstack-exchange-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let registry = Registry::new(shackstack_builtins::providers()).unwrap();
    let mut s = Station::new(registry, dir.clone(), fixtures).unwrap();

    // Virtual clock starting just before an even slot boundary, near real time.
    let real = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64();
    let start = (real / 30.0).floor() * 30.0 - 1.0;
    let time = Arc::new(Mutex::new(start));
    let clock = time.clone();
    s.set_clock(Box::new(move || *clock.lock().unwrap()));
    let feed = Arc::new(Mutex::new(Vec::new()));
    s.set_audio(Box::new(Feed(feed.clone())));
    let profile =
        Profile { name: "T".into(), callsign: "N0AAA".into(), grid: "AA00".into(), ..Profile::default() };
    s.handle(Command::SaveProfile { profile }).unwrap();
    s.handle(Command::SelectModule { id: "shackstack.mode.ft8".into() }).unwrap();
    s.handle(Command::StartLive { device_id: "sim".into() }).unwrap();
    s.handle(Command::ArmTestTransmit { dial_hz: 14_074_000, minutes: 10 }).unwrap();

    let generation = s.snapshot(0).generation;
    let cq = |generation| Command::StartExchange { partner: None, audio_hz: 1200.0, parity: 0, generation };
    s.handle(Command::CheckClock { server: ntp_server() }).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while s.snapshot(0).clock.is_none() {
        assert!(Instant::now() < end);
        s.tick(0.0);
        std::thread::sleep(Duration::from_millis(10));
    }
    s.handle(cq(generation)).unwrap();

    // Partner replies in odd slots: grid, then R+report, then 73.
    let replies = ["N0AAA N1BBB BB11", "N0AAA N1BBB R-05", "N0AAA N1BBB 73"];
    let mut queue: Vec<f32> = Vec::new();
    let mut queued_for = i64::MIN;
    let mut sent = Vec::new();
    let mut step = 0;
    while *time.lock().unwrap() < start + 130.0 {
        let now = {
            let mut t = time.lock().unwrap();
            *t += 0.1;
            *t
        };
        let slot = (now / 15.0).floor() as i64;
        if slot != queued_for {
            queued_for = slot;
            let odd = slot.rem_euclid(2) == 1;
            queue = match replies.get(step) {
                Some(reply) if odd && !sent.is_empty() => {
                    step += 1;
                    partner_audio(reply)
                }
                _ => vec![0.0; 180_000],
            };
        }
        let chunk: Vec<f32> = queue.drain(..1200.min(queue.len())).collect();
        feed.lock().unwrap().extend(chunk);
        s.tick(0.1);
        let tx = s.snapshot(0).tx;
        if tx.state == TxState::Transmitting {
            let message = tx.pending.unwrap();
            if sent.last() != Some(&message) {
                sent.push(message);
            }
        }
    }
    assert_eq!(sent.len(), 3, "{sent:?}");
    assert_eq!(sent[0], "CQ N0AAA AA00");
    assert!(sent[1].starts_with("N1BBB N0AAA "), "{sent:?}");
    assert_eq!(sent[2], "N1BBB N0AAA RR73");
    let snap = s.snapshot(0);
    assert!(snap.exchange.unwrap().complete, "{:?}", snap.notice);
    let Reply::Contacts(log) =
        s.handle(Command::ListContacts { query: String::new(), practice: true }).unwrap()
    else {
        panic!()
    };
    assert_eq!(log.len(), 1);
    assert_eq!((log[0].contact.call.as_str(), log[0].contact.rst_rcvd.as_str()), ("N1BBB", "-05"));
    assert!(log[0].practice);

    // What went to the sink is decodable audio carrying the announced text.
    let mut files: Vec<_> =
        std::fs::read_dir(dir.join("tx-test")).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    assert_eq!(files.len(), 3);
    let audio = shackstack_dsp::load_wav(&files[0]).unwrap();
    let mut slot = vec![0.0; 180_000];
    slot[6000..6000 + audio.samples.len()].copy_from_slice(&audio.samples);
    let heard =
        shackstack_mode_ft8::decode(&slot, 12_000, false, &mut shackstack_mode_ft8::Calls::new()).unwrap();
    assert_eq!(heard[0].message, "CQ N0AAA AA00");
}

#[test]
fn cw_and_voice_reach_the_test_file_and_lsb_respects_the_band_edge() {
    let dir = std::env::temp_dir().join(format!("shackstack-voice-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let registry = Registry::new(shackstack_builtins::providers()).unwrap();
    let mut s = Station::new(registry, dir.clone(), fixtures.clone()).unwrap();
    let profile = Profile { name: "T".into(), callsign: "N0AAA".into(), ..Profile::default() };
    s.handle(Command::SaveProfile { profile }).unwrap();

    let send = |s: &mut Station, mode: &str, dial_hz: u64, text: &str| {
        s.handle(Command::SelectModule { id: mode.into() })?;
        s.handle(Command::ArmTestTransmit { dial_hz, minutes: 5 })?;
        let generation = s.snapshot(0).generation;
        let audio_hz = 700.0;
        s.handle(Command::TransmitMessage { text: text.into(), audio_hz, parity: 0, generation })
    };
    send(&mut s, "shackstack.mode.cw", 7_030_000, "CQ DE N0AAA").unwrap();
    s.tick(0.02);
    assert_eq!(s.snapshot(0).tx.state, TxState::Transmitting);
    s.handle(Command::StopTx).unwrap();

    let clip = fixtures.join("practice-receive.wav").to_string_lossy().into_owned();
    let Reply::Clips(clips) = s.handle(Command::ImportClip { path: clip }).unwrap() else { panic!() };
    assert_eq!(clips, ["practice-receive"]);
    // Lower sideband just above the band edge would spill below it; upper does not.
    let refused = send(&mut s, "shackstack.mode.lsb", 7_001_000, "practice-receive").unwrap_err();
    assert_eq!(refused.code, "tx_frequency");
    send(&mut s, "shackstack.mode.usb", 7_001_000, "practice-receive").unwrap();
    s.handle(Command::StopTx).unwrap();
    assert_eq!(send(&mut s, "shackstack.mode.usb", 14_200_000, "../secret").unwrap_err().code, "voice");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_repeater_shift_counts_against_the_band_edge() {
    let (mut c, calls) = armed(true);
    let shifted = Conditions { tx_shift_hz: -600_000, ..at(1000.0) };
    assert_eq!(c.schedule(job(1001.0), &shifted).unwrap_err().code, "tx_frequency");
    let inside = Conditions { tx_shift_hz: 100_000, ..at(1000.0) };
    c.schedule(job(1001.0), &inside).unwrap();
    assert_eq!(calls.lock().unwrap().key, 0);
}

/// Hears a CQ in an odd slot, then answers it `late` seconds after the next slot begins. Returns whether
/// it was sending on the next tick, when it is due, and the station with its folder.
fn answer_a_cq(name: &str, late: f64) -> (bool, f64, Station, PathBuf) {
    let dir = std::env::temp_dir().join(format!("shackstack-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let registry = Registry::new(shackstack_builtins::providers()).unwrap();
    let mut s = Station::new(registry, dir.clone(), dir.join("none")).unwrap();
    let time = Arc::new(Mutex::new(1_799_999_985.0));
    let clock = time.clone();
    s.set_clock(Box::new(move || *clock.lock().unwrap()));
    let feed = Arc::new(Mutex::new(Vec::new()));
    s.set_audio(Box::new(Feed(feed.clone())));
    let profile =
        Profile { name: "T".into(), callsign: "N0AAA".into(), grid: "AA00".into(), ..Profile::default() };
    s.handle(Command::SaveProfile { profile }).unwrap();
    s.handle(Command::SelectModule { id: "shackstack.mode.ft8".into() }).unwrap();
    s.handle(Command::StartLive { device_id: "sim".into() }).unwrap();
    s.handle(Command::ArmTestTransmit { dial_hz: 14_074_000, minutes: 10 }).unwrap();
    let mut audio = partner_audio("CQ N1BBB BB11");
    audio.resize(((15.0 + late) * 12_000.0) as usize, 0.0);
    for chunk in audio.chunks(1200) {
        *time.lock().unwrap() += chunk.len() as f64 / 12_000.0;
        feed.lock().unwrap().extend_from_slice(chunk);
        s.tick(0.1);
    }
    s.settle();
    let generation = s.snapshot(0).generation;
    s.handle(Command::WorkCaller { call: "N1BBB".into(), audio_hz: 1200.0, generation }).unwrap();
    s.tick(0.0);
    let tx = s.snapshot(0).tx;
    (tx.state == TxState::Transmitting, tx.starts_at.unwrap() - 1_800_000_000.0, s, dir)
}

#[test]
fn answering_during_our_own_slot_sends_at_once_and_can_be_decoded() {
    let late = 3.0;
    let (sending, _, mut s, dir) = answer_a_cq("answer-now", late);
    assert!(sending, "{:?}", s.snapshot(0).tx);
    let file = std::fs::read_dir(dir.join("tx-test")).unwrap().next().unwrap().unwrap().path();
    let audio = shackstack_dsp::load_wav(&file).unwrap();
    // As the other station hears it: starting late, but in step with the slot.
    let mut slot = vec![0.0; 180_000];
    let at = (late * 12_000.0) as usize;
    slot[at..at + audio.samples.len()].copy_from_slice(&audio.samples);
    let heard =
        shackstack_mode_ft8::decode(&slot, 12_000, false, &mut shackstack_mode_ft8::Calls::new()).unwrap();
    assert_eq!(heard[0].message, "N1BBB N0AAA AA00");
    assert!((heard[0].time_s - 0.66).abs() < 0.1, "{}", heard[0].time_s);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn answering_too_late_in_our_slot_or_in_theirs_waits_for_our_next_one() {
    for (name, late) in [("answer-late", 8.0), ("answer-theirs", 17.0)] {
        let (sending, starts, _, dir) = answer_a_cq(name, late);
        assert!(!sending, "{name}");
        assert!((starts - 30.5).abs() < 0.01, "{name}: {starts}");
        std::fs::remove_dir_all(dir).ok();
    }
}
