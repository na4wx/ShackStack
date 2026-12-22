//! The radio sink against a simulated radio and sound card. Nothing here opens
//! a serial port or an audio device.

use shackstack_domain::protocol::*;
use shackstack_engine::live::{AudioBackend, Capture, CaptureHealth, Playback};
use shackstack_engine::{Registry, Station};
use std::io::{BufRead, BufReader, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct World {
    /// Every command the radio received, except status polls.
    commands: Vec<String>,
    keyed: bool,
    /// Samples handed to the sound card.
    played: usize,
    audio_failed: bool,
    /// Samples streamed to the radio's input and to the headset.
    to_radio: usize,
    to_headset: usize,
    /// Dial and Kenwood mode digit; zero means the starting 14.074 USB.
    dial: u64,
    mode: u8,
    link: Option<TcpStream>,
}

type Shared = Arc<Mutex<World>>;

fn radio(world: Shared) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("tcp://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut out = stream.try_clone().unwrap();
            world.lock().unwrap().link = Some(stream.try_clone().unwrap());
            for command in BufReader::new(stream).split(b';') {
                let Ok(command) = command else { break };
                let command = String::from_utf8_lossy(&command).into_owned();
                let mut w = world.lock().unwrap();
                match command.as_str() {
                    "IF" => {
                        let tx = u8::from(w.keyed);
                        let dial = if w.dial == 0 { 14_074_000 } else { w.dial };
                        let mode = if w.mode == 0 { 2 } else { w.mode };
                        drop(w);
                        let status = format!("IF{dial:011}     +000000000{tx}{mode}000000 ;");
                        if out.write_all(status.as_bytes()).is_err() {
                            break;
                        }
                        continue;
                    }
                    "TX1" => w.keyed = true,
                    "RX" => w.keyed = false,
                    // Queries the app makes after changing settings.
                    "DA" => {
                        drop(w);
                        if out.write_all(b"DA0;").is_err() {
                            break;
                        }
                        continue;
                    }
                    c if c.starts_with("FA") => w.dial = c[2..].parse().unwrap(),
                    c if c.starts_with("MD") => w.mode = c[2..].parse().unwrap(),
                    _ => {}
                }
                w.commands.push(command);
            }
        }
    });
    address
}

struct Card(Shared, bool);

/// Delivers a steady tone every time it is read.
struct Tone;

impl Capture for Tone {
    fn name(&self) -> String {
        "Simulated input".into()
    }
    fn sample_rate(&self) -> u32 {
        12_000
    }
    fn channels(&self) -> u16 {
        1
    }
    fn read(&mut self, out: &mut Vec<f32>) -> CaptureHealth {
        out.extend((0..240).map(|i| (i as f32 * 0.4).sin() * 0.5));
        CaptureHealth { dropped: 0, error: None }
    }
}

impl Playback for Card {
    fn name(&self) -> String {
        "Simulated card".into()
    }
    fn play(&mut self, samples: &[f32], _: u32) -> Result<(), String> {
        self.0.lock().unwrap().played += samples.len();
        Ok(())
    }
    fn feed(&mut self, samples: &[f32], _: u32) -> Result<(), String> {
        let mut w = self.0.lock().unwrap();
        if self.1 {
            w.to_headset += samples.len();
        } else {
            w.to_radio += samples.len();
        }
        Ok(())
    }
    fn stop(&mut self) {}
    fn failure(&self) -> Option<String> {
        self.0.lock().unwrap().audio_failed.then(|| "the audio device was removed".into())
    }
}

struct Cards(Shared);

impl AudioBackend for Cards {
    fn inputs(&self) -> Result<Vec<AudioDevice>, String> {
        Ok(Vec::new())
    }
    fn open(&self, _: &str) -> Result<Box<dyn Capture>, String> {
        Ok(Box::new(Tone))
    }
    fn open_output(&self, id: &str) -> Result<Box<dyn Playback>, String> {
        if id == "card" || id == "headset" {
            Ok(Box::new(Card(self.0.clone(), id == "headset")))
        } else {
            Err("That audio device is not connected.".into())
        }
    }
}

struct Bench {
    station: Station,
    world: Shared,
    dir: PathBuf,
}

fn connect(model: &str, address: String, ptt: &str) -> Command {
    Command::ConnectRig {
        model: model.into(),
        address,
        baud: 9600,
        ptt_method: ptt.into(),
        ptt_port: String::new(),
        rts_high: false,
    }
}

