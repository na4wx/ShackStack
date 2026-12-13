use super::*;
use crate::modes::{by_vis, Family};
use std::collections::BTreeMap;
use std::sync::mpsc::{sync_channel, Receiver};

const RATE: u32 = 12_000;

/// Smooth colour ramps with a few hard-edged blocks, at the given size.
fn card(width: u32, height: u32) -> Vec<u8> {
    let mut rgb = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let (u, v) = (f64::from(x) / f64::from(width), f64::from(y) / f64::from(height));
            let block = (u * 8.0) as u32 == 3 && (v * 6.0) as u32 % 2 == 1;
            rgb.extend(if block {
                [230, 230, 40]
            } else {
                [(40.0 + 180.0 * u) as u8, (40.0 + 180.0 * v) as u8, (220.0 - 180.0 * u) as u8]
            });
        }
    }
    rgb
}

fn add_noise(samples: &mut [f32], level: f32) {
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut uniform = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 40) as f32 / (1u64 << 24) as f32
    };
    for s in samples {
        // Sum of twelve uniforms: close to Gaussian with unit variance.
        let n: f32 = (0..12).map(|_| uniform()).sum::<f32>() - 6.0;
        *s += level * n;
    }
}

/// The signal peaks at 0.5, so this is about 29 dB below it in 2500 Hz.
const NOISE: f32 = 0.02;
/// About 21 dB: a readable but visibly snowy picture.
const HEAVY_NOISE: f32 = 0.05;

fn on_air(mode: &Mode, rate: u32) -> Vec<f32> {
    let mut audio = vec![0.0; rate as usize / 2];
    audio.extend(encode::audio(mode, &card(mode.width, mode.height), rate));
    audio.extend(vec![0.0; rate as usize / 2]);
    add_noise(&mut audio, NOISE);
    audio
}

struct Received {
    images: BTreeMap<u32, (u32, u32, Vec<u8>, Vec<bool>)>,
    texts: Vec<String>,
}

impl Received {
    /// Mean absolute error against the card, over the rows received, shifted by `skip`.
    fn error(&self, image: u32, skip: u32) -> (f64, usize) {
        let (w, h, rgb, seen) = &self.images[&image];
        let want = card(*w, *h);
        let line = *w as usize * 3;
        let (mut sum, mut rows) = (0.0, 0);
        for y in 0..(*h - skip) as usize {
            if seen[y] {
                let target = &want[(y + skip as usize) * line..][..line];
                sum += rgb[y * line..][..line]
                    .iter()
                    .zip(target)
                    .map(|(&a, &b)| (f64::from(a) - f64::from(b)).abs())
                    .sum::<f64>();
                rows += 1;
            }
        }
        (sum / (rows.max(1) * line) as f64, rows)
    }
}

fn unbase64(text: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => c - b'A',
        b'a'..=b'z' => c - b'a' + 26,
        b'0'..=b'9' => c - b'0' + 52,
        b'+' => 62,
        _ => 63,
    };
    let mut out = Vec::new();
    let (mut bits, mut have) = (0u32, 0);
    for c in text.bytes().filter(|&c| c != b'=') {
        bits = bits << 6 | u32::from(value(c));
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
        }
    }
    out
}

fn drain(rx: &Receiver<Tagged>, into: &mut Received) {
    while let Ok(tagged) = rx.try_recv() {
        match tagged.output {
            Output::Text { text } => into.texts.push(text),
            Output::ImageRow { image, width, height, y, rgb } => {
                let size = (width * height * 3) as usize;
                let entry = into
                    .images
                    .entry(image)
                    .or_insert_with(|| (width, height, vec![0; size], vec![false; height as usize]));
                let line = width as usize * 3;
                entry.2[y as usize * line..][..line].copy_from_slice(&unbase64(&rgb));
                entry.3[y as usize] = true;
            }
            other => panic!("unexpected output {other:?}"),
        }
    }
}

fn decode(mode: Option<&'static Mode>, audio: &[f32], rate: u32, manual: bool) -> Received {
    // The engine's channel size, drained after every block as the engine does.
    let (tx, rx) = sync_channel(1024);
    let mut config = SessionConfig::new(rate, 1900.0);
    if manual {
        config.settings.insert("manual".into(), 1.0);
    }
    let mut session = SstvProvider(mode).create(config, Sink::new(1, tx)).unwrap();
    let mut got = Received { images: BTreeMap::new(), texts: Vec::new() };
    for (i, block) in audio.chunks(rate as usize / 20).enumerate() {
        session.process(block, i as f64 * 0.05);
        drain(&rx, &mut got);
    }
    session.source_ended(audio.len() as f64 / f64::from(rate));
    drain(&rx, &mut got);
    got
}

fn check(mode: &'static Mode, got: &Received) {
    assert_eq!(got.images.len(), 1, "{}: {:?}", mode.name, got.texts);
    let (error, rows) = got.error(1, 0);
    println!("{}: mean error {error:.2} over {rows} rows", mode.name);
    assert_eq!(rows, mode.height as usize, "{}", mode.name);
    assert!(error < 9.0, "{}: mean error {error}", mode.name);
}

