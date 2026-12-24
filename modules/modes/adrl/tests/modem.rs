//! The modem through simulated radio paths.

use shackstack_mode_adrl::modem::{modulate, Burst, Heard, Mask, Receiver, TOP_LEVEL};
use shackstack_mode_adrl::radio_path::{carry, Path};

fn burst(level: u8, blocks: usize, mask: Mask) -> Burst {
    Burst {
        control: (0..40).collect(),
        level,
        mask,
        blocks: (0..blocks).map(|b| (0..137).map(|i| (i * 7 + b * 13) as u8).collect()).collect(),
    }
}

fn receive(samples: &[f32]) -> Vec<Heard> {
    let mut receiver = Receiver::new();
    samples.chunks(1200).flat_map(|c| receiver.push(c)).collect()
}

/// Bursts whose control came through, and the share of blocks that did.
fn measure(level: u8, blocks: usize, path: Path, trials: u32) -> (u32, f32) {
    let sent = burst(level, blocks, Mask::narrow());
    let audio = modulate(&sent);
    let mut control = 0;
    let mut good = 0;
    for seed in 0..trials {
        let heard = receive(&carry(&audio, &path, seed + 1));
        if let Some(h) = heard.first() {
            control += u32::from(h.control.as_ref() == Some(&sent.control));
            good += h.blocks.iter().zip(&sent.blocks).filter(|(h, s)| h.as_ref() == Some(s)).count();
        }
    }
    (control, good as f32 / (blocks as u32 * trials).max(1) as f32)
}

#[test]
fn every_level_gets_through_a_clean_strong_path() {
    for level in 1..=TOP_LEVEL {
        let (control, blocks) = measure(level, 6, Path::clean(30.0), 2);
        assert_eq!((control, blocks), (2, 1.0), "level {level}");
    }
}

#[test]
fn the_control_level_gets_through_noise_and_a_mistuned_fading_path() {
    let (control, _) = measure(1, 0, Path::clean(2.0), 10);
    assert_eq!(control, 10, "noise");
    let (control, _) = measure(1, 0, Path::hf_good(10.0), 10);
    assert!(control >= 9, "good HF: {control}");
    let (control, _) = measure(1, 0, Path::hf_poor(12.0), 10);
    assert!(control >= 8, "poor HF: {control}");
}

#[test]
fn data_gets_through_hf_at_a_middle_level() {
    let (_, blocks) = measure(2, 8, Path::hf_good(15.0), 8);
    assert!(blocks > 0.9, "good HF level 2: {blocks}");
    let (_, blocks) = measure(2, 8, Path::hf_poor(18.0), 8);
    assert!(blocks > 0.7, "poor HF level 2: {blocks}");
}

#[test]
fn noise_alone_is_not_heard_as_a_burst() {
    let quiet = vec![0.0; 12_000];
    let audio = carry(&modulate(&burst(1, 0, Mask::narrow())), &Path::clean(10.0), 3);
    // Only the noise before the burst, three times over.
    let noise: Vec<f32> = audio[..5000].iter().cycle().take(60_000).copied().collect();
    assert!(receive(&noise).is_empty());
    assert!(receive(&quiet).is_empty());
}

#[test]
fn tones_a_radio_cuts_off_are_reported_and_can_be_left_out() {
    let narrow_radio = Path { passband_hz: (200.0, 3000.0), ..Path::clean(30.0) };
    let sent = burst(5, 8, Mask::wide());
    let first = receive(&carry(&modulate(&sent), &narrow_radio, 1)).remove(0);
    assert!(first.blocks.iter().filter(|b| b.is_some()).count() < 8, "wide tones are lost");
    assert!(!first.tones.has(120) && first.tones.has(40));
    let again = Burst { mask: Mask::wide().and(&first.tones), ..sent };
    let second = receive(&carry(&modulate(&again), &narrow_radio, 2)).remove(0);
    assert!(second.blocks.iter().all(Option::is_some), "{:?}", second.snr_db);
}

#[test]
fn a_wide_burst_is_faster() {
    let narrow = burst(5, 40, Mask::narrow()).seconds();
    let wide = burst(5, 40, Mask::wide()).seconds();
    assert!(wide < narrow * 0.8, "{wide} {narrow}");
}

#[test]
fn a_narrow_burst_stays_inside_2800_hertz() {
    use rustfft::{num_complex::Complex32, FftPlanner};
    let audio = modulate(&burst(7, 30, Mask::narrow()));
    let n = audio.len().next_power_of_two();
    let mut spectrum: Vec<Complex32> = audio.iter().map(|&v| Complex32::new(v, 0.0)).collect();
    spectrum.resize(n, Complex32::default());
    FftPlanner::new().plan_fft_forward(n).process(&mut spectrum);
    let power: Vec<f32> = spectrum[..n / 2].iter().map(|v| v.norm_sqr()).collect();
    let total: f32 = power.iter().sum();
    let bin = 12_000.0 / n as f32;
    let inside: f32 = power[(200.0 / bin) as usize..(3000.0 / bin) as usize].iter().sum();
    // 47 CFR 97.3(a)(8) measures at 26 dB down; 99.7% of the power is stricter here.
    assert!(inside / total > 0.997, "{}", inside / total);
    // And the level 26 dB under the average tone is not exceeded outside 2.8 kHz.
    let smooth = |hz: f32| {
        let at = (hz / bin) as usize;
        let span = (50.0 / bin) as usize;
        power[at - span..at + span].iter().sum::<f32>() / (2 * span) as f32
    };
    let average = smooth(1500.0);
    for hz in [100.0, 150.0, 2960.0, 3200.0, 4000.0] {
        assert!(smooth(hz) < average / 400.0, "{hz} Hz: {} dB", 10.0 * (smooth(hz) / average).log10());
    }
}

/// `cargo test -p shackstack-mode-adrl --release --test modem -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, not a check"]
fn speeds() {
    for (name, path) in
        [("clean", Path::clean as fn(f32) -> Path), ("good", Path::hf_good), ("poor", Path::hf_poor)]
    {
        for level in 1..=TOP_LEVEL {
            let sent = burst(level, 40, Mask::narrow());
            let rate = 40.0 * 137.0 * 8.0 / sent.seconds();
            let shares: Vec<String> = [5.0, 10.0, 15.0, 20.0, 25.0, 30.0]
                .iter()
                .map(|&snr| format!("{:.2}", measure(level, 40, path(snr), 4).1))
                .collect();
            println!("{name} level {level} {rate:.0} bit/s: {}", shares.join(" "));
        }
    }
}
