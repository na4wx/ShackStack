//! DIG-01: compare with decode lists produced by an independent decoder.

use shackstack_mode_ft8::{decode, estimate_snr, Calls, Decode, Floor};
use std::path::{Path, PathBuf};

struct Expected {
    snr: f32,
    dt: f32,
    hz: f32,
    message: String,
}

/// Lines look like `110130 -12  0.3 1234 ~  CQ N0CALL AA00`.
fn expected(path: &Path) -> Vec<Expected> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter_map(|line| {
            let (head, message) = line.split_once('~')?;
            let f: Vec<&str> = head.split_whitespace().collect();
            // Some lists append a country or annotation after several spaces.
            let message = message.trim().split("  ").next()?.to_string();
            Some(Expected {
                snr: f.get(1)?.parse().ok()?,
                dt: f.get(2)?.parse().ok()?,
                hz: f.get(3)?.parse().ok()?,
                message,
            })
        })
        .collect()
}

fn run(wav: &Path) -> Vec<Decode> {
    let audio = shackstack_dsp::load_wav(wav).unwrap();
    decode(&audio.samples, audio.sample_rate, false, &mut Calls::new()).expect("supported rate")
}

/// Hashed callsigns print differently depending on what was heard earlier.
fn normal(message: &str) -> String {
    let words = message.split_whitespace().map(|w| if w.starts_with('<') { "<...>" } else { w });
    words.collect::<Vec<_>>().join(" ")
}

/// Full-corpus measurement: `FT8_CORPUS=<ft8_lib/test/wav> cargo test -p shackstack-mode-ft8 -- --ignored --nocapture`
#[test]
#[ignore]
fn measure_corpus() {
    let root = PathBuf::from(std::env::var("FT8_CORPUS").expect("FT8_CORPUS"));
    let mut dirs = vec![root];
    let (mut files, mut reference, mut matched, mut extra, mut slowest) = (0, 0, 0, 0, 0.0f64);
    let (mut dt_error, mut hz_error, mut snr_error) = (Vec::new(), Vec::new(), Vec::new());
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            if path.extension().is_none_or(|e| e != "wav") || !path.with_extension("txt").is_file() {
                continue;
            }
            let want = expected(&path.with_extension("txt"));
            let start = std::time::Instant::now();
            let audio = shackstack_dsp::load_wav(&path).unwrap();
            let got = run(&path);
            let floor = Floor::new(&audio.samples, audio.sample_rate, false);
            slowest = slowest.max(start.elapsed().as_secs_f64());
            files += 1;
            reference += want.len();
            // Each listed line can be matched once.
            let mut used = vec![false; want.len()];
            for d in &got {
                let found = (0..want.len())
                    .filter(|&i| !used[i] && normal(&want[i].message) == normal(&d.message))
                    .min_by(|&a, &b| {
                        (want[a].hz - d.freq_hz).abs().total_cmp(&(want[b].hz - d.freq_hz).abs())
                    });
                match found.map(|i| {
                    used[i] = true;
                    &want[i]
                }) {
                    Some(w) => {
                        matched += 1;
                        dt_error.push(d.time_s - 0.66 - w.dt);
                        hz_error.push(d.freq_hz - w.hz);
                        if let Some(snr) = estimate_snr(&audio.samples, audio.sample_rate, false, d, &floor) {
                            snr_error.push(snr - w.snr);
                        }
                    }
                    None => {
                        println!(
                            "extra {} score {} {:.0} Hz: {}",
                            path.file_name().unwrap().display(),
                            d.score,
                            d.freq_hz,
                            d.message
                        );
                        extra += 1;
                    }
                }
            }
        }
    }
    let median = |v: &mut Vec<f32>| {
        v.sort_by(f32::total_cmp);
        (v[v.len() / 100], v[v.len() / 2], v[v.len() * 99 / 100])
    };
    println!("files {files}, reference {reference}, matched {matched}, not in reference {extra}");
    println!("dt error p1/p50/p99 {:?}, Hz error {:?}", median(&mut dt_error), median(&mut hz_error));
    println!("slowest file {slowest:.3} s");
    let n = snr_error.len();
    let (p1, p50, p99) = median(&mut snr_error);
    let within = snr_error.iter().filter(|e| (**e - p50).abs() <= 3.0).count();
    println!(
        "SNR error n {n} p1/p50/p99 {p1:.1} {p50:.1} {p99:.1}; within 3 dB of median {:.0}%",
        100.0 * within as f32 / n as f32
    );
}

/// Two off-air slots. The floor on matches guards against regressions; it is not a sensitivity claim.
#[test]
fn off_air_slots_match_the_reference_lists() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures");
    let audio = shackstack_dsp::load_wav(&fixtures.join("ft8-offair.wav")).unwrap();
    let slot = 15 * audio.sample_rate as usize;
    let mut calls = Calls::new();
    for (i, (stamp, at_least)) in [("110615", 15), ("110630", 10)].into_iter().enumerate() {
        let got =
            decode(&audio.samples[i * slot..(i + 1) * slot], audio.sample_rate, false, &mut calls).unwrap();
        let want = expected(&fixtures.join(format!("ft8-offair-{stamp}.reference.txt")));
        let mut matched = 0;
        for d in &got {
            // The same text can be on the air at two frequencies; take the nearest.
            let same = want.iter().filter(|w| normal(&w.message) == normal(&d.message));
            let Some(w) = same.min_by(|a, b| (a.hz - d.freq_hz).abs().total_cmp(&(b.hz - d.freq_hz).abs()))
            else {
                continue;
            };
            matched += 1;
            assert!((d.freq_hz - w.hz).abs() <= 4.0, "{}: {} Hz vs {}", d.message, d.freq_hz, w.hz);
            assert!((d.time_s - 0.66 - w.dt).abs() <= 0.3, "{}: dt {}", d.message, d.time_s);
        }
        println!("{stamp}: {matched}/{} reference, {} decoded", want.len(), got.len());
        assert!(matched >= at_least, "{stamp}: only {matched}");
        assert!(got.len() - matched <= 1, "{stamp}: unexpected decodes {got:?}");
    }
}

#[test]
fn noise_and_hostile_input_produce_nothing() {
    let mut calls = Calls::new();
    let mut state = 1u32;
    let noise: Vec<f32> = (0..180_000)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 16) as f32 / 65_536.0 - 0.5
        })
        .collect();
    assert!(decode(&noise, 12_000, false, &mut calls).unwrap().is_empty());
    assert!(decode(&[f32::NAN; 24_000], 12_000, false, &mut calls).unwrap().is_empty());
    assert!(decode(&[1e30; 24_000], 12_000, false, &mut calls).unwrap().is_empty());
    assert!(decode(&noise, 8_001, false, &mut calls).is_none());
}