#[test]
fn every_mode_round_trips_through_noise() {
    for mode in &MODES {
        let got = decode(Some(mode), &on_air(mode, RATE), RATE, false);
        check(mode, &got);
        assert!(got.texts[0].contains(&format!("VIS {}", mode.vis)));
    }
}

#[test]
fn auto_follows_the_header_at_the_sound_card_rate() {
    for id in ["martin-m2", "robot-36", "pd50"] {
        let mode = MODES.iter().find(|m| m.id == id).unwrap();
        let got = decode(None, &on_air(mode, 48_000), 48_000, false);
        check(mode, &got);
        assert!(got.texts[0].contains(mode.name));
    }
}

#[test]
fn slant_from_a_mismatched_sound_card_is_removed() {
    for id in ["martin-m1", "scottie-s2", "pd120"] {
        let mode = MODES.iter().find(|m| m.id == id).unwrap();
        for ppm in [-2000.0, 2000.0] {
            // Audio made by a card that is off, played back at the nominal rate.
            let made_at = (f64::from(48_000) * (1.0 + ppm * 1e-6)).round() as u32;
            let mut audio = encode::audio(mode, &card(mode.width, mode.height), made_at);
            audio.extend(vec![0.0; 24_000]);
            add_noise(&mut audio, NOISE);
            check(mode, &decode(Some(mode), &audio, 48_000, false));
        }
    }
}

#[test]
fn a_mistuned_signal_is_corrected() {
    let mode = MODES.iter().find(|m| m.id == "robot-72").unwrap();
    // Every tone 80 Hz high: resampling would also change the timing, so shift the
    // signal as a mistuned sideband receiver does, by single-sideband mixing.
    let clean = encode::audio(mode, &card(mode.width, mode.height), RATE);
    let mut audio = shift(&clean, 80.0, RATE);
    add_noise(&mut audio, NOISE);
    check(mode, &decode(Some(mode), &audio, RATE, false));
}

/// Frequency shift with a windowed Hilbert transformer.
fn shift(samples: &[f32], hz: f64, rate: u32) -> Vec<f32> {
    let half = 63i64;
    let taps: Vec<(i64, f64)> = (-half..=half)
        .filter(|k| k % 2 != 0)
        .map(|k| {
            let window = 0.54 + 0.46 * (std::f64::consts::PI * k as f64 / half as f64).cos();
            (k, 2.0 / (std::f64::consts::PI * k as f64) * window)
        })
        .collect();
    let at = |i: i64| samples.get(usize::try_from(i).unwrap_or(usize::MAX)).map_or(0.0, |&v| f64::from(v));
    (0..samples.len() as i64)
        .map(|i| {
            let quadrature: f64 = taps.iter().map(|&(k, c)| c * at(i - k)).sum();
            let p = std::f64::consts::TAU * hz * i as f64 / f64::from(rate);
            (at(i) * p.cos() - quadrature * p.sin()) as f32
        })
        .collect()
}

#[test]
fn a_missed_header_can_be_started_by_hand() {
    for id in ["martin-m2", "scottie-s2", "robot-36", "pd50"] {
        let mode = MODES.iter().find(|m| m.id == id).unwrap();
        let audio = on_air(mode, RATE);
        // Join ten and a bit lines into the picture.
        let joined = 0.5 + 0.91 + 10.4 * mode.line_ms() / 1000.0;
        let audio = &audio[(joined * f64::from(RATE)) as usize..];
        assert!(decode(Some(mode), audio, RATE, false).images.is_empty());
        let got = decode(Some(mode), audio, RATE, true);
        assert_eq!(got.images.len(), 1, "{}: {:?}", mode.name, got.texts);
        // The first whole line seen is line 11, or the next R-Y line for Robot 36
        // (Scottie's line starts before its sync pulse).
        let first = if mode.family == Family::Robot36 { 12 } else { 11 };
        let (error, rows) = got.error(1, first * mode.rows_per_line());
        println!("{}: by hand, mean error {error:.2} over {rows} rows", mode.name);
        assert!(rows as u32 >= mode.height - (first + 2) * mode.rows_per_line(), "{}: {rows}", mode.name);
        assert!(error < 10.0, "{}: mean error {error}", mode.name);
    }
}

#[test]
fn noise_and_other_modes_produce_no_picture() {
    let mode = &MODES[0];
    let mut noise = vec![0.0; RATE as usize * 30];
    add_noise(&mut noise, 0.2);
    for manual in [false, true] {
        let got = decode(Some(mode), &noise, RATE, manual);
        assert!(got.images.is_empty() && got.texts.is_empty(), "{:?}", got.texts);
    }
    // A Robot 36 header does not start a Martin M1 session.
    let robot = MODES.iter().find(|m| m.id == "robot-36").unwrap();
    assert!(decode(Some(mode), &on_air(robot, RATE), RATE, false).images.is_empty());
}

