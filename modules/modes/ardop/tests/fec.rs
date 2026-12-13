use shackstack_domain::module::{ModeProvider, Output, SessionConfig, Sink};
use shackstack_mode_ardop::ArdopProvider;
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

/// The modem is a process-wide singleton.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn noisy(audio: &[f32], sigma: f32, seed: u32) -> Vec<f32> {
    let mut state = seed;
    let mut uniform = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as f32 / 16_777_216.0 + 1e-7
    };
    let mut out = vec![0.0; 12_000];
    out.extend_from_slice(audio);
    out.extend([0.0; 24_000]);
    for s in &mut out {
        *s += sigma * (-2.0 * uniform().ln()).sqrt() * (std::f32::consts::TAU * uniform()).cos();
    }
    out
}

fn receive(audio: &[f32], rate: u32) -> String {
    let (tx, rx) = std::sync::mpsc::sync_channel(256);
    let mut session = ArdopProvider.create(SessionConfig::new(rate, 1500.0), Sink::new(1, tx)).unwrap();
    for (n, block) in audio.chunks(2048).enumerate() {
        session.process(block, (n * 2048) as f64 / f64::from(rate));
    }
    session.source_ended(audio.len() as f64 / f64::from(rate));
    assert_eq!(session.fault(), None);
    session.close();
    rx.try_iter()
        .filter_map(|t| match t.output {
            Output::Text { text } => Some(text),
            _ => None,
        })
        .collect()
}

fn settings(bandwidth: f64, speed: f64, repeats: f64) -> BTreeMap<String, f64> {
    [("bandwidth", bandwidth), ("speed", speed), ("repeats", repeats)].map(|(k, v)| (k.to_string(), v)).into()
}

const TEXT: &str = "CQ CQ de N0CALL: ARDOP FEC test. The quick brown fox jumps over the lazy dog 0123456789.";

#[test]
fn every_bandwidth_and_speed_decodes_its_own_audio_in_noise() {
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    for bandwidth in [200.0, 500.0, 1000.0, 2000.0] {
        for speed in [1.0, 2.0, 3.0] {
            let prepared =
                ArdopProvider.prepare(TEXT, 1500.0, 12_000, &settings(bandwidth, speed, 0.0)).unwrap();
            assert_eq!(prepared.sample_rate, 12_000);
            assert_eq!(prepared.occupied_hz, Some((1500.0 - bandwidth / 2.0, 1500.0 + bandwidth / 2.0)));
            let got = receive(&noisy(&prepared.samples, 0.01, 3), 12_000);
            assert_eq!(got, TEXT, "{bandwidth} Hz speed {speed}");
        }
    }
}

#[test]
fn repeats_print_once_an_id_frame_is_shown_and_48_khz_audio_works() {
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let once = ArdopProvider.prepare(TEXT, 1500.0, 12_000, &settings(500.0, 1.0, 0.0)).unwrap();
    let thrice = ArdopProvider
        .prepare(&format!("de N0CALL,FM18: {TEXT}"), 1500.0, 12_000, &settings(500.0, 1.0, 2.0))
        .unwrap();
    assert!(thrice.samples.len() > 3 * once.samples.len());
    // Crude interpolation to the sound card's usual rate.
    let fast: Vec<f32> = thrice
        .samples
        .windows(2)
        .flat_map(|w| (0..4).map(move |k| w[0] + (w[1] - w[0]) * k as f32 / 4.0))
        .collect();
    let got = receive(&noisy(&fast, 0.03, 5), 48_000);
    assert_eq!(got, format!("\n[ARDOP ID:N0CALL [FM18]]\n{TEXT}"));
}

#[test]
fn noise_alone_decodes_nothing_and_bad_input_is_refused() {
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(receive(&noisy(&vec![0.0; 600_000], 0.1, 9), 12_000), "");
    let none = BTreeMap::new();
    assert!(ArdopProvider.prepare("", 1500.0, 12_000, &none).is_err());
    assert!(ArdopProvider.prepare(&"x".repeat(2001), 1500.0, 12_000, &none).is_err());
    assert!(ArdopProvider.prepare(&"x".repeat(2000), 1500.0, 12_000, &settings(200.0, 1.0, 5.0)).is_err());
}
