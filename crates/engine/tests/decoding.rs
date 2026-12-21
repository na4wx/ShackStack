//! Decoding runs beside the engine. These check what must not change because of it.

use shackstack_domain::module::{
    Exchange, ExchangeSummary, ModeProvider, ModeSession, ModuleError, ModuleManifest, Output, Prepared,
    SessionConfig, Sink, ViewKind,
};
use shackstack_domain::protocol::*;
use shackstack_engine::live::{AudioBackend, Capture, CaptureHealth};
use shackstack_engine::{Registry, Station};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long the pretend decoder takes over the block that carries the answer.
const DECODE: Duration = Duration::from_millis(600);

struct Slow;

struct SlowSession(Sink);

impl ModeSession for SlowSession {
    fn process(&mut self, samples: &[f32], start_s: f64) {
        if samples.iter().any(|&s| s > 0.9) {
            std::thread::sleep(DECODE);
            let answer = Output::Decode {
                utc: None,
                dt_s: 0.0,
                freq_hz: 1500.0,
                score: 1,
                snr_db: None,
                caller: None,
                message: "REPLY".into(),
            };
            self.0.emit(start_s, answer);
        }
    }
    fn set_analysis_frequency(&mut self, _hz: f64) {}
}

#[derive(Default)]
struct Contact {
    answered: bool,
}

impl Exchange for Contact {
    fn next_message(&self) -> Option<String> {
        Some(if self.answered { "ANSWER" } else { "CALL" }.into())
    }
    fn sent(&mut self) {}
    fn heard(&mut self, message: &str, _snr_db: Option<f32>) -> bool {
        let advanced = !self.answered && message == "REPLY";
        self.answered |= advanced;
        advanced
    }
    fn summary(&self) -> ExchangeSummary {
        ExchangeSummary::default()
    }
}

impl ModeProvider for Slow {
    fn manifest(&self) -> ModuleManifest {
        let mut m = ModuleManifest::receive(
            "shackstack.mode.slow",
            "Slow",
            "Test",
            "Takes its time.",
            ViewKind::Decodes,
        );
        m.capabilities.extend(["transmit".into(), "slotted".into(), "exchange".into()]);
        m.period_s = Some(4.0);
        m
    }
    fn create(&self, _config: SessionConfig, sink: Sink) -> Result<Box<dyn ModeSession>, ModuleError> {
        Ok(Box::new(SlowSession(sink)))
    }
    fn exchange(&self, _call: &str, _grid: &str, _partner: Option<&str>) -> Option<Box<dyn Exchange>> {
        Some(Box::<Contact>::default())
    }
    fn prepare(
        &self,
        message: &str,
        _audio_hz: f64,
        sample_rate: u32,
        _settings: &std::collections::BTreeMap<String, f64>,
    ) -> Result<Prepared, ModuleError> {
        Ok(Prepared {
            message: message.into(),
            samples: vec![0.1; sample_rate as usize / 2],
            sample_rate,
            slot_s: Some(4.0),
            start_offset_s: 0.5,
            bandwidth_hz: 50.0,
            occupied_hz: None,
        })
    }
}

#[derive(Clone, Default)]
struct Card(Arc<Mutex<Vec<f32>>>);

impl AudioBackend for Card {
    fn inputs(&self) -> Result<Vec<AudioDevice>, String> {
        Ok(Vec::new())
    }
    fn open(&self, _id: &str) -> Result<Box<dyn Capture>, String> {
        Ok(Box::new(self.clone()))
    }
}

impl Capture for Card {
    fn name(&self) -> String {
        "Card".into()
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

#[test]
fn a_repeat_is_not_sent_while_its_answer_is_still_being_decoded() {
    // 2026-01-01T12:00:00Z, the start of an even 4 s period.
    const NOON: f64 = 1_767_268_800.0;
    let dir = std::env::temp_dir().join(format!("shackstack-decoding-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let registry = Registry::new(vec![Box::new(Slow)]).unwrap();
    let mut station = Station::new(registry, dir.clone(), PathBuf::from("none")).unwrap();
    let card = Card::default();
    let time = Arc::new(Mutex::new(NOON - 1.0));
    let clock = time.clone();
    station.set_audio(Box::new(card.clone()));
    station.set_clock(Box::new(move || *clock.lock().unwrap()));
    let profile = Profile { name: "T".into(), callsign: "N0CALL".into(), ..Profile::default() };
    station.handle(Command::SaveProfile { profile }).unwrap();
    station.handle(Command::SelectModule { id: "shackstack.mode.slow".into() }).unwrap();
    station.handle(Command::StartLive { device_id: "card".into() }).unwrap();
    station.handle(Command::ArmTestTransmit { dial_hz: 14_074_000, minutes: 5 }).unwrap();
    let generation = station.snapshot(0).generation;
    let start = Command::StartExchange { partner: None, audio_hz: 1500.0, parity: 0, generation };
    station.handle(start).unwrap();

    // The answer arrives; its decode is still running when the repeat falls due.
    *time.lock().unwrap() = NOON;
    card.0.lock().unwrap().extend(std::iter::repeat_n(1.0, 1200));
    station.tick(0.1);
    for _ in 0..200 {
        *time.lock().unwrap() += 0.1;
        station.tick(0.1);
        if !station.snapshot(0).sent.is_empty() {
            break;
        }
    }
    assert_eq!(station.snapshot(0).sent.first().map(String::as_str), Some("ANSWER"));
    std::fs::remove_dir_all(dir).ok();
}
