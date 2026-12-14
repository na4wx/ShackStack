use shackstack_domain::protocol::*;
use shackstack_engine::{Registry, Station};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn station(dir: &std::path::Path) -> Station {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let registry = Registry::new(shackstack_builtins::providers()).unwrap();
    Station::new(registry, dir.to_path_buf(), fixtures).unwrap()
}

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("shackstack-station-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// A Kenwood-style radio on a serial-over-network bridge; records what it is sent.
fn fake_radio() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("tcp://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut out = stream.try_clone().unwrap();
        for command in BufReader::new(stream).split(b';') {
            let Ok(command) = command else { return };
            log.lock().unwrap().push(String::from_utf8_lossy(&command).into_owned());
            if out.write_all(b"IF00014074000     +000000000020000000 ;").is_err() {
                return;
            }
        }
    });
    (address, seen)
}

fn connect(address: &str) -> Command {
    Command::ConnectRig {
        model: "kenwood".into(),
        address: address.into(),
        baud: 9600,
        ptt_method: String::new(),
        ptt_port: String::new(),
        rts_high: false,
    }
}

fn wait_for(station: &mut Station, what: impl Fn(&Snapshot) -> bool) -> Snapshot {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        station.tick(0.0);
        let snap = station.snapshot(0);
        if what(&snap) {
            return snap;
        }
        assert!(Instant::now() < end, "timed out; rig {:?}", snap.rig);
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn rig_readback_is_read_only_and_reports_loss() {
    let (address, seen) = fake_radio();
    let dir = temp("rig");
    let mut s = station(&dir);
    s.handle(connect(&address)).unwrap();
    let snap = wait_for(&mut s, |s| s.rig.as_ref().is_some_and(|r| r.connected));
    let rig = snap.rig.unwrap();
    assert_eq!(rig.dial_hz, Some(14_074_000));
    assert_eq!(rig.mode.as_deref(), Some("USB"));
    assert_eq!(rig.ptt, Some(false));
    std::thread::sleep(Duration::from_millis(700));
    assert!(seen.lock().unwrap().iter().all(|c| c == "IF"));

    // A rig never rewrites a recording's dial frequency.
    s.handle(Command::LoadRecording { id: "practice-receive".into() }).unwrap();
    s.tick(0.0);
    assert_eq!(s.snapshot(0).source.unwrap().dial_hz, Some(14_050_000));

    s.handle(connect("tcp://127.0.0.1:1")).unwrap();
    let snap = wait_for(&mut s, |s| s.rig.as_ref().is_some_and(|r| r.error.as_deref() != Some("connecting")));
    let rig = snap.rig.unwrap();
    assert!(!rig.connected && rig.dial_hz.is_none() && rig.error.is_some());
}

#[test]
fn profiles_persist_validate_and_release_hardware_on_switch() {
    let dir = temp("profiles");
    let mut s = station(&dir);
    let home =
        Profile { name: "Home".into(), callsign: "n0xyz".into(), grid: "FN31".into(), ..Profile::default() };
    s.handle(Command::SaveProfile { profile: home.clone() }).unwrap();
    let bad = Profile { grid: "nowhere".into(), ..home.clone() };
    assert_eq!(s.handle(Command::SaveProfile { profile: bad }).unwrap_err().code, "profile");
    s.handle(Command::LoadRecording { id: "practice-receive".into() }).unwrap();
    drop(s);

    let mut s = station(&dir);
    assert_eq!(s.snapshot(0).profile.callsign, "N0XYZ");
    s.handle(Command::LoadRecording { id: "practice-receive".into() }).unwrap();
    s.handle(Command::ActivateProfile { name: "Home".into() }).unwrap();
    assert!(s.snapshot(0).source.is_none());
    let Reply::Profiles(left) = s.handle(Command::DeleteProfile { name: "Home".into() }).unwrap() else {
        panic!()
    };
    assert!(left.is_empty() && s.snapshot(0).profile.name.is_empty());
}

#[test]
fn packet_messages_for_this_station_reach_the_inbox_and_drafts_are_never_sent() {
    let dir = temp("inbox");
    let mut s = station(&dir);
    let profile = Profile { name: "T".into(), callsign: "N0AAA".into(), ..Profile::default() };
    s.handle(Command::SaveProfile { profile }).unwrap();
    s.handle(Command::SelectModule { id: "shackstack.mode.packet1200".into() }).unwrap();
    s.handle(Command::LoadRecording { id: "packet-1200".into() }).unwrap();
    s.handle(Command::Play).unwrap();
    for _ in 0..100 {
        s.tick(0.05);
    }
    let Reply::Messages(list) = s.handle(Command::ListMessages).unwrap() else { panic!() };
    assert_eq!(list.len(), 1);
    assert_eq!((list[0].from.as_str(), list[0].body.as_str()), ("N0XYZ", "second frame"));
    assert!(list[0].replayed && list[0].state == MessageState::Received);
    // A position in a recording is not a station on the air.
    let Reply::Map(map) = s.handle(Command::Map { practice: true }).unwrap() else { panic!() };
    assert!(map.heard.is_empty());

    let draft = Command::DraftMessage { to: "n0xyz".into(), body: "hi".into(), transport: "APRS".into() };
    let Reply::Messages(list) = s.handle(draft).unwrap() else { panic!() };
    assert_eq!(list[1].state, MessageState::Draft);
    assert!(s.snapshot(0).tx.pending.is_none());
    let Reply::Messages(list) = s.handle(Command::DeleteMessage { id: list[0].id }).unwrap() else {
        panic!()
    };
    assert_eq!(list.len(), 1);
}

#[test]
fn a_kiss_tnc_feeds_frames_without_being_written_to() {
    use shackstack_mode_packet::ax25;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let frame = ax25::Frame {
            source: "N0XYZ".into(),
            destination: "APRS".into(),
            path: vec![],
            info: b"!4903.50N/07201.75W-hi".to_vec(),
        };
        let mut bytes = vec![0xC0, 0x00];
        bytes.extend(ax25::encode(&frame).unwrap());
        bytes.push(0xC0);
        stream.write_all(&bytes).unwrap();
        std::thread::sleep(Duration::from_secs(3));
    });
    let dir = temp("tnc");
    let mut s = station(&dir);
    s.handle(Command::ConnectTnc { address }).unwrap();
    let snap = wait_for(&mut s, |s| !s.events.is_empty());
    assert!(snap.tnc.unwrap().ends_with("receiving"));
    let Reply::Map(map) = s.handle(Command::Map { practice: true }).unwrap() else { panic!() };
    assert_eq!(map.heard[0].station, "N0XYZ");
}
