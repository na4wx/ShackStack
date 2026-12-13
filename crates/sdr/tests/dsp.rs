//! Synthetic-signal tests: every level and frequency is checked against the
//! figure used to generate the input.

use shackstack_dsp::{measure, SpectrumAnalyzer};
use shackstack_sdr::*;
use std::f64::consts::TAU;

fn tone(rate: f64, hz: f64, amplitude: f32, seconds: f64) -> Vec<Complex32> {
    (0..(rate * seconds) as usize)
        .map(|i| {
            let a = TAU * hz * i as f64 / rate;
            Complex32::new(a.cos() as f32, a.sin() as f32) * amplitude
        })
        .collect()
}

fn add(a: &mut [Complex32], b: &[Complex32]) {
    a.iter_mut().zip(b).for_each(|(a, b)| *a += b);
}

/// Deterministic uniform noise.
fn noise(n: usize, amplitude: f32) -> Vec<Complex32> {
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    };
    (0..n).map(|_| Complex32::new(next(), next()) * amplitude).collect()
}

fn run(rate: f64, config: ReceiverConfig, iq: &[Complex32]) -> ReceiverAudio {
    let mut set = ReceiverSet::new(rate).unwrap();
    set.add(config).unwrap();
    set.process(iq).remove(0)
}

/// Settled part of the audio.
fn tail(samples: &[f32]) -> &[f32] {
    &samples[samples.len() / 3..]
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

/// Strongest tone as (hertz, amplitude).
fn strongest(audio: &ReceiverAudio) -> (f32, f32) {
    let s = tail(&audio.samples);
    let size = if audio.rate == 48_000 { 16_384 } else { 4096 };
    let spectrum = SpectrumAnalyzer::new(size).dbfs_ending_at(s, s.len());
    let bin = audio.rate as f32 / size as f32;
    let half = audio.rate as f32 / 2.0;
    let m = measure(&spectrum, bin, half / 2.0, half / 2.0).unwrap();
    (m.peak_hz, 10f32.powf(m.peak_dbfs / 20.0))
}

fn check(audio: &ReceiverAudio, hz: f32, amplitude: f32, what: &str) {
    let (f, _) = strongest(audio);
    assert!((f - hz).abs() < 4.0, "{what}: {f} Hz, wanted {hz}");
    let level = rms(tail(&audio.samples)) * std::f32::consts::SQRT_2;
    assert!((level / amplitude - 1.0).abs() < 0.08, "{what}: amplitude {level}, wanted {amplitude}");
}

#[test]
fn spectrum_puts_negative_frequencies_on_the_left() {
    let rate = 250_000.0;
    let mut iq = tone(rate, -60_000.0, 0.5, 0.05);
    add(&mut iq, &tone(rate, 30_000.0, 0.05, 0.05));
    let row = IqSpectrum::new(1024).unwrap().row(&iq).unwrap();
    let peak = (0..1024).max_by(|&a, &b| row[a].total_cmp(&row[b])).unwrap();
    assert!(peak < 512);
    assert!((bin_offset_hz(peak, 1024, rate) + 60_000.0).abs() < 250.0);
    assert!((row[peak] - -6.02).abs() < 1.6, "{}", row[peak]);
    let at = |hz: f64| row[(512.0 + hz / rate * 1024.0).round() as usize];
    assert!((at(30_000.0) - -26.0).abs() < 1.6);
    // Neither has an image on the other side.
    assert!(at(60_000.0) < -80.0 && at(-30_000.0) < -80.0);
}

#[test]
fn spectrum_rows_follow_source_time() {
    let mut rows = SpectrumRows::new(1024, 250_000.0, 20.0).unwrap();
    let iq = tone(250_000.0, 1_000.0, 0.5, 1.0);
    let made: usize = iq.chunks(3_333).map(|c| rows.push(c).len()).sum();
    assert_eq!(made, 20);
}

#[test]
fn sidebands_give_the_right_tone_and_level_at_every_rate() {
    for rate in [48_000.0, 250_000.0, 1_024_000.0, 2_400_000.0] {
        let offset = if rate > 100_000.0 { -37_500.0 } else { 7_000.0 };
        for audio_rate in AUDIO_RATES {
            for (demod, hz) in [(Demod::Usb, 1_500.0), (Demod::Lsb, -1_500.0)] {
                let iq = tone(rate, offset + hz, 0.3, 0.6);
                let config = ReceiverConfig { audio_rate, ..ReceiverConfig::new(offset, demod) };
                let audio = run(rate, config, &iq);
                let expected = (0.6 * f64::from(audio_rate)) as usize;
                assert!(audio.samples.len().abs_diff(expected) < expected / 20);
                check(&audio, 1_500.0, 0.3, &format!("{rate} {audio_rate} {demod:?}"));
                assert!((audio.level_dbfs.unwrap() - -10.46).abs() < 1.0);
            }
        }
    }
}

#[test]
fn the_other_sideband_and_other_channels_are_rejected() {
    let rate = 250_000.0;
    let config = ReceiverConfig::new(20_000.0, Demod::Usb);
    for hz in [
        20_000.0 - 1_500.0,                        // other sideband
        20_000.0 + 5_000.0,                        // next channel up
        -20_000.0 + 1_500.0,                       // mirror image
        20_000.0 + 1_500.0 + 12_000.0,             // alias of the channel rate
        20_000.0 + 1_500.0 + 125_000.0 - 41_666.0, // alias of the first decimation
    ] {
        let audio = run(rate, config, &tone(rate, hz, 0.5, 0.5));
        let level = 20.0 * (rms(tail(&audio.samples)) / 0.354).max(1e-9).log10();
        assert!(level < -55.0, "{hz} Hz leaks at {level} dB");
    }
}

#[test]
fn cw_is_heard_at_the_chosen_pitch() {
    let iq = tone(250_000.0, 5_000.0, 0.2, 0.6);
    let audio = run(250_000.0, ReceiverConfig::new(5_000.0, Demod::Cw { pitch_hz: 700.0 }), &iq);
    check(&audio, 700.0, 0.2, "cw");
}

#[test]
fn am_recovers_the_modulation_without_the_carrier() {
    let rate = 250_000.0;
    let iq: Vec<Complex32> = tone(rate, -30_000.0, 0.4, 0.8)
        .into_iter()
        .enumerate()
        .map(|(i, c)| c * (1.0 + 0.5 * (TAU * 1_000.0 * i as f64 / rate).cos() as f32))
        .collect();
    let audio = run(rate, ReceiverConfig::new(-30_000.0, Demod::Am), &iq);
    check(&audio, 1_000.0, 0.2, "am");
    let mean = tail(&audio.samples).iter().sum::<f32>() / tail(&audio.samples).len() as f32;
    assert!(mean.abs() < 0.005, "carrier left in: {mean}");
}

fn fm(rate: f64, offset: f64, audio_hz: f64, deviation: f64, seconds: f64) -> Vec<Complex32> {
    (0..(rate * seconds) as usize)
        .map(|i| {
            let t = i as f64 / rate;
            let a = TAU * offset * t + deviation / audio_hz * (TAU * audio_hz * t).sin();
            Complex32::new(a.cos() as f32, a.sin() as f32) * 0.5
        })
        .collect()
}

#[test]
fn fm_deviation_sets_the_level_and_deemphasis_rolls_off() {
    let flat = ReceiverConfig::new(40_000.0, Demod::Fm { deemphasis_us: None });
    for audio_rate in AUDIO_RATES {
        let config = ReceiverConfig { audio_rate, ..flat };
        let audio = run(250_000.0, config, &fm(250_000.0, 40_000.0, 1_000.0, 2_500.0, 0.8));
        check(&audio, 1_000.0, 0.5, "flat fm");
    }
    let shaped = ReceiverConfig::new(40_000.0, Demod::Fm { deemphasis_us: Some(750.0) });
    // The same deviation: unity at 1 kHz, about -6 dB per octave above.
    let low = run(250_000.0, shaped, &fm(250_000.0, 40_000.0, 1_000.0, 1_000.0, 0.8));
    check(&low, 1_000.0, 0.2, "de-emphasis at 1 kHz");
    let high = run(250_000.0, shaped, &fm(250_000.0, 40_000.0, 2_000.0, 1_000.0, 0.8));
    check(&high, 2_000.0, 0.2 * 0.511, "de-emphasis at 2 kHz");
}

#[test]
fn squelch_mutes_noise_and_opens_for_a_signal() {
    let rate = 250_000.0;
    let config = ReceiverConfig {
        squelch_dbfs: Some(-25.0),
        ..ReceiverConfig::new(40_000.0, Demod::Fm { deemphasis_us: None })
    };
    let mut set = ReceiverSet::new(rate).unwrap();
    set.add(config).unwrap();
    let hiss = noise((rate * 0.4) as usize, 0.02);
    let quiet = set.process(&hiss).remove(0);
    assert!(!quiet.squelch_open && quiet.samples.iter().all(|&s| s == 0.0));
    let mut signal = fm(rate, 40_000.0, 1_000.0, 2_500.0, 0.4);
    add(&mut signal, &hiss);
    let heard = set.process(&signal).remove(0);
    assert!(heard.squelch_open && rms(tail(&heard.samples)) > 0.2);
    let closed = set.process(&hiss).remove(0);
    assert!(!closed.squelch_open && tail(&closed.samples).iter().all(|&s| s == 0.0));
}

#[test]
fn several_receivers_share_one_stream_independently_of_block_size() {
    let rate = 250_000.0;
    let mut iq = tone(rate, 10_000.0 + 800.0, 0.2, 0.5);
    add(&mut iq, &tone(rate, -50_000.0 - 1_900.0, 0.1, 0.5));
    let hiss = noise(iq.len(), 0.001);
    add(&mut iq, &hiss);
    let configs = [ReceiverConfig::new(10_000.0, Demod::Usb), ReceiverConfig::new(-50_000.0, Demod::Lsb)];
    let mut whole = ReceiverSet::new(rate).unwrap();
    let mut pieces = ReceiverSet::new(rate).unwrap();
    for c in configs {
        whole.add(c).unwrap();
        pieces.add(c).unwrap();
    }
    let a = whole.process(&iq);
    let mut b = vec![Vec::new(); 2];
    for chunk in iq.chunks(997) {
        for (out, audio) in b.iter_mut().zip(pieces.process(chunk)) {
            out.extend(audio.samples);
        }
    }
    check(&a[0], 800.0, 0.2, "first");
    check(&a[1], 1_900.0, 0.1, "second");
    for (a, b) in a.iter().zip(&b) {
        assert_eq!(a.samples.len(), b.len());
        assert!(a.samples.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3));
    }
    assert!(whole.load().is_some());
}

#[test]
fn receivers_retune_and_cannot_leave_the_source_bandwidth() {
    let rate = 48_000.0;
    let mut set = ReceiverSet::new(rate).unwrap();
    let id = set.add(ReceiverConfig::new(0.0, Demod::Usb)).unwrap();
    for bad in [
        ReceiverConfig::new(22_000.0, Demod::Usb),
        ReceiverConfig::new(-24_000.0, Demod::Lsb),
        ReceiverConfig { audio_rate: 8_000, ..ReceiverConfig::new(0.0, Demod::Usb) },
        ReceiverConfig { passband_hz: Some((100.0, 9_000.0)), ..ReceiverConfig::new(0.0, Demod::Usb) },
    ] {
        assert!(set.add(bad).is_err());
        assert!(set.set(id, bad).is_err());
    }
    set.set(id, ReceiverConfig::new(5_000.0, Demod::Usb)).unwrap();
    let audio = set.process(&tone(rate, 6_200.0, 0.3, 0.6)).remove(0);
    check(&audio, 1_200.0, 0.3, "retuned");
    assert!(set.remove(id) && set.process(&[]).is_empty());
}
