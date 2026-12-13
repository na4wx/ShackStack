//! The hand key's sidetone goes to the headset the operator chose.

mod common;

use common::Sim;
use shackstack_domain::protocol::*;
use shackstack_engine::live::{AudioBackend, Capture, Playback};
use std::sync::{Arc, Mutex};

type Heard = Arc<Mutex<Vec<f32>>>;

/// One output, `phones`; no inputs.
struct Headset(Heard);

struct Phones(Heard);

impl AudioBackend for Headset {
    fn inputs(&self) -> Result<Vec<AudioDevice>, String> {
        Ok(vec![])
    }
    fn open(&self, _: &str) -> Result<Box<dyn Capture>, String> {
        Err("no input".into())
    }
    fn open_output(&self, id: &str) -> Result<Box<dyn Playback>, String> {
        assert_eq!(id, "phones");
        Ok(Box::new(Phones(self.0.clone())))
    }
}

impl Playback for Phones {
    fn name(&self) -> String {
        "phones".into()
    }
    fn play(&mut self, _: &[f32], _: u32) -> Result<(), String> {
        unreachable!("the sidetone streams")
    }
    fn feed(&mut self, samples: &[f32], rate: u32) -> Result<(), String> {
        assert_eq!(rate, 12_000);
        self.0.lock().unwrap().extend_from_slice(samples);
        Ok(())
    }
    fn stop(&mut self) {}
    fn failure(&self) -> Option<String> {
        None
    }
}

fn key(s: &mut Sim, down: bool) {
    let generation = s.generation();
    let key = "straight".into();
    s.run(Command::HandKey { dit: down, dah: false, key, wpm: 20.0, tone_hz: 700.0, generation });
}

fn elapse(s: &mut Sim, seconds: f64) {
    for _ in 0..(seconds / 0.05) as usize {
        *s.time.lock().unwrap() += 0.05;
        s.station.tick(0.05);
    }
}

#[test]
fn the_hand_key_is_heard_in_the_headset_and_stop_silences_it() {
    let mut s = Sim::new("sidetone");
    let heard = Heard::default();
    s.station.set_audio(Box::new(Headset(heard.clone())));
    s.run(Command::SelectModule { id: "shackstack.mode.cw".into() });
    s.run(Command::SetMonitor { output_id: Some("phones".into()), volume: 0.5 });
    s.run(Command::ArmTestTransmit { dial_hz: 14_050_000, minutes: 5 });

    key(&mut s, true);
    elapse(&mut s, 0.4);
    key(&mut s, false);
    let tone = std::mem::take(&mut *heard.lock().unwrap());
    let peak = tone.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(tone.len() > 4_000 && (0.35..=0.41).contains(&peak), "{} {peak}", tone.len());

    // Held again, then STOP: nothing more reaches the headset.
    key(&mut s, true);
    elapse(&mut s, 0.2);
    s.run(Command::StopTx);
    heard.lock().unwrap().clear();
    key(&mut s, true);
    elapse(&mut s, 0.4);
    assert!(heard.lock().unwrap().is_empty());
    std::fs::remove_dir_all(&s.dir).unwrap();
}