#[test]
fn a_new_header_starts_a_new_picture() {
    let mode = MODES.iter().find(|m| m.id == "martin-m2").unwrap();
    let whole = encode::audio(mode, &card(mode.width, mode.height), RATE);
    // The first transmission is cut off part way.
    let mut audio = whole[..RATE as usize * 20].to_vec();
    audio.extend(&whole);
    add_noise(&mut audio, NOISE);
    let got = decode(None, &audio, RATE, false);
    assert_eq!(got.images.len(), 2);
    assert!(got.error(1, 0).1 < 100);
    let (error, rows) = got.error(2, 0);
    assert!(rows == 256 && error < 9.0, "{rows} rows, {error}");
}

#[test]
fn vis_codes_match_the_published_table() {
    let published = [
        ("robot-36", 8),
        ("robot-72", 12),
        ("martin-m2", 40),
        ("martin-m1", 44),
        ("scottie-s2", 56),
        ("scottie-s1", 60),
        ("scottie-dx", 76),
        ("pd50", 93),
        ("pd290", 94),
        ("pd120", 95),
        ("pd180", 96),
        ("pd240", 97),
        ("pd160", 98),
        ("pd90", 99),
    ];
    assert_eq!(published.len(), MODES.len());
    for (id, code) in published {
        assert_eq!(by_vis(code).map(|m| m.id), Some(id), "VIS {code}");
    }
}

#[test]
fn timings_match_the_published_picture_times() {
    // Line time in milliseconds and picture time in seconds, header excluded.
    let published = [
        ("martin-m1", 446.446, 114.3),
        ("martin-m2", 226.798, 58.1),
        ("scottie-s1", 428.22, 109.6),
        ("scottie-s2", 277.692, 71.1),
        ("scottie-dx", 1050.3, 268.9),
        ("robot-36", 150.0, 36.0),
        ("robot-72", 300.0, 72.0),
        ("pd50", 388.16, 49.7),
        ("pd90", 703.04, 90.0),
        ("pd120", 508.48, 126.1),
        ("pd160", 804.416, 160.9),
        ("pd180", 754.24, 187.1),
        ("pd240", 1000.0, 248.0),
        ("pd290", 937.28, 288.7),
    ];
    for (id, line, total) in published {
        let mode = MODES.iter().find(|m| m.id == id).unwrap();
        assert!((mode.line_ms() - line).abs() < 0.001, "{id}: {}", mode.line_ms());
        assert!((mode.line_ms() * f64::from(mode.lines()) / 1000.0 - total).abs() < 0.06, "{id}");
    }
}

#[test]
fn header_bits_are_on_air_as_specified() {
    // Martin M1 is 44 = 0101100, three ones, so the parity bit is one.
    let mode = &MODES[0];
    let audio = encode::audio(mode, &card(mode.width, mode.height), 48_000);
    let tone = |from_ms: usize| {
        let piece = &audio[from_ms * 48..(from_ms + 30) * 48];
        let crossings = piece.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        (crossings as f64 / 0.030 / 100.0).round() as u32 * 100
    };
    let bits: Vec<u32> = (0..10).map(|i| tone(610 + 30 * i)).collect();
    assert_eq!(bits, [1200, 1300, 1300, 1100, 1100, 1300, 1100, 1300, 1100, 1200]);
}

#[test]
fn every_picture_is_scaled_and_fits_its_transmit_limit() {
    let picture = Picture { width: 97, height: 41, rgb: card(97, 41) };
    for mode in &MODES {
        let provider = SstvProvider(Some(mode));
        let seconds = mode.transmit_s();
        let limit = provider.max_transmit_s().unwrap_or(60.0);
        assert!(seconds + 2.0 < limit && limit <= 300.0, "{}: {seconds} {limit}", mode.name);
        assert!(provider.manifest().capabilities.contains(&"image_send".to_string()));
    }
    let martin = SstvProvider(Some(&MODES[1])).prepare_image(&picture).unwrap();
    let length = martin.samples.len() as f64 / f64::from(martin.sample_rate);
    assert!((length - MODES[1].transmit_s()).abs() < 0.001);
    let bad = Picture { width: 4, height: 4, rgb: vec![0; 5] };
    assert!(SstvProvider(Some(&MODES[0])).prepare_image(&bad).is_err());
    assert!(SstvProvider(None).prepare_image(&picture).is_err());
    assert_eq!(providers().len(), MODES.len() + 1);
}

#[test]
fn a_noisy_signal_still_gives_a_whole_recognisable_picture() {
    for mode in &MODES {
        let mut audio = encode::audio(mode, &card(mode.width, mode.height), RATE);
        audio.extend(vec![0.0; RATE as usize / 2]);
        add_noise(&mut audio, HEAVY_NOISE);
        let got = decode(Some(mode), &audio, RATE, false);
        assert_eq!(got.images.len(), 1, "{}: {:?}", mode.name, got.texts);
        let (error, rows) = got.error(1, 0);
        println!("{} in heavy noise: mean error {error:.2}", mode.name);
        assert!(rows == mode.height as usize && error < 22.0, "{}: {rows} rows, {error}", mode.name);
    }
}
