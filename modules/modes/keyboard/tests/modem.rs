//! The RTTY receive fixture comes from a separate Python generator. The other
//! cases are this crate's modulator into its own demodulator (self-consistency).

use shackstack_domain::module::*;
use shackstack_mode_keyboard::{psk, rtty, KeyboardProvider, Variant};
use std::path::Path;
use std::sync::mpsc::sync_channel;

fn decode(variant: Variant, hz: f64, rate: u32, audio: &[f32]) -> String {
    let (tx, rx) = sync_channel(4096);
    let config = SessionConfig::new(rate, hz);
    let mut session = KeyboardProvider(variant).create(config, Sink::new(1, tx)).unwrap();
    for (i, chunk) in audio.chunks(240).enumerate() {
        session.process(chunk, (i * 240) as f64 / f64::from(rate));
    }
    rx.try_iter()
        .filter_map(|t| match t.output {
            Output::Text { text } => Some(text),
            _ => None,
        })
        .collect()
}

fn noisy(mut audio: Vec<f32>, amount: f32) -> Vec<f32> {
    let mut state = 11u32;
    let mut lead = vec![0.0f32; 3000];
    lead.append(&mut audio);
    lead.extend([0.0; 3000]);
    for s in &mut lead {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *s += ((state >> 16) as f32 / 65_536.0 - 0.5) * amount;
    }
    lead
}

#[test]
fn rtty_decodes_the_independent_fixture() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/rtty-2125.wav");
    let audio = shackstack_dsp::load_wav(&path).unwrap();
    let text = decode(Variant::Rtty45, 2125.0, audio.sample_rate, &audio.samples);
    assert!(text.contains("RYRYRY TEST DE NXZ RYRY"), "{text:?}");
}

#[test]
fn rtty_figures_and_letters_round_trip() {
    let text = "CQ DE N0XYZ 599 599 (QTH: 10-12) K";
    let audio = noisy(rtty::synthesize(text, 1500.0, 170.0, 45.45, 12_000).unwrap(), 0.1);
    let got = decode(Variant::Rtty45, 1500.0, 12_000, &audio);
    assert!(got.contains(text), "{got:?}");
}

#[test]
fn psk_round_trips_including_a_tuning_error() {
    let text = "CQ CQ de N0XYZ N0XYZ pse K";
    for (variant, baud) in [(Variant::Psk31, 31.25), (Variant::Psk63, 62.5)] {
        for (tuned, rate) in [(1000.0, 12_000), (1002.0, 12_000), (1000.0, 48_000)] {
            let audio = noisy(psk::synthesize(text, 1000.0, baud, rate).unwrap(), 0.15);
            let got = decode(variant, tuned, rate, &audio);
            assert!(got.contains(text), "{variant:?} {tuned} {rate}: {got:?}");
        }
    }
}

#[test]
fn noise_alone_prints_very_little() {
    let audio = noisy(vec![0.0; 120_000], 0.4);
    for variant in [Variant::Psk31, Variant::Rtty45] {
        let got = decode(variant, 1000.0, 12_000, &audio);
        assert!(got.len() <= 8, "{variant:?}: {got:?}");
    }
}
