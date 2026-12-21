use shackstack_domain::module::Output;
use shackstack_domain::protocol::*;
use shackstack_engine::live::{AudioBackend, Capture, CaptureHealth};
use shackstack_engine::{Registry, Station};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Feed {
    pending: Vec<f32>,
    dropped: u64,
    error: Option<String>,
}

struct Fake(Arc<Mutex<Feed>>);

impl AudioBackend for Fake {
    fn inputs(&self) -> Result<Vec<AudioDevice>, String> {
        Ok(vec![AudioDevice { id: "fake:rig".into(), name: "Rig".into(), ambiguous: false }])
    }
    fn open(&self, id: &str) -> Result<Box<dyn Capture>, String> {
        if id != "fake:rig" {
            return Err("not connected".into());
        }
        Ok(Box::new(FakeCapture(self.0.clone())))
    }
}

struct FakeCapture(Arc<Mutex<Feed>>);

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
        let mut feed = self.0.lock().unwrap();
        out.append(&mut feed.pending);
        CaptureHealth { dropped: feed.dropped, error: feed.error.clone() }
    }
}

struct Rig {
    station: Station,
    feed: Arc<Mutex<Feed>>,
    time: Arc<Mutex<f64>>,
}

fn rig(tag: &str, start_utc: f64) -> Rig {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let dir = std::env::temp_dir().join(format!("shackstack-live-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let registry = Registry::new(shackstack_builtins::providers()).unwrap();
    let mut station = Station::new(registry, dir, fixtures).unwrap();
    let feed = Arc::new(Mutex::new(Feed::default()));
    let time = Arc::new(Mutex::new(start_utc));
    let clock = time.clone();
    station.set_audio(Box::new(Fake(feed.clone())));
    station.set_clock(Box::new(move || *clock.lock().unwrap()));
    Rig { station, feed, time }
}

impl Rig {
    /// Delivers audio in 100 ms pieces with the clock advancing in step.
    fn play_in(&mut self, samples: &[f32]) {
        for chunk in samples.chunks(1200) {
            *self.time.lock().unwrap() += chunk.len() as f64 / 12_000.0;
            self.feed.lock().unwrap().pending.extend_from_slice(chunk);
            self.station.tick(0.1);
        }
        self.station.settle();
    }
    fn messages(&mut self) -> Vec<(Option<String>, String)> {
        self.station
            .snapshot(0)
            .events
            .into_iter()
            .filter_map(|e| match e.output {
                Output::Decode { utc, message, .. } => Some((utc, message)),
                _ => None,
            })
            .collect()
    }
}

fn off_air() -> Vec<f32> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ft8-offair.wav");
    shackstack_dsp::load_wav(&path).unwrap().samples
}

/// 2026-01-01T12:00:00Z, a slot boundary.
const NOON: f64 = 1_767_268_800.0;

#[test]
fn live_ft8_slots_are_aligned_to_the_clock_and_can_be_saved() {
    let mut r = rig("ft8", NOON - 5.0);
    r.station.handle(Command::SelectModule { id: "shackstack.mode.ft8".into() }).unwrap();
    r.station.handle(Command::StartLive { device_id: "fake:rig".into() }).unwrap();
    assert_eq!(r.station.handle(Command::Pause).unwrap_err().code, "live_source");
    r.play_in(&vec![0.0; 5 * 12_000]);
    r.play_in(&off_air());
    let messages = r.messages();
    assert!(messages.len() >= 25, "{}", messages.len());
    assert_eq!(messages[0].0.as_deref(), Some("120000"));
    assert_eq!(messages.last().unwrap().0.as_deref(), Some("120015"));

    let Reply::Saved { path } = r.station.handle(Command::SaveRecording { seconds: 30 }).unwrap() else {
        panic!("not saved")
    };
    let saved = shackstack_dsp::load_wav(std::path::Path::new(&path)).unwrap();
    assert_eq!(saved.samples.len(), 30 * 12_000);
    let id = r.station.snapshot(0).recordings.into_iter().find(|x| x.id.starts_with("saved:")).unwrap().id;
    r.station.handle(Command::LoadRecording { id }).unwrap();
    let source = r.station.snapshot(0).source.unwrap();
    assert!(!source.live);
    assert_eq!(source.utc_origin.as_deref(), Some("2026-01-01T12:00:00.000Z"));
    let traversal = Command::LoadRecording { id: "saved:../../x".into() };
    assert_eq!(r.station.handle(traversal).unwrap_err().code, "unknown_recording");
}

#[test]
fn a_dropout_discards_the_damaged_slot_and_loss_of_device_is_reported() {
    let mut r = rig("gap", NOON);
    r.station.handle(Command::SelectModule { id: "shackstack.mode.ft8".into() }).unwrap();
    r.station.handle(Command::StartLive { device_id: "fake:rig".into() }).unwrap();
    let audio = off_air();
    r.play_in(&audio[..5 * 12_000]);
    r.feed.lock().unwrap().dropped = 512;
    r.play_in(&audio[5 * 12_000..]);
    let messages = r.messages();
    assert!(!messages.is_empty() && messages.iter().all(|m| m.0.as_deref() == Some("120015")));
    assert_eq!(r.station.snapshot(0).source.unwrap().dropped_samples, 512);

    r.feed.lock().unwrap().error = Some("unplugged".into());
    r.station.tick(0.1);
    let snap = r.station.snapshot(0);
    assert!(!snap.playing && snap.source.unwrap().fault.unwrap().contains("unplugged"));
    let other = Command::StartLive { device_id: "fake:laptop".into() };
    assert_eq!(r.station.handle(other).unwrap_err().code, "audio");
}

#[test]
fn live_buffer_is_bounded_and_transmit_stays_unavailable() {
    let mut r = rig("long", NOON);
    r.station.handle(Command::StartLive { device_id: "fake:rig".into() }).unwrap();
    for _ in 0..30 {
        r.play_in(&vec![0.0; 10 * 12_000]);
    }
    let Reply::Saved { path } = r.station.handle(Command::SaveRecording { seconds: 9999 }).unwrap() else {
        panic!("not saved")
    };
    assert!(shackstack_dsp::load_wav(std::path::Path::new(&path)).unwrap().samples.len() <= 121 * 12_000);
    let generation = r.station.snapshot(0).generation;
    let err = r.station.handle(Command::RequestTransmit { generation }).unwrap_err();
    assert_eq!(err.code, "tx_unavailable");
}

#[test]
fn a_sound_card_that_drops_out_is_reopened_and_receive_resumes() {
    let mut r = rig("reopen", NOON);
    r.station.handle(Command::SelectModule { id: "shackstack.mode.ft8".into() }).unwrap();
    r.station.handle(Command::StartLive { device_id: "fake:rig".into() }).unwrap();
    r.play_in(&vec![0.0; 12_000]);

    r.feed.lock().unwrap().error = Some("Device disconnected".into());
    r.station.tick(0.1);
    let snap = r.station.snapshot(0);
    let fault = snap.source.unwrap().fault.unwrap();
    assert!(!snap.playing && fault.contains("Device disconnected") && fault.contains("again"), "{fault}");

    // The card comes back: the next try, two seconds on, picks the same device up.
    r.feed.lock().unwrap().error = None;
    r.play_in(&vec![0.0; 3 * 12_000]);
    let snap = r.station.snapshot(0);
    assert!(snap.playing && snap.source.unwrap().fault.is_none());
}
