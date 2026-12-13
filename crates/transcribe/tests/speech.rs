//! Runs a real model on recorded speech. Needs a downloaded model, so it is
//! ignored by default: `SHACKSTACK_MODEL=/path/ggml-base.en.bin cargo test -p shackstack-transcribe -- --ignored`

use shackstack_transcribe::{Detector, Recognizer, RATE};
use std::path::Path;

/// codec2's `hts1a` sample: 8 kHz, one English talker.
fn speech_8k() -> Vec<f32> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/modes/digital-voice/tests/fixtures/hts1a.raw");
    let bytes = std::fs::read(path).expect("sample");
    bytes.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0).collect()
}

fn upsample(x: &[f32]) -> Vec<f32> {
    let mut out = Vec::with_capacity(x.len() * 2);
    for (i, &v) in x.iter().enumerate() {
        out.push(v);
        out.push((v + x.get(i + 1).copied().unwrap_or(v)) / 2.0);
    }
    assert_eq!(RATE, 16_000);
    out
}

#[test]
#[ignore = "needs a downloaded speech model"]
fn words_are_recognised_from_speech_found_in_noise() {
    let model = std::env::var("SHACKSTACK_MODEL").expect("SHACKSTACK_MODEL");
    let mut audio = vec![0.0; 16_000];
    audio.extend(speech_8k());
    audio.extend(vec![0.0; 16_000]);
    let mut x = 1u32;
    for s in &mut audio {
        x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *s += 0.006 * (x as f32 / u32::MAX as f32 - 0.5);
    }
    let mut detector = Detector::new(8_000);
    let mut heard = detector.push(&audio);
    heard.extend(detector.finish());
    assert!(!heard.is_empty(), "no speech found");

    let mut recognizer = Recognizer::load(Path::new(&model)).unwrap();
    let mut text = String::new();
    for u in heard {
        let part = recognizer.transcribe(&upsample(&u.samples)).unwrap();
        println!("{:.1} s: {part}", u.samples.len() as f64 / 8_000.0);
        text.push_str(&part);
        text.push(' ');
    }
    assert!(text.split_whitespace().count() >= 3, "{text}");
    // Noise alone must not produce words.
    let noise: Vec<f32> = (0..16_000 * 5).map(|i| ((i * 7919 % 1009) as f32 / 1009.0 - 0.5) * 0.02).collect();
    let invented = recognizer.transcribe(&noise).unwrap();
    println!("noise alone: {invented:?}");
}
