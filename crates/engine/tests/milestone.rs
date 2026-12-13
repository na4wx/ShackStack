use shackstack_domain::module::*;
use shackstack_domain::protocol::*;
use shackstack_engine::{Registry, RegistryError, Station};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn station_with(extra: Vec<Box<dyn ModeProvider>>, tag: &str) -> Station {
    let mut providers = shackstack_builtins::providers();
    providers.extend(extra);
    let dir = std::env::temp_dir().join(format!("shackstack-engine-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Station::new(Registry::new(providers).unwrap(), dir, fixture()).unwrap()
}

fn run(station: &mut Station, seconds: f64) {
    for _ in 0..(seconds / 0.05).round() as usize {
        station.tick(0.05);
    }
}

fn transcript(station: &mut Station) -> String {
    station
        .snapshot(0)
        .events
        .iter()
        .filter_map(|e| match &e.output {
            Output::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

fn select(station: &mut Station, id: &str) {
    station.handle(Command::SelectModule { id: id.into() }).unwrap();
}

#[test]
fn cw_decodes_the_fixture_from_samples() {
    let mut s = station_with(vec![], "cw");
    s.handle(Command::LoadRecording { id: "practice-receive".into() }).unwrap();
    select(&mut s, "shackstack.mode.cw");
    s.handle(Command::Play).unwrap();
    run(&mut s, 60.0);
    assert!(!s.snapshot(0).playing);
    assert_eq!(transcript(&mut s), "CQ CQ DE N0CALL N0CALL K");
}

#[test]
fn cw_at_an_empty_frequency_decodes_nothing() {
    let mut s = station_with(vec![], "cw-empty");
    s.handle(Command::LoadRecording { id: "practice-receive".into() }).unwrap();
    select(&mut s, "shackstack.mode.cw");
    let generation = s.snapshot(0).generation;
    s.handle(Command::SelectAudioFrequency { hz: 2400.0, generation }).unwrap();
    s.handle(Command::Play).unwrap();
    run(&mut s, 60.0);
    assert_eq!(transcript(&mut s), "");
}

#[test]
fn inspector_measures_the_known_tones() {
    let mut s = station_with(vec![], "inspect");
    s.handle(Command::LoadRecording { id: "practice-receive".into() }).unwrap();
    for (at, hz) in [(1.0, 700.0), (5.0, 1500.0)] {
        s.handle(Command::Seek { seconds: at }).unwrap();
        let generation = s.snapshot(0).generation;
        s.handle(Command::SelectAudioFrequency { hz, generation }).unwrap();
        s.handle(Command::Play).unwrap();
        run(&mut s, 1.0);
        let fields = s.snapshot(0).measurements;
        let peak = fields.iter().find(|f| f.label == "Peak frequency").unwrap();
        let value: f64 = peak.value.trim_end_matches(" Hz").parse().unwrap();
        assert!((value - hz).abs() < 6.0, "{value} vs {hz}");
        // Selecting a tone never rewrites the recorded dial frequency.
        assert_eq!(s.snapshot(0).source.unwrap().dial_hz, Some(14_050_000));
    }
}

#[test]
fn spectrum_frames_are_bounded_and_self_describing() {
    let mut s = station_with(vec![], "frames");
    s.handle(Command::LoadRecording { id: "practice-receive".into() }).unwrap();
    s.handle(Command::Play).unwrap();
    run(&mut s, 20.0);
    let frame = s.spectrum_frame(0);
    let word = |i: usize| u32::from_le_bytes(frame[i * 4..i * 4 + 4].try_into().unwrap()) as usize;
    assert_eq!(word(1), 1024);
    assert!(word(2) <= 240);
    assert_eq!(frame.len(), 16 + word(1) * word(2) * 4);
}

/// MOD-01
#[test]
fn a_third_module_registers_and_disabling_it_leaves_the_receiver_running() {
    let mut s = station_with(vec![Box::new(shackstack_mode_example_level::LevelProvider)], "third");
    s.handle(Command::LoadRecording { id: "practice-receive".into() }).unwrap();
    select(&mut s, "example.analysis.level");
    s.handle(Command::Play).unwrap();
    run(&mut s, 1.0);
    assert_eq!(s.snapshot(0).measurements[0].label, "RMS");

    s.handle(Command::SetModuleEnabled { id: "example.analysis.level".into(), enabled: false }).unwrap();
    let before = s.snapshot(0).position_s;
    run(&mut s, 1.0);
    let after = s.snapshot(0);
    assert!(after.position_s > before + 0.9 && after.playing);
    assert!(after.active_module.is_none() && after.measurements.is_empty());
    let denied = s.handle(Command::SelectModule { id: "example.analysis.level".into() });
    assert_eq!(denied.unwrap_err().code, "module_disabled");
    select(&mut s, "shackstack.mode.cw");
}

/// Keeps every sink so a test can deliver results late; optionally crashes.
struct Hostile {
    sinks: Arc<Mutex<Vec<Sink>>>,
    fail_start: bool,
}

struct HostileSession;

impl ModeSession for HostileSession {
    fn process(&mut self, _: &[f32], _: f64) {
        panic!("deliberate test panic");
    }
    fn set_analysis_frequency(&mut self, _: f64) {}
}

impl ModeProvider for Hostile {
    fn manifest(&self) -> ModuleManifest {
        let id = if self.fail_start { "test.hostile.nostart" } else { "test.hostile.crash" };
        ModuleManifest::receive(id, id, "Test", "Test", ViewKind::Transcript)
    }
    fn create(&self, _: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        if self.fail_start {
            return Err(ModuleError("cannot start".into()));
        }
        self.sinks.lock().unwrap().push(sink);
        Ok(Box::new(HostileSession))
    }
}

/// MOD-02 (and the crash part of MOD-03)
#[test]
fn switching_discards_late_results_and_survives_failures() {
    let sinks = Arc::new(Mutex::new(Vec::new()));
    let mut s = station_with(
        vec![
            Box::new(Hostile { sinks: sinks.clone(), fail_start: false }),
            Box::new(Hostile { sinks: sinks.clone(), fail_start: true }),
        ],
        "switch",
    );
    s.handle(Command::SaveDraft { key: "notes.shackstack.mode.cw".into(), value: "keep me".into() }).unwrap();
    for i in 0..100 {
        select(&mut s, "test.hostile.crash");
        select(
            &mut s,
            if i % 2 == 0 { "shackstack.mode.cw" } else { "shackstack.analysis.signal-inspector" },
        );
        for sink in sinks.lock().unwrap().iter() {
            sink.emit(0.0, Output::Text { text: "STALE".into() });
        }
        let err = s.handle(Command::SelectModule { id: "test.hostile.nostart".into() }).unwrap_err();
        assert_eq!(err.code, "module_failed");
        let snap = s.snapshot(0);
        assert!(snap.events.is_empty(), "stale output leaked");
        assert_ne!(snap.active_module.as_deref(), Some("test.hostile.nostart"));
        assert!(snap.active_module.is_some());
    }
    match s.handle(Command::LoadDraft { key: "notes.shackstack.mode.cw".into() }).unwrap() {
        Reply::Draft(d) => assert_eq!(d.as_deref(), Some("keep me")),
        other => panic!("{other:?}"),
    }

    s.handle(Command::LoadRecording { id: "practice-receive".into() }).unwrap();
    select(&mut s, "test.hostile.crash");
    s.handle(Command::Play).unwrap();
    run(&mut s, 1.0);
    let snap = s.snapshot(0);
    assert!(snap.playing && snap.position_s > 0.9, "receiver stopped with the module");
    let status = snap.modules.iter().find(|m| m.manifest.id == "test.hostile.crash").unwrap();
    assert!(!status.enabled && status.fault.is_some());
}

#[test]
fn registry_rejects_bad_sets() {
    struct P(ModuleManifest);
    impl ModeProvider for P {
        fn manifest(&self) -> ModuleManifest {
            self.0.clone()
        }
        fn create(&self, _: SessionConfig, _: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
            Err(ModuleError("unused".into()))
        }
    }
    let m = |id: &str| ModuleManifest::receive(id, id, "t", "t", ViewKind::Transcript);
    let build = |ms: Vec<ModuleManifest>| {
        Registry::new(ms.into_iter().map(|m| Box::new(P(m)) as Box<dyn ModeProvider>).collect()).map(|_| ())
    };
    assert!(matches!(build(vec![m("a.b.c"), m("a.b.c")]), Err(RegistryError::DuplicateId(_))));
    assert!(matches!(build(vec![m("bad")]), Err(RegistryError::InvalidId(_))));
    let mut old = m("a.b.c");
    old.host_api = "^9".into();
    assert!(matches!(build(vec![old]), Err(RegistryError::IncompatibleHost { .. })));
    let mut a = m("a.b.a");
    a.dependencies = vec!["a.b.z".into()];
    assert!(matches!(build(vec![a.clone()]), Err(RegistryError::UnmetDependency { .. })));
    let mut z = m("a.b.z");
    z.dependencies = vec!["a.b.a".into()];
    assert!(matches!(build(vec![a, z]), Err(RegistryError::Cycle(_))));
}

/// TX-01 at the station: replay requests are refused with a reason.
#[test]
fn replay_cannot_transmit() {
    let mut s = station_with(vec![], "tx");
    select(&mut s, "shackstack.mode.ft8");
    s.handle(Command::LoadRecording { id: "practice-receive".into() }).unwrap();
    let generation = s.snapshot(0).generation;
    assert_eq!(s.handle(Command::RequestTransmit { generation }).unwrap_err().code, "tx_replay");
    let arm = Command::ArmTestTransmit { dial_hz: 14_074_000, minutes: 5 };
    assert_eq!(s.handle(arm).unwrap_err().code, "tx_replay");
}

fn decodes(station: &mut Station) -> Vec<(Option<String>, String)> {
    station
        .snapshot(0)
        .events
        .into_iter()
        .filter_map(|e| match e.output {
            Output::Decode { utc, message, .. } => Some((utc, message)),
            _ => None,
        })
        .collect()
}

#[test]
fn ft8_decodes_each_slot_of_the_replay() {
    let mut s = station_with(vec![], "ft8");
    s.handle(Command::LoadRecording { id: "ft8-offair".into() }).unwrap();
    select(&mut s, "shackstack.mode.ft8");
    s.handle(Command::Play).unwrap();
    run(&mut s, 14.0);
    assert!(decodes(&mut s).is_empty(), "nothing before the slot ends");
    run(&mut s, 2.0);
    let first = decodes(&mut s).len();
    assert!(first >= 15);
    run(&mut s, 20.0);
    let all = decodes(&mut s);
    assert!(all.len() >= first + 10);
    assert_eq!(all[0].0.as_deref(), Some("110615"));
    assert_eq!(all.last().unwrap().0.as_deref(), Some("110630"));

    // Entering a slot late yields nothing for it, but the next slot still decodes.
    s.handle(Command::Seek { seconds: 5.0 }).unwrap();
    s.handle(Command::Play).unwrap();
    run(&mut s, 40.0);
    let after = decodes(&mut s);
    assert!(!after.is_empty() && after.iter().all(|d| d.0.as_deref() == Some("110630")), "{after:?}");
}
