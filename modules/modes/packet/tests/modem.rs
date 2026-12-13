use shackstack_domain::module::{ModeProvider, Output, SessionConfig, Sink};
use shackstack_mode_packet::*;
use std::path::Path;

fn frames(rate: u32, audio: &[f32]) -> Vec<String> {
    let mut demodulator = Demodulator::new(rate);
    audio
        .iter()
        .filter_map(|&s| demodulator.push(s))
        .map(|b| ax25::monitor(&ax25::parse(&b).unwrap()))
        .collect()
}

#[test]
fn decodes_the_independently_generated_fixture() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/packet-1200.wav");
    let audio = shackstack_dsp::load_wav(&path).unwrap();
    assert_eq!(
        frames(audio.sample_rate, &audio.samples),
        vec![
            "N0XYZ-9>APRS,WIDE1-1:!4903.50N/07201.75W>fixture one".to_string(),
            "N0XYZ>APRS::N0AAA    :second frame{7".to_string(),
        ]
    );
}

#[test]
fn own_modulator_round_trips_at_two_rates_and_noise_yields_nothing() {
    let frame = ax25::Frame {
        source: "N0AAA".into(),
        destination: "APRS".into(),
        path: vec![],
        info: vec![0xFF, 0xFF, 0x7E, 0x00, b'a'], // exercises bit stuffing
    };
    for rate in [12_000, 48_000] {
        let audio = synthesize(&ax25::encode(&frame).unwrap(), rate);
        assert_eq!(frames(rate, &audio), vec![ax25::monitor(&frame)], "{rate}");
    }
    let mut state = 1u32;
    let noise: Vec<f32> = (0..240_000)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 16) as f32 / 65_536.0 - 0.5
        })
        .collect();
    assert!(frames(12_000, &noise).is_empty());
}

/// Adds Gaussian noise of the given standard deviation.
fn noisy(audio: &[f32], sigma: f32, seed: u32) -> Vec<f32> {
    let mut state = seed;
    let mut uniform = move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as f32 / 16_777_216.0 + 1e-7
    };
    let mut out: Vec<f32> = (0..4_000).map(|_| 0.0).chain(audio.iter().copied()).collect();
    out.extend([0.0; 4_000]);
    for s in &mut out {
        *s += sigma * (-2.0 * uniform().ln()).sqrt() * (std::f32::consts::TAU * uniform()).cos();
    }
    out
}

fn sample() -> ax25::Frame {
    compose("N0CALL>APRS:!4903.50N/07201.75W-noise test \u{7e}\u{7e}", &[]).unwrap()
}

#[test]
fn hf_300_baud_decodes_through_noise_and_mistuning() {
    let body = ax25::encode(&sample()).unwrap();
    for (rate, offset) in [(12_000, 0.0), (12_000, 70.0), (48_000, -55.0), (8_000, 25.0)] {
        // Tone amplitude 0.5 against noise of 0.25 rms across the whole band.
        let audio = noisy(&synthesize_300(&body, rate, HF_CENTRE + offset), 0.25, 7);
        let mut demodulator = HfDemodulator::new(rate, HF_CENTRE);
        let got: Vec<_> = audio.iter().filter_map(|&s| demodulator.push(s)).collect();
        assert_eq!(got, vec![body.clone()], "{rate} Hz, {offset} Hz off");
    }
    let mut demodulator = HfDemodulator::new(12_000, HF_CENTRE);
    assert!(noisy(&[0.0; 120_000], 0.3, 3).iter().all(|&s| demodulator.push(s).is_none()));
}

#[test]
fn g3ruh_9600_decodes_through_noise_offset_and_inversion() {
    let body = ax25::encode(&sample()).unwrap();
    for (rate, gain, dc) in [(48_000, 1.0, 0.0), (48_000, -1.0, 0.1), (96_000, 1.0, -0.1), (44_100, 1.0, 0.0)]
    {
        let audio: Vec<f32> =
            noisy(&synthesize_9600(&body, rate), 0.08, 11).iter().map(|s| s * gain + dc).collect();
        let mut demodulator = G3ruhDemodulator::new(rate);
        let got: Vec<_> = audio.iter().filter_map(|&s| demodulator.push(s)).collect();
        assert_eq!(got, vec![body.clone()], "{rate} {gain} {dc}");
    }
    let mut demodulator = G3ruhDemodulator::new(48_000);
    assert!(noisy(&[0.0; 240_000], 0.3, 5).iter().all(|&s| demodulator.push(s).is_none()));
}

#[test]
fn every_speed_prepares_audio_its_own_session_decodes() {
    for provider in providers() {
        let manifest = provider.manifest();
        let prepared =
            provider.prepare("N0CALL @N0AAA hello {1", HF_CENTRE, 12_000, &Default::default()).unwrap();
        let rate = prepared.sample_rate;
        let (tx, rx) = std::sync::mpsc::sync_channel(16);
        let mut config = SessionConfig::new(rate, HF_CENTRE);
        config.utc_origin_s = Some(0.0);
        let mut session = provider.create(config, Sink::new(1, tx)).unwrap();
        session.process(&noisy(&prepared.samples, 0.02, 9), 0.0);
        let messages: Vec<_> = rx
            .try_iter()
            .filter_map(|t| match t.output {
                Output::Message { from, to, body, .. } => Some((from, to, body)),
                _ => None,
            })
            .collect();
        assert_eq!(messages, vec![("N0CALL".into(), "N0AAA".into(), "hello ".into())], "{}", manifest.id);
    }
    let (tx, _rx) = std::sync::mpsc::sync_channel(1);
    assert!(Packet9600Provider.create(SessionConfig::new(12_000, 1_700.0), Sink::new(1, tx)).is_err());
}
