//! Time machine, bookmarks, software receivers, IQ recording, confirmations,
//! activations and QSL cards. No audio device or network is touched.

use shackstack_domain::module::Output;
use shackstack_domain::protocol::*;
use shackstack_domain::records::{ConfirmationPreview, RecorderStatus};
use shackstack_engine::live::{AudioBackend, Capture, CaptureHealth};
use shackstack_engine::{Registry, Station};
use shackstack_sdr::{Complex32, IqFormat, IqWriter, RecordingMeta};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

type Feed = Arc<Mutex<Vec<f32>>>;

struct Fake(Feed);

impl AudioBackend for Fake {
    fn inputs(&self) -> Result<Vec<AudioDevice>, String> {
        Ok(Vec::new())
    }
    fn open(&self, _: &str) -> Result<Box<dyn Capture>, String> {
        Ok(Box::new(FakeCapture(self.0.clone())))
    }
}

struct FakeCapture(Feed);

impl Capture for FakeCapture {
    fn name(&self) -> String {
        "Rig".into()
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

/// 2026-01-01T12:00:00Z, a slot boundary.
const NOON: f64 = 1_767_268_800.0;

fn station(tag: &str) -> (Station, PathBuf, Feed, Arc<Mutex<f64>>) {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let dir = std::env::temp_dir().join(format!("shackstack-records-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let registry = Registry::new(shackstack_builtins::providers()).unwrap();
    let mut station = Station::new(registry, dir.clone(), fixtures).unwrap();
    let feed = Feed::default();
    let time = Arc::new(Mutex::new(NOON));
    let clock = time.clone();
    station.set_audio(Box::new(Fake(feed.clone())));
    station.set_clock(Box::new(move || *clock.lock().unwrap()));
    (station, dir, feed, time)
}

fn play_in(station: &mut Station, feed: &Feed, time: &Mutex<f64>, samples: &[f32]) {
    for chunk in samples.chunks(1200) {
        *time.lock().unwrap() += chunk.len() as f64 / 12_000.0;
        feed.lock().unwrap().extend_from_slice(chunk);
        station.tick(0.1);
    }
    station.settle();
}

fn recorder(station: &mut Station) -> RecorderStatus {
    match station.handle(Command::RecorderStatus).unwrap() {
        Reply::Recorder(s) => s,
        other => panic!("{other:?}"),
    }
}

fn decodes(station: &mut Station) -> usize {
    station.snapshot(0).events.iter().filter(|e| matches!(e.output, Output::Decode { .. })).count()
}

#[test]
fn time_machine_replays_the_buffer_and_keeps_capturing() {
    let (mut s, dir, feed, time) = station("machine");
    let off_air = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ft8-offair.wav");
    let off_air = shackstack_dsp::load_wav(&off_air).unwrap().samples;
    s.handle(Command::SelectModule { id: "shackstack.mode.ft8".into() }).unwrap();
    s.handle(Command::StartLive { device_id: "x".into() }).unwrap();
    play_in(&mut s, &feed, &time, &off_air);
    let live = decodes(&mut s);
    assert!(live > 10, "{live}");

    s.handle(Command::ReplayBuffer { back_s: 30, seconds: 30 }).unwrap();
    let snap = s.snapshot(0);
    let source = snap.source.unwrap();
    assert!(!source.live && source.name == "Time machine: Rig");
    assert_eq!(source.utc_origin.as_deref(), Some("2026-01-01T12:00:00.000Z"));
    assert_eq!(snap.tx.state, TxState::ReceiveOnly);
    let arm = s.handle(Command::ArmTestTransmit { dial_hz: 14_074_000, minutes: 5 });
    assert_eq!(arm.unwrap_err().code, "tx_replay");
    // The same slots decode again from the buffer.
    for _ in 0..400 {
        // Live audio arriving meanwhile is kept, not decoded.
        feed.lock().unwrap().extend_from_slice(&[0.0; 1200]);
        s.tick(0.1);
    }
    let again = decodes(&mut s);
    assert!(again >= live - 2, "{again} of {live}");
    let status = recorder(&mut s);
    assert!(status.replaying_buffer && status.buffer_s.unwrap() > 60.0, "{:?}", status.buffer_s);

    // Another part can be chosen without returning first.
    s.handle(Command::ReplayBuffer { back_s: 10, seconds: 5 }).unwrap();
    assert!((s.snapshot(0).source.unwrap().duration_s - 5.0).abs() < 0.1);
    s.handle(Command::ReturnToLive).unwrap();
    let snap = s.snapshot(0);
    assert!(snap.source.unwrap().live && !recorder(&mut s).replaying_buffer);
    assert!(snap.position_s > 60.0);
    assert_eq!(s.handle(Command::ReturnToLive).unwrap_err().code, "recording");

    // A saved part of the buffer is a recording that can be bookmarked and sought.
    let Reply::Saved { path } = s.handle(Command::SaveRecording { seconds: 20 }).unwrap() else { panic!() };
    s.handle(Command::OpenFile { path: path.clone() }).unwrap();
    s.handle(Command::Seek { seconds: 7.0 }).unwrap();
    s.handle(Command::AddBookmark { label: "CQ here".into() }).unwrap();
    s.handle(Command::Seek { seconds: 0.0 }).unwrap();
    let marks = recorder(&mut s).bookmarks;
    assert_eq!((marks.len(), marks[0].label.as_str()), (1, "CQ here"));
    assert!((marks[0].seconds - 7.0).abs() < 0.01);
    s.handle(Command::SeekBookmark { index: 0 }).unwrap();
    assert!((s.snapshot(0).position_s - 7.0).abs() < 0.01);
    assert!(std::fs::read_to_string(format!("{path}.sigmf-meta")).unwrap().contains("CQ here"));
    s.handle(Command::DeleteBookmark { index: 0 }).unwrap();
    assert!(recorder(&mut s).bookmarks.is_empty());

    // Bundled examples are left as they are.
    s.handle(Command::LoadRecording { id: "ft8-offair".into() }).unwrap();
    assert!(!recorder(&mut s).can_bookmark);
    assert_eq!(s.handle(Command::AddBookmark { label: "x".into() }).unwrap_err().code, "recording");
    std::fs::remove_dir_all(dir).ok();
}

/// A carrier 1 kHz above a point 20 kHz up from the centre, and nothing else.
fn iq_file(dir: &std::path::Path) -> PathBuf {
    let rate = 96_000.0;
    std::fs::create_dir_all(dir).unwrap();
    let base = dir.join("tone");
    let meta = RecordingMeta { sample_rate: rate, center_hz: Some(14_100_000.0), ..RecordingMeta::default() };
    let mut writer = IqWriter::create(&base, IqFormat::Ci16, &meta).unwrap();
    let samples: Vec<Complex32> = (0..96_000 * 30)
        .map(|i| {
            let phase = std::f64::consts::TAU * 21_000.0 * f64::from(i) / rate;
            Complex32::new(phase.cos() as f32, phase.sin() as f32) * 0.5
        })
        .collect();
    writer.write(&samples).unwrap();
    writer.finish().unwrap()
}

fn run_for(s: &mut Station, millis: u64) {
    for _ in 0..millis / 100 {
        std::thread::sleep(std::time::Duration::from_millis(100));
        s.tick(0.1);
    }
}

fn sdr(s: &mut Station) -> SdrStatus {
    match s.handle(Command::SdrStatus).unwrap() {
        Reply::Sdr(Some(status)) => status,
        other => panic!("{other:?}"),
    }
}

/// How loud the last half second of the decoder's audio is.
fn loudness(s: &mut Station) -> f32 {
    let Reply::Saved { path } = s.handle(Command::SaveRecording { seconds: 1 }).unwrap() else { panic!() };
    let samples = shackstack_dsp::load_wav(std::path::Path::new(&path)).unwrap().samples;
    std::fs::remove_file(&path).unwrap();
    let tail = &samples[samples.len().saturating_sub(3_000)..];
    (tail.iter().map(|v| v * v).sum::<f32>() / tail.len() as f32).sqrt()
}

#[test]
fn receivers_are_chosen_and_iq_is_recorded_and_bookmarked() {
    let (mut s, dir, _, _) = station("iq");
    let path = iq_file(&dir.join("made"));
    s.handle(Command::OpenIq { path: path.display().to_string() }).unwrap();
    run_for(&mut s, 1500);
    assert!(loudness(&mut s) < 0.01, "the first receiver hears nothing at the centre");

    s.handle(Command::AddSdrReceiver { offset_hz: 20_000.0, demod: "usb".into() }).unwrap();
    let status = sdr(&mut s);
    assert_eq!((status.receivers.len(), status.selected), (2, status.receivers[0].id));
    let second = status.receivers[1].id;
    let generation = s.snapshot(0).generation;
    s.handle(Command::SelectSdrReceiver { id: second }).unwrap();
    assert!(s.snapshot(0).generation > generation, "the decoder restarts");
    assert_eq!(s.snapshot(0).source.unwrap().dial_hz, Some(14_120_000));
    run_for(&mut s, 2000);
    assert!(loudness(&mut s) > 0.2, "the second receiver hears the carrier");
    let status = sdr(&mut s);
    assert!(status.receivers[1].level_dbfs.unwrap() > -10.0);
    assert!(status.receivers[0].level_dbfs.unwrap() < -40.0 && status.load.is_some());
    assert_eq!(s.handle(Command::RemoveSdrReceiver { id: second }).unwrap_err().code, "sdr");
    s.handle(Command::RemoveSdrReceiver { id: status.receivers[0].id }).unwrap();
    assert_eq!(sdr(&mut s).receivers.len(), 1);

    // Record what the source delivers, with a bookmark part way.
    let formats = recorder(&mut s).iq_formats;
    assert_eq!((formats[0].id.as_str(), formats[0].bytes_per_second), ("ci16", 384_000.0));
    s.handle(Command::StartIqRecording { format: "cu8".into(), max_seconds: 60 }).unwrap();
    run_for(&mut s, 700);
    s.handle(Command::AddBookmark { label: "carrier".into() }).unwrap();
    run_for(&mut s, 500);
    let state = recorder(&mut s).iq.unwrap();
    assert!(state.seconds > 0.8 && state.bytes == (state.seconds * 96_000.0 * 2.0).round());
    let Reply::Saved { path: made } = s.handle(Command::StopIqRecording).unwrap() else { panic!() };
    assert_eq!(recorder(&mut s).iq_files, std::slice::from_ref(&made));

    s.handle(Command::OpenIq { path: made }).unwrap();
    let marks = recorder(&mut s).bookmarks;
    assert_eq!(marks[0].label, "carrier");
    assert!(marks[0].seconds > 0.3 && marks[0].seconds < state.seconds);
    // Run past the end, then go back to the bookmark: it plays again.
    run_for(&mut s, 2500);
    assert!(s.snapshot(0).source.unwrap().fault.is_some());
    s.handle(Command::SeekBookmark { index: 0 }).unwrap();
    let snap = s.snapshot(0);
    assert!(snap.playing && snap.source.unwrap().fault.is_none());
    run_for(&mut s, 200);
    assert!(s.snapshot(0).position_s > 0.0);
    let generation = s.snapshot(0).generation;
    let send = s.handle(Command::RequestTransmit { generation });
    assert_eq!(send.unwrap_err().code, "tx_replay");

    // A recording stops by itself at its chosen length.
    s.handle(Command::SeekBookmark { index: 0 }).unwrap();
    s.handle(Command::OpenIq { path: path.display().to_string() }).unwrap();
    s.handle(Command::StartIqRecording { format: "ci16".into(), max_seconds: 1 }).unwrap();
    run_for(&mut s, 1500);
    assert!(recorder(&mut s).iq.is_none());
    assert_eq!(s.snapshot(0).notice.as_deref(), Some("IQ recording finished."));

    // Pause holds the replay, and the timeline moves it both ways.
    s.handle(Command::OpenIq { path: path.display().to_string() }).unwrap();
    assert_eq!(s.snapshot(0).source.unwrap().duration_s, 30.0);
    run_for(&mut s, 500);
    s.handle(Command::Pause).unwrap();
    let held = s.snapshot(0).position_s;
    run_for(&mut s, 300);
    assert!(held > 0.2 && s.snapshot(0).position_s == held && !s.snapshot(0).playing);
    s.handle(Command::Seek { seconds: 20.0 }).unwrap();
    assert_eq!(s.snapshot(0).position_s, 20.0);
    s.handle(Command::Play).unwrap();
    run_for(&mut s, 500);
    let at = s.snapshot(0).position_s;
    assert!(at > 20.3 && at < 20.7, "{at}");
    s.handle(Command::Seek { seconds: 29.8 }).unwrap();
    run_for(&mut s, 500);
    assert!(!s.snapshot(0).playing);
    s.handle(Command::Play).unwrap();
    assert_eq!(s.snapshot(0).position_s, 0.0, "from the end it starts again");
    std::fs::remove_dir_all(dir).ok();
}

fn contact(call: &str, start: &str) -> NewContact {
    NewContact {
        call: call.into(),
        start_utc: start.into(),
        band: "20m".into(),
        freq_hz: 14_050_000,
        mode: "CW".into(),
        rst_sent: "599".into(),
        rst_rcvd: "599".into(),
        grid: String::new(),
        notes: String::new(),
    }
}

fn preview(s: &mut Station) -> ConfirmationPreview {
    match s.handle(Command::ConfirmationStatus { practice: true }).unwrap() {
        Reply::Confirmations(p) => p,
        other => panic!("{other:?}"),
    }
}

#[test]
fn confirmations_cards_and_summit_activations() {
    let (mut s, dir, _, _) = station("log");
    let profile = Profile { name: "a".into(), callsign: "N0CALL".into(), ..Profile::default() };
    s.handle(Command::SaveProfile { profile }).unwrap();
    s.handle(Command::ActivateProfile { name: "a".into() }).unwrap();
    s.handle(Command::SetActivation { programme: "sota".into(), reference: "w7w/lc-001".into() }).unwrap();
    let mut ids = Vec::new();
    for (i, call) in ["N0AAA", "N0BBB", "N0CCC", "N0DDD"].iter().enumerate() {
        let entry = contact(call, &format!("2026-01-01T12:0{i}"));
        let saved = s.handle(Command::SaveContact { contact: entry, practice: true }).unwrap();
        let Reply::Contact(saved) = saved else { panic!() };
        ids.push(saved.id);
        let status = s.handle(Command::ActivationStatus { practice: true }).unwrap();
        let Reply::Text(status) = status else { panic!() };
        let expected = if i < 3 { format!("{} of 4 stations", i + 1) } else { "qualified".into() };
        assert!(status.contains(&expected), "{status}");
    }
    let Reply::Awards(awards) = s.handle(Command::Awards { practice: true }).unwrap() else { panic!() };
    let summit = awards.iter().find(|a| a.name == "SOTA W7W/LC-001 on 2026-01-01").unwrap();
    assert_eq!((summit.worked, summit.target), (4, 4));

    let report = "x <EOH> <CALL:5>N0AAA <BAND:3>20M <MODE:2>CW <QSO_DATE:8>20260101 <TIME_ON:4>1201 \
                  <QSL_RCVD:1>Y <EOR> <CALL:5>N0ZZZ <BAND:3>20M <MODE:2>CW <QSO_DATE:8>20260101 \
                  <TIME_ON:4>1201 <QSL_RCVD:1>Y <EOR>";
    assert!(s.handle(Command::PreviewConfirmations { source: "lotw".into(), text: "no".into() }).is_err());
    s.handle(Command::PreviewConfirmations { source: "lotw".into(), text: report.into() }).unwrap();
    let p = preview(&mut s);
    assert_eq!((p.matched.len(), p.unmatched.len(), p.matched[0].call.as_str()), (1, 1, "N0AAA"));
    let done = s.handle(Command::ApplyConfirmations { practice: true }).unwrap();
    assert!(matches!(done, Reply::Text(t) if t == "Marked 1 contacts."));
    assert!(preview(&mut s).source.is_empty());
    let Reply::Contacts(list) =
        s.handle(Command::ListContacts { query: "N0AAA".into(), practice: true }).unwrap()
    else {
        panic!()
    };
    assert_eq!(list[0].extra["LOTW_QSL_RCVD"], "Y");

    let cards = s.handle(Command::ExportQslCards { ids, message: "73 <b>".into(), practice: true });
    let Reply::Export { path, text } = cards.unwrap() else { panic!() };
    assert_eq!(text.matches("<svg").count(), 4);
    assert!(text.contains("From W7W/LC-001") && text.contains("73 &lt;b&gt;") && !text.contains("<b>"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), text);

    // Files go on Winlink drafts only, and names cannot leave the folder.
    let draft = |s: &mut Station, transport: &str| {
        let reply = s.handle(Command::DraftMessage {
            to: "N0AAA".into(),
            body: "Report".into(),
            transport: transport.into(),
        });
        let Ok(Reply::Messages(list)) = reply else { panic!() };
        list.last().unwrap().id
    };
    let aprs = draft(&mut s, "APRS");
    let mail = draft(&mut s, "Winlink");
    let attach =
        |id, name: &str| Command::AttachFile { message_id: id, name: name.into(), data: "aGVsbG8=".into() };
    assert_eq!(s.handle(attach(aprs, "a.txt")).unwrap_err().code, "attachment");
    let Reply::Attachments(files) = s.handle(attach(mail, "../../x.txt")).unwrap() else { panic!() };
    assert_eq!((files.len(), files[0].name.as_str(), files[0].bytes), (1, "x.txt", 5));
    assert!(PathBuf::from(&files[0].path).starts_with(dir.join("attachments")));
    let remove = |name: &str| Command::RemoveAttachment { message_id: mail, name: name.into() };
    assert!(s.handle(remove("../x.txt")).is_err());
    let Reply::Attachments(files) = s.handle(remove("x.txt")).unwrap() else { panic!() };
    assert!(files.is_empty());
    std::fs::remove_dir_all(dir).ok();
}