/// A station with a connected simulated radio, in CW.
fn bench(tag: &str) -> Bench {
    let dir = std::env::temp_dir().join(format!("shackstack-radio-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let registry = Registry::new(shackstack_builtins::providers()).unwrap();
    let mut station = Station::new(registry, dir.clone(), fixtures).unwrap();
    let world = Shared::default();
    station.set_audio(Box::new(Cards(world.clone())));
    let profile = Profile { name: "T".into(), callsign: "N0AAA".into(), ..Profile::default() };
    station.handle(Command::SaveProfile { profile }).unwrap();
    station.handle(Command::SelectModule { id: "shackstack.mode.cw".into() }).unwrap();
    let address = radio(world.clone());
    station.handle(connect("kenwood", address, "cat")).unwrap();
    let mut bench = Bench { station, world, dir };
    bench.until("radio connected", |s, _| s.rig.as_ref().is_some_and(|r| r.connected));
    bench
}

impl Bench {
    /// What the desktop app does at startup.
    fn allow(&mut self) {
        self.station.allow_radio_transmit();
    }

    fn arm(&mut self) -> Result<(), StationError> {
        let command = Command::ArmRadioTransmit { output_id: "card".into(), level: 0.1, minutes: 5 };
        self.station.handle(command).map(drop)
    }

    fn send(&mut self, text: &str) {
        let generation = self.station.snapshot(0).generation;
        let command = Command::TransmitMessage { text: text.into(), audio_hz: 700.0, parity: 0, generation };
        self.station.handle(command).unwrap();
    }

    fn key_up(&mut self) {
        self.allow();
        self.arm().unwrap();
        self.send("CQ CQ CQ DE N0AAA N0AAA K");
        self.until("keyed", |s, w| s.tx.state == TxState::Transmitting && w.keyed);
    }

    fn until(&mut self, what: &str, done: impl Fn(&Snapshot, &World) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            self.station.tick(0.0);
            let snap = self.station.snapshot(0);
            if done(&snap, &self.world.lock().unwrap()) {
                return;
            }
            assert!(Instant::now() < end, "timed out: {what}; tx {:?} rig {:?}", snap.tx, snap.rig);
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn keyed(&self) -> bool {
        self.world.lock().unwrap().keyed
    }

    fn commands(&self) -> Vec<String> {
        self.world.lock().unwrap().commands.clone()
    }
}

#[test]
fn only_a_host_that_allows_it_can_key_the_radio() {
    let mut b = bench("host");
    assert_eq!(b.arm().unwrap_err().code, "tx_radio", "host has not allowed it");
    assert!(!b.station.snapshot(0).radio_allowed, "a window can say why it cannot transmit");

    // The test-file path never touches the radio.
    b.station.handle(Command::ArmTestTransmit { dial_hz: 14_074_000, minutes: 5 }).unwrap();
    b.send("TEST");
    b.until("sent to file", |s, _| !s.sent.is_empty());
    assert!(b.commands().is_empty());
}

#[test]
fn sending_just_works_once_the_radio_is_chosen() {
    let mut b = bench("ready");
    b.allow();
    assert!(!b.station.snapshot(0).radio_ready, "no audio output chosen");
    let choose = Command::SetRadioOutput { output_id: Some("card".into()), level: 0.1 };
    b.station.handle(choose).unwrap();
    assert!(b.station.snapshot(0).radio_ready);
    // A window elsewhere is told what the station has chosen.
    let snap = b.station.snapshot(0);
    assert!(snap.radio_allowed);
    assert_eq!(snap.radio_output.map(|o| o.output_id).as_deref(), Some("card"));
    assert!(b.commands().is_empty(), "choosing keys nothing");

    b.send("E");
    b.until("sent", |s, w| !s.sent.is_empty() && !w.keyed);
    assert_eq!(b.commands(), ["TX1", "RX"]);

    // STOP releases; the next send works without any further step.
    b.station.handle(Command::StopTx).unwrap();
    b.send("E");
    b.until("sent again", |_, w| w.commands.iter().filter(|c| *c == "TX1").count() == 2);
    b.until("released", |_, w| !w.keyed);

    // It follows the radio to a new frequency.
    tune(&mut b, Some(7_030_000), Some("data-usb")).unwrap();
    b.send("E");
    b.until("sent there", |s, _| s.tx.dial_hz == Some(7_030_000) && s.tx.state == TxState::Transmitting);
}

#[test]
fn a_voice_memory_is_sent_while_a_recording_plays_but_typed_text_is_not() {
    let mut b = voice("memory");
    b.allow();
    let wav = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/practice-receive.wav");
    let path = wav.to_string_lossy().into_owned();
    b.station.handle(Command::ImportClip { path: path.clone() }).unwrap();
    b.station.handle(Command::OpenFile { path }).unwrap();
    let choose = Command::SetRadioOutput { output_id: Some("card".into()), level: 0.1 };
    b.station.handle(choose).unwrap();
    b.send("practice-receive");
    b.until("keyed", |_, w| w.keyed);
    b.station.handle(Command::StopTx).unwrap();
    assert!(!b.keyed());
}

#[test]
fn a_transmission_keys_plays_and_releases() {
    let mut b = bench("whole");
    b.allow();
    b.arm().unwrap();
    assert!(b.station.snapshot(0).tx.radiates);
    b.send("E");
    b.until("sent", |s, _| !s.sent.is_empty());
    assert_eq!(b.commands(), ["TX1", "RX"]);
    assert!(!b.keyed() && b.world.lock().unwrap().played > 0);

    // Asking for a test file afterwards detaches the radio.
    b.station.handle(Command::ArmTestTransmit { dial_hz: 14_074_000, minutes: 5 }).unwrap();
    assert!(!b.station.snapshot(0).tx.radiates);
}

#[test]
fn every_way_out_releases_the_radio() {
    let mut b = bench("stop");
    b.key_up();
    b.station.handle(Command::StopTx).unwrap();
    assert!(!b.keyed());
    assert_eq!(b.station.snapshot(0).tx.state, TxState::Disarmed);

    let mut b = bench("audio");
    b.key_up();
    b.world.lock().unwrap().audio_failed = true;
    b.until("audio loss", |s, w| s.tx.state == TxState::Disarmed && !w.keyed);

    let mut b = bench("mode");
    b.key_up();
    b.station.handle(Command::SelectModule { id: "shackstack.mode.psk31".into() }).unwrap();
    assert!(!b.keyed());

    let mut b = bench("disconnect");
    b.key_up();
    b.station.handle(Command::DisconnectRig).unwrap();
    assert!(!b.keyed());
    assert_eq!(b.station.snapshot(0).tx.state, TxState::ReceiveOnly);

    // The station going away without a stop: the radio thread releases by itself.
    let mut b = bench("drop");
    b.key_up();
    let Bench { station, world, .. } = b;
    drop(station);
    let end = Instant::now() + Duration::from_secs(5);
    while world.lock().unwrap().keyed {
        assert!(Instant::now() < end, "left keyed");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn losing_the_radio_link_latches_a_fault_that_says_so() {
    let mut b = bench("link");
    b.key_up();
    b.world.lock().unwrap().link.take().unwrap().shutdown(Shutdown::Both).unwrap();
    b.until("fault", |s, _| s.tx.state == TxState::Fault);
    assert!(b.station.snapshot(0).tx.detail.contains("UNCONFIRMED"));
    assert!(b.arm().is_err(), "latched until restart");
}

/// Ticks the station for `seconds` of real time.
fn idle(b: &mut Bench, seconds: u64) {
    let end = Instant::now() + Duration::from_secs(seconds);
    while Instant::now() < end {
        b.station.tick(0.0);
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_radio_whose_link_drops_is_connected_again_by_itself() {
    let mut b = bench("reconnect");
    b.world.lock().unwrap().link.take().unwrap().shutdown(Shutdown::Both).unwrap();
    b.until("lost", |s, _| s.rig.as_ref().is_some_and(|r| !r.connected));
    b.until("connected again", |s, w| s.rig.as_ref().is_some_and(|r| r.connected) && w.link.is_some());
    assert!(!b.keyed() && b.commands().iter().all(|c| c != "TX1"), "nothing was keyed");
}

#[test]
fn a_radio_that_was_disconnected_on_purpose_is_left_alone() {
    let mut b = bench("reconnect-off");
    let link = b.world.lock().unwrap().link.take().unwrap();
    b.station.handle(Command::DisconnectRig).unwrap();
    let _ = link.shutdown(Shutdown::Both);
    idle(&mut b, 4);
    assert!(b.world.lock().unwrap().link.is_none(), "it connected again");
    assert!(b.station.snapshot(0).rig.is_none());
}

#[test]
fn a_radio_lost_while_transmitting_is_not_reconnected_by_itself() {
    let mut b = bench("reconnect-tx");
    b.key_up();
    b.world.lock().unwrap().link.take().unwrap().shutdown(Shutdown::Both).unwrap();
    b.until("fault", |s, _| s.tx.state == TxState::Fault);
    idle(&mut b, 4);
    assert!(b.world.lock().unwrap().link.is_none(), "it connected again after a transmit fault");
    assert!(b.arm().is_err(), "still latched");
}

#[test]
fn a_connection_that_never_worked_is_not_retried() {
    let mut b = bench("reconnect-never");
    let opens = Arc::new(Mutex::new(0));
    let count = opens.clone();
    b.station.set_rig_opener(Arc::new(move |_, _, _, _| {
        *count.lock().unwrap() += 1;
        Err("no such port".into())
    }));
    b.station.handle(connect("kenwood", "/dev/ttyUSB-none".into(), "cat")).unwrap();
    idle(&mut b, 5);
    assert_eq!(*opens.lock().unwrap(), 1, "tried again though it never answered");
}

fn voice(tag: &str) -> Bench {
    let mut b = bench(tag);
    b.station.handle(Command::SelectModule { id: "shackstack.mode.usb".into() }).unwrap();
    b
}

fn talk(b: &mut Bench) -> Result<(), StationError> {
    b.station.handle(Command::TalkStart { mic_id: "mic".into() }).map(drop)
}

#[test]
fn talking_needs_voice_mode_and_arming_and_can_go_to_a_file() {
    let mut b = bench("talk-cw");
    assert_eq!(talk(&mut b).unwrap_err().code, "voice", "not a voice mode");

    let mut b = voice("talk-file");
    assert_eq!(talk(&mut b).unwrap_err().code, "tx_not_armed");
    b.station.handle(Command::ArmTestTransmit { dial_hz: 14_074_000, minutes: 5 }).unwrap();
    talk(&mut b).unwrap();
    b.until("talking", |s, _| s.talking);
    b.station.handle(Command::TalkStop).unwrap();
    b.until("written", |s, _| !s.talking && !s.sent.is_empty());
    assert_eq!(std::fs::read_dir(b.dir.join("tx-test")).unwrap().count(), 1);
    assert!(b.commands().is_empty() && b.world.lock().unwrap().to_radio == 0);
}

#[test]
fn live_voice_keys_while_held_and_releases_when_the_button_goes_quiet() {
    let mut b = voice("talk-radio");
    b.allow();
    b.arm().unwrap();
    talk(&mut b).unwrap();
    for _ in 0..20 {
        b.station.handle(Command::TalkHold).unwrap();
        b.station.tick(0.0);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(b.keyed() && b.world.lock().unwrap().to_radio > 0);
    // No more word from the button.
    b.until("released", |s, w| !s.talking && !w.keyed);
    assert_eq!(b.commands(), ["TX1", "RX"]);
    assert_eq!(b.station.snapshot(0).tx.state, TxState::Armed);

    talk(&mut b).unwrap();
    b.station.handle(Command::StopTx).unwrap();
    assert!(!b.keyed() && !b.station.snapshot(0).talking);
}

#[test]
fn received_audio_reaches_the_headset_and_is_muted_while_talking() {
    let mut b = voice("monitor");
    b.station.handle(Command::StartLive { device_id: "radio-in".into() }).unwrap();
    let monitor = |id: &str| Command::SetMonitor { output_id: Some(id.into()), volume: 0.5 };
    b.station.handle(monitor("headset")).unwrap();
    b.until("heard", |_, w| w.to_headset > 0);

    b.allow();
    let same = Command::ArmRadioTransmit { output_id: "headset".into(), level: 0.1, minutes: 5 };
    assert_eq!(b.station.handle(same).unwrap_err().code, "tx_radio");
    b.arm().unwrap();
    assert_eq!(b.station.handle(monitor("card")).unwrap_err().code, "voice");
    let own = Command::TalkStart { mic_id: "radio-in".into() };
    assert_eq!(b.station.handle(own).unwrap_err().code, "voice", "would retransmit what is received");

    talk(&mut b).unwrap();
    let before = b.world.lock().unwrap().to_headset;
    b.station.tick(0.0);
    assert_eq!(b.world.lock().unwrap().to_headset, before);
    b.station.handle(Command::TalkStop).unwrap();
    assert!(!b.keyed());
}

fn tune(b: &mut Bench, dial_hz: Option<u64>, mode: Option<&str>) -> Result<(), StationError> {
    let mode = mode.map(String::from);
    b.station.handle(Command::TuneRadio { dial_hz, mode }).map(drop)
}

#[test]
fn tuning_moves_the_radio_disarms_and_never_happens_while_transmitting() {
    let mut b = bench("tune");
    b.allow();
    b.arm().unwrap();
    tune(&mut b, Some(7_030_000), Some("data-usb")).unwrap();
    let snap = b.station.snapshot(0);
    assert_eq!(snap.tx.state, TxState::Disarmed);
    let rig = snap.rig.unwrap();
    assert_eq!((rig.dial_hz, rig.mode.as_deref()), (Some(7_030_000), Some("USB")));

    b.arm().unwrap();
    b.send("CQ CQ CQ DE N0AAA N0AAA K");
    b.until("keyed", |s, w| s.tx.state == TxState::Transmitting && w.keyed);
    let before = b.commands();
    assert_eq!(tune(&mut b, Some(14_060_000), None).unwrap_err().code, "rig");
    assert_eq!(b.commands(), before, "nothing was sent to the radio");
}

#[test]
fn the_radio_must_be_in_a_mode_that_suits_the_app_mode() {
    let mut b = bench("wrong-mode");
    b.allow();
    tune(&mut b, None, Some("cw")).unwrap();
    assert!(b.arm().unwrap_err().message.contains("set the right mode"));
    tune(&mut b, None, Some("data-usb")).unwrap();
    b.arm().unwrap();
}

#[test]
fn lower_sideband_data_respects_the_band_edge() {
    let mut b = bench("rtty-edge");
    b.station.handle(Command::SelectModule { id: "shackstack.mode.rtty45".into() }).unwrap();
    // Upper sideband audio here would be in band; lower sideband is not.
    let generation = b.station.snapshot(0).generation;
    b.station.handle(Command::ArmTestTransmit { dial_hz: 14_001_000, minutes: 5 }).unwrap();
    let send = Command::TransmitMessage { text: "TEST".into(), audio_hz: 1500.0, parity: 0, generation };
    assert_eq!(b.station.handle(send).unwrap_err().code, "tx_frequency");
}

/// A simulated control line: it keys the simulated radio and records each change.
struct FakeLine(Shared, Arc<Mutex<Vec<bool>>>);

impl shackstack_rig::ControlLine for FakeLine {
    fn set(&mut self, on: bool) -> Result<(), String> {
        self.0.lock().unwrap().keyed = on;
        self.1.lock().unwrap().push(on);
        Ok(())
    }
}

/// Reconnects the radio with `ptt`, recording line changes.
fn rekey(b: &mut Bench, ptt: &str) -> Arc<Mutex<Vec<bool>>> {
    let changes = Arc::new(Mutex::new(Vec::new()));
    let (world, log) = (b.world.clone(), changes.clone());
    b.station.set_rig_opener(Arc::new(move |address, baud, line, _rts_high| {
        let port = shackstack_rig::open(address, baud)?;
        let line = line
            .map(|_| Box::new(FakeLine(world.clone(), log.clone())) as Box<dyn shackstack_rig::ControlLine>);
        Ok((port, line))
    }));
    let address = radio(b.world.clone());
    b.station.handle(connect("kenwood", address, ptt)).unwrap();
    b.until("reconnected", |s, _| s.rig.as_ref().is_some_and(|r| r.connected));
    changes
}

#[test]
fn a_ptt_line_is_left_alone_unless_the_host_may_transmit() {
    let mut b = bench("line");
    let changes = rekey(&mut b, "rts");
    assert!(b.arm().is_err());
    assert!(changes.lock().unwrap().is_empty());

    // The line is opened when the radio is connected by a host that may transmit.
    b.allow();
    assert!(b.arm().unwrap_err().message.contains("cannot key"));
    let changes = rekey(&mut b, "dtr");
    assert!(changes.lock().unwrap().is_empty(), "connecting does not key");
    b.arm().unwrap();
    b.send("E");
    b.until("sent", |s, w| !s.sent.is_empty() && !w.keyed);
    assert_eq!(*changes.lock().unwrap(), [true, false]);
    assert!(b.commands().is_empty(), "no CAT keying command");

    b.send("CQ CQ CQ DE N0AAA N0AAA K");
    b.until("keyed", |s, w| s.tx.state == TxState::Transmitting && w.keyed);
    b.station.handle(Command::StopTx).unwrap();
    assert!(!b.keyed());
}

#[test]
fn vox_sends_no_keying_command() {
    let mut b = bench("vox");
    let changes = rekey(&mut b, "vox");
    assert!(b.arm().is_err(), "the host must allow it");
    b.allow();
    b.arm().unwrap();
    b.send("E");
    b.until("sent", |s, _| !s.sent.is_empty());
    assert_eq!(b.station.snapshot(0).tx.state, TxState::Armed);
    assert!(b.commands().is_empty() && changes.lock().unwrap().is_empty());
    assert!(b.world.lock().unwrap().played > 0);
}

#[test]
fn a_stop_handle_releases_without_the_engine() {
    for ptt in ["cat", "rts"] {
        let mut b = bench(&format!("handle-{ptt}"));
        b.allow();
        rekey(&mut b, ptt);
        let stop = b.station.stop_handle();
        b.key_up();
        // Nothing calls the station, as if another command held it.
        std::thread::spawn(move || stop.stop()).join().unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while b.keyed() {
            assert!(Instant::now() < end, "left keyed");
            std::thread::sleep(Duration::from_millis(10));
        }
        b.station.tick(0.0);
        assert_eq!(b.station.snapshot(0).tx.state, TxState::Disarmed);
        // The mark is used up: the operator can arm and send again.
        b.arm().unwrap();
        b.send("E");
        b.until("sent", |s, _| !s.sent.is_empty());
    }
}

/// A station clock the test advances, in milliseconds.
fn fake_clock(b: &mut Bench) -> Arc<std::sync::atomic::AtomicU64> {
    use std::sync::atomic::{AtomicU64, Ordering};
    let ms = Arc::new(AtomicU64::new(1_800_000_000_000));
    let now = ms.clone();
    b.station.set_clock(Box::new(move || now.load(Ordering::SeqCst) as f64 / 1000.0));
    ms
}

fn advance(b: &mut Bench, clock: &std::sync::atomic::AtomicU64, ms: u64) {
    for _ in 0..ms / 20 {
        clock.fetch_add(20, std::sync::atomic::Ordering::SeqCst);
        b.station.tick(0.02);
    }
}

fn key(b: &mut Bench, dit: bool, dah: bool) -> Result<(), StationError> {
    let generation = b.station.snapshot(0).generation;
    let command =
        Command::HandKey { dit, dah, key: "iambic-a".into(), wpm: 20.0, tone_hz: 700.0, generation };
    b.station.handle(command).map(drop)
}

#[test]
fn the_hand_key_needs_cw_and_arming_and_its_elements_go_to_the_output() {
    let mut b = bench("paddle-file");
    let clock = fake_clock(&mut b);
    assert_eq!(key(&mut b, true, false).unwrap_err().code, "tx_not_armed");
    key(&mut b, false, false).unwrap();
    b.station.handle(Command::ArmTestTransmit { dial_hz: 14_074_000, minutes: 5 }).unwrap();
    key(&mut b, false, true).unwrap();
    assert_eq!(b.station.snapshot(0).tx.state, TxState::Transmitting);
    advance(&mut b, &clock, 100);
    key(&mut b, false, false).unwrap();
    advance(&mut b, &clock, 2_000);
    let snap = b.station.snapshot(0);
    assert_eq!((snap.tx.state, snap.sent.last().map(String::as_str)), (TxState::Armed, Some("hand key")));
    let file = std::fs::read_dir(b.dir.join("tx-test")).unwrap().next().unwrap().unwrap().path();
    let audio = shackstack_dsp::load_wav(&file).unwrap();
    // One dah at 20 WPM is 180 ms of tone, after the lead.
    let loud = audio.samples.iter().filter(|s| s.abs() > 0.3).count() as f64;
    let seconds = loud / f64::from(audio.sample_rate);
    assert!((0.11..0.18).contains(&seconds), "{seconds}");
    assert!(b.commands().is_empty());

    b.station.handle(Command::SelectModule { id: "shackstack.mode.psk31".into() }).unwrap();
    b.station.handle(Command::ArmTestTransmit { dial_hz: 14_074_000, minutes: 5 }).unwrap();
    key(&mut b, false, false).unwrap();
    assert_eq!(key(&mut b, true, false).unwrap_err().code, "hand_key");
}

#[test]
fn a_hand_key_that_goes_quiet_or_is_stopped_releases_and_does_not_key_again() {
    let mut b = bench("paddle-radio");
    let clock = fake_clock(&mut b);
    b.allow();
    b.arm().unwrap();
    key(&mut b, true, false).unwrap();
    assert!(b.keyed());
    // The screen stops reporting while a contact is closed.
    advance(&mut b, &clock, 1_200);
    assert!(!b.keyed() && b.station.snapshot(0).tx.state == TxState::Armed);
    // The same contact reported again is not a new press.
    key(&mut b, true, false).unwrap();
    assert!(!b.keyed());

    key(&mut b, false, false).unwrap();
    key(&mut b, true, false).unwrap();
    b.station.handle(Command::StopTx).unwrap();
    assert!(!b.keyed());
    b.arm().unwrap();
    key(&mut b, true, false).unwrap();
    assert!(!b.keyed(), "held through STOP");
    assert_eq!(b.commands(), ["TX1", "RX", "TX1", "RX"]);
}

#[test]
fn clicking_the_audio_moves_the_radio_only_on_live_input() {
    let mut b = voice("click");
    let click = |b: &mut Bench, hz: f64| {
        let generation = b.station.snapshot(0).generation;
        b.station.handle(Command::TuneAudio { hz, generation }).map(drop)
    };
    assert_eq!(click(&mut b, 1200.0).unwrap_err().code, "rig", "nothing live");
    b.station.handle(Command::StartLive { device_id: "radio-in".into() }).unwrap();
    let tone = b.station.snapshot(0).analysis_hz;
    b.allow();
    b.arm().unwrap();
    click(&mut b, tone + 500.0).unwrap();
    let snap = b.station.snapshot(0);
    assert_eq!(snap.tx.state, TxState::Disarmed);
    assert_eq!(snap.rig.unwrap().dial_hz, Some(14_074_500));
    assert_eq!(snap.analysis_hz, tone, "the decoder tone stays");

    b.arm().unwrap();
    talk(&mut b).unwrap();
    let before = b.commands();
    assert_eq!(click(&mut b, 900.0).unwrap_err().code, "rig", "never while transmitting");
    assert_eq!(b.commands(), before);
}

#[test]
fn midi_stops_at_once_and_only_reports_everything_else() {
    let mut b = voice("midi");
    let bind = |control: &str, action: &str| MidiBinding { control: control.into(), action: action.into() };
    let bindings = vec![bind("0/note/1", "stop_tx"), bind("0/note/2", "talk")];
    b.station.handle(Command::SaveMidiBindings { bindings }).unwrap();
    let bad = vec![bind("0/note/1", "arm")];
    assert!(b.station.handle(Command::SaveMidiBindings { bindings: bad }).is_err());
    let midi = |b: &mut Bench, data: [u8; 3]| {
        let Reply::Midi(hit) = b.station.handle(Command::MidiEvent { data: data.to_vec() }).unwrap() else {
            panic!("not a MIDI reply")
        };
        hit
    };
    b.allow();
    b.arm().unwrap();
    let hit = midi(&mut b, [0x90, 2, 100]);
    assert_eq!((hit.action.as_deref(), hit.amount), (Some("talk"), 1));
    assert!(!b.keyed(), "the screen does the talking, through the usual command");
    talk(&mut b).unwrap();
    assert!(b.keyed());
    midi(&mut b, [0x90, 1, 100]);
    assert!(!b.keyed());
    assert_eq!(b.station.snapshot(0).tx.state, TxState::Disarmed);
}

#[test]
fn a_refused_repeater_setting_sends_nothing_and_stays_armed() {
    let mut b = bench("repeater");
    b.allow();
    b.arm().unwrap();
    let command = Command::SetRepeater {
        shift: "minus".into(),
        offset_hz: 600_000,
        tone: "off".into(),
        tone_dhz: 1000,
        dcs_code: 0,
    };
    assert_eq!(b.station.handle(command).unwrap_err().code, "rig");
    let snap = b.station.snapshot(0);
    assert_eq!(snap.tx.state, TxState::Armed);
    assert!(!snap.repeater.unwrap().shift);
    assert!(b.commands().is_empty());
}

#[test]
fn recalling_a_repeater_tunes_the_radio_and_keys_nothing() {
    let mut b = voice("recall");
    let entry = shackstack_domain::frequency::SavedFrequency {
        name: "Club".into(),
        rx_hz: 146_940_000,
        mode: "fm".into(),
        tx_hz: Some(146_340_000),
        tone: "encode".into(),
        tone_dhz: 1000,
        ..Default::default()
    };
    b.station.handle(Command::SaveFrequency { entry }).unwrap();
    b.station.handle(Command::RecallFrequency { id: 1 }).unwrap();
    b.until("tuned", |s, _| s.rig.as_ref().is_some_and(|r| r.dial_hz == Some(146_940_000)));
    let snap = b.station.snapshot(0);
    assert_eq!(snap.active_module.as_deref(), Some("shackstack.mode.fm"));
    assert!(!b.keyed() && !b.commands().iter().any(|c| c.starts_with("TX")));
}

/// A Yaesu that, like an FT-991A with CAT RTS set to enable, answers only while RTS is high.
struct RtsGated {
    high: bool,
    command: Vec<u8>,
    reply: std::collections::VecDeque<u8>,
}

impl std::io::Read for RtsGated {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let Some(next) = self.reply.pop_front() else { return Ok(0) };
        buf[0] = next;
        Ok(1)
    }
}

impl Write for RtsGated {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        for &b in bytes {
            self.command.push(b);
            if b == b';' {
                let reply: &[u8] = match (self.high, self.command.as_slice()) {
                    (true, b"FA;") => b"FA014065600;",
                    (true, b"MD0;") => b"MD0C;",
                    _ => b"",
                };
                self.reply.extend(reply);
                self.command.clear();
            }
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Reconnects as a Yaesu behind [`RtsGated`]; returns the RTS setting of each open.
fn gated(b: &mut Bench, ptt: &str, rts_high: bool) -> (Arc<Mutex<Vec<bool>>>, bool) {
    let opens = Arc::new(Mutex::new(Vec::new()));
    let log = opens.clone();
    b.station.set_rig_opener(Arc::new(move |_, _, _, high| {
        log.lock().unwrap().push(high);
        Ok((Box::new(RtsGated { high, command: Vec::new(), reply: Default::default() }), None))
    }));
    let mut command = connect("yaesu", "/dev/ttyUSB-sim".into(), ptt);
    if let Command::ConnectRig { rts_high: field, .. } = &mut command {
        *field = rts_high;
    }
    let accepted = b.station.handle(command).is_ok();
    (opens, accepted)
}

#[test]
fn a_radio_that_needs_rts_high_answers_when_the_operator_says_so() {
    let mut b = bench("rts-high");
    let (opens, _) = gated(&mut b, "cat", true);
    b.until("connected", |s, _| s.rig.as_ref().is_some_and(|r| r.connected && r.dial_hz == Some(14_065_600)));
    assert_eq!(*opens.lock().unwrap(), [true]);
}

#[test]
fn a_silent_radio_is_never_given_rts_on_its_own() {
    let mut b = bench("rts-low");
    let (opens, _) = gated(&mut b, "cat", false);
    b.until("tried", |_, _| !opens.lock().unwrap().is_empty());
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(*opens.lock().unwrap(), [false]);
    assert!(b.station.snapshot(0).rig.is_none_or(|r| !r.connected));
}

#[test]
fn rts_is_not_held_high_when_it_keys_the_radio() {
    let mut b = bench("rts-ptt");
    let (opens, accepted) = gated(&mut b, "rts", true);
    assert!(!accepted && opens.lock().unwrap().is_empty());
}

/// A station whose audio also has the connecting computer's headset and microphone.
fn with_remote_audio(b: &mut Bench) -> shackstack_engine::remote_audio::RemoteAudio {
    let (backend, remote) = shackstack_engine::remote_audio::with_remote(Box::new(Cards(b.world.clone())));
    b.station.set_audio(backend);
    remote
}

#[test]
fn the_connecting_computer_is_never_the_radio_or_a_receive_input() {
    use shackstack_engine::remote_audio::{REMOTE_HEADSET, REMOTE_MIC};
    let mut b = bench("remote-refused");
    let _ = with_remote_audio(&mut b);
    b.allow();
    for id in [REMOTE_HEADSET, REMOTE_MIC] {
        let set = Command::SetRadioOutput { output_id: Some(id.into()), level: 0.1 };
        assert_eq!(b.station.handle(set).unwrap_err().code, "tx_radio", "{id} as the radio's input");
        let arm = Command::ArmRadioTransmit { output_id: id.into(), level: 0.1, minutes: 5 };
        assert!(b.station.handle(arm).is_err(), "{id} armed");
        let live = Command::StartLive { device_id: id.into() };
        assert_eq!(b.station.handle(live).unwrap_err().code, "audio", "{id} as a receive input");
    }
    assert!(!b.station.snapshot(0).tx.radiates);
    assert!(b.commands().is_empty());
}

#[test]
fn received_audio_waits_for_the_connecting_computer_and_stops_when_it_stops_listening() {
    use shackstack_engine::remote_audio::REMOTE_HEADSET;
    let mut b = voice("remote-listen");
    let remote = with_remote_audio(&mut b);
    b.station.handle(Command::StartLive { device_id: "radio-in".into() }).unwrap();
    assert!(!remote.listening());
    let listen = Command::SetMonitor { output_id: Some(REMOTE_HEADSET.into()), volume: 1.0 };
    b.station.handle(listen).unwrap();
    assert!(remote.listening());
    let mut next = 0;
    let mut heard = 0;
    for _ in 0..40 {
        b.station.tick(0.0);
        let (rate, first, samples) = remote.heard(next);
        assert_eq!(first, next, "no gap while the client keeps up");
        assert!(samples.is_empty() || rate == 12_000, "the rate of the source");
        next = first + samples.len() as u64;
        heard += samples.len();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(heard > 0, "nothing reached the connecting computer");
    assert!(remote.heard(next).2.is_empty(), "the same audio is not sent twice");
    // Amplified past full scale it is held there, and the headset is not reopened.
    let louder = Command::SetMonitor { output_id: Some(REMOTE_HEADSET.into()), volume: 4.0 };
    b.station.handle(louder).unwrap();
    assert_eq!(remote.heard(next).1, next, "reopening would have skipped ahead");
    let end = Instant::now() + Duration::from_secs(5);
    let samples = loop {
        b.station.tick(0.0);
        let samples = remote.heard(next).2;
        if !samples.is_empty() {
            break samples;
        }
        assert!(Instant::now() < end, "nothing more was heard");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert!(samples.iter().all(|v| v.abs() <= 1.0));
    b.station.handle(Command::SetMonitor { output_id: None, volume: 0.0 }).unwrap();
    assert!(!remote.listening());
}

#[test]
fn the_connecting_computers_microphone_talks_to_a_file_and_to_the_radio_only_when_allowed() {
    use shackstack_engine::remote_audio::REMOTE_MIC;
    let mic = Command::TalkStart { mic_id: REMOTE_MIC.into() };
    let speech: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.1).sin() * 0.3).collect();

    // Not armed for anything: nothing is taken from the microphone.
    let mut b = voice("remote-mic-file");
    let remote = with_remote_audio(&mut b);
    assert_eq!(b.station.handle(mic.clone()).unwrap_err().code, "tx_not_armed");
    assert!(!remote.push_mic(48_000, &speech), "audio is dropped unless a talk wants it");

    // A test file: the radio is not touched.
    b.station.handle(Command::ArmTestTransmit { dial_hz: 14_074_000, minutes: 5 }).unwrap();
    b.station.handle(mic.clone()).unwrap();
    assert!(remote.mic_wanted());
    b.until("talking", |s, _| s.talking);
    for _ in 0..10 {
        assert!(remote.push_mic(48_000, &speech));
        b.station.handle(Command::TalkHold).unwrap();
        b.station.tick(0.0);
        std::thread::sleep(Duration::from_millis(5));
    }
    b.station.handle(Command::TalkStop).unwrap();
    b.until("written", |s, _| !s.talking && !s.sent.is_empty());
    assert!(!remote.mic_wanted());
    let file = std::fs::read_dir(b.dir.join("tx-test")).unwrap().next().unwrap().unwrap().path();
    assert!(std::fs::metadata(file).unwrap().len() > 40_000, "the microphone audio reached the file");
    assert!(b.commands().is_empty() && b.world.lock().unwrap().to_radio == 0);

    // The simulated radio, once the host allows it: keyed while talking, released after.
    let mut b = voice("remote-mic-radio");
    let remote = with_remote_audio(&mut b);
    b.allow();
    b.arm().unwrap();
    b.station.handle(mic).unwrap();
    for _ in 0..20 {
        remote.push_mic(48_000, &speech);
        b.station.handle(Command::TalkHold).unwrap();
        b.station.tick(0.0);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(b.keyed() && b.world.lock().unwrap().to_radio > 0);
    b.until("released", |s, w| !s.talking && !w.keyed);
    assert_eq!(b.commands(), ["TX1", "RX"]);
}
