//! Each mode decodes its own transmit audio, with impairments. The speech is
//! `hts1a.raw` (8 kHz, 16 bit) from codec2's test material. Both ends use the
//! same upstream codecs, so this proves our plumbing and receiver, not
//! interoperation with other programs.

use shackstack_domain::module::*;
use shackstack_dsp::{resample, SpectrumAnalyzer};
use shackstack_mode_digital_voice::*;
use std::collections::BTreeMap;
use std::sync::mpsc::{sync_channel, Receiver};

const CALL: &str = "N0CALL";

fn speech() -> Vec<f32> {
    let raw = include_bytes!("fixtures/hts1a.raw");
    let once: Vec<f32> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0)
        .collect();
    [once.clone(), once.clone(), once].concat()
}

fn settings(extra: &[(&str, f64)]) -> BTreeMap<String, f64> {
    let mut map = BTreeMap::from([(OPERATOR_CALLSIGN.to_string(), callsign_value(CALL).unwrap() as f64)]);
    map.extend(extra.iter().map(|&(k, v)| (k.to_string(), v)));
    map
}

/// Speaks `speech` into the modulator from a 48 kHz microphone in small blocks.
fn transmit(provider: &dyn ModeProvider, speech: &[f32], map: &BTreeMap<String, f64>) -> (Vec<f32>, u32) {
    let mic = resample(speech, 8_000, 48_000, 3_800.0);
    let mut modulator = provider.voice_modulator(map).expect("modulator");
    let mut out = Vec::new();
    for block in mic.chunks(1_024) {
        modulator.modulate(block, 48_000, &mut out);
    }
    modulator.finish(&mut out);
    (out, modulator.sample_rate())
}

struct Heard {
    audio: Vec<f32>,
    text: String,
    synced: bool,
}

fn receive(provider: &dyn ModeProvider, signal: &[f32], rate: u32, map: &BTreeMap<String, f64>) -> Heard {
    let (tx, rx): (_, Receiver<Tagged>) = sync_channel(10_000);
    let mut config = SessionConfig::new(rate, 1_500.0);
    config.settings = map.clone();
    let mut session = provider.create(config, Sink::new(1, tx)).expect("session");
    let mut heard = Heard { audio: Vec::new(), text: String::new(), synced: false };
    for (i, block) in signal.chunks(1_111).enumerate() {
        session.process(block, (i * 1_111) as f64 / f64::from(rate));
        if let Some(speech_rate) = session.take_audio(&mut heard.audio) {
            assert_eq!(speech_rate, 8_000);
        }
    }
    session.source_ended(signal.len() as f64 / f64::from(rate));
    session.take_audio(&mut heard.audio);
    session.close();
    for tagged in rx.try_iter() {
        match tagged.output {
            Output::Text { text } => heard.text.push_str(&text),
            Output::Measurements { fields } => {
                heard.synced |= fields.iter().any(|f| f.label == "Sync" && f.value == "yes");
            }
            _ => {}
        }
    }
    heard
}

/// Uniform xorshift numbers turned Gaussian.
fn noise(count: usize, rms: f32) -> Vec<f32> {
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut uniform = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        ((state >> 11) as f64 / (1u64 << 53) as f64).max(1e-12) as f32
    };
    (0..count)
        .map(|_| rms * (-2.0 * uniform().ln()).sqrt() * (std::f32::consts::TAU * uniform()).cos())
        .collect()
}

fn rms(v: &[f32]) -> f32 {
    (v.iter().map(|x| x * x).sum::<f32>() / v.len().max(1) as f32).sqrt()
}

fn add_noise(signal: &mut [f32], rms: f32) {
    let extra = noise(signal.len(), rms);
    for (s, n) in signal.iter_mut().zip(extra) {
        *s += n;
    }
}

/// Best correlation, over delay, of the 20 ms loudness contours of what was said
/// and what was decoded. The vocoder is parametric, so waveforms do not match.
fn envelope_match(said: &[f32], heard: &[f32]) -> f32 {
    let contour =
        |v: &[f32]| v.as_chunks::<160>().0.iter().map(|c| (rms(c) + 3e-3).ln()).collect::<Vec<f32>>();
    let (a, b) = (contour(said), contour(heard));
    let mut best = -1.0f32;
    for lag in -40i64..=60 {
        let pairs: Vec<(f32, f32)> = (0..a.len())
            .filter_map(|i| b.get(usize::try_from(i as i64 + lag).ok()?).map(|&y| (a[i], y)))
            .collect();
        if pairs.len() < a.len() / 2 {
            continue;
        }
        let n = pairs.len() as f32;
        let (mx, my) = pairs.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0 / n, s.1 + p.1 / n));
        let (mut xy, mut xx, mut yy) = (0.0, 0.0, 0.0);
        for (x, y) in pairs {
            xy += (x - mx) * (y - my);
            xx += (x - mx) * (x - mx);
            yy += (y - my) * (y - my);
        }
        best = best.max(xy / (xx * yy).sqrt().max(1e-9));
    }
    best
}

fn freedv(mode: Submode) -> FreeDvProvider {
    FreeDvProvider(mode, Sideband::Usb)
}

/// The signal as the engine would hand it over, with white noise giving `snr_db`
/// in a 3 kHz bandwidth.
fn over_the_air(signal: &[f32], snr_db: f32, level: f32) -> Vec<f32> {
    let mut air = resample(signal, 8_000, 48_000, 3_800.0);
    air.iter_mut().for_each(|v| *v *= level);
    let noise_rms = rms(&air) * (24_000.0f32 / 3_000.0).sqrt() / 10f32.powf(snr_db / 20.0);
    add_noise(&mut air, noise_rms);
    air
}

#[test]
fn freedv_modes_decode_their_own_speech_through_noise() {
    let said = speech();
    for (mode, snr) in
        [(Submode::D1600, 9.0), (Submode::D700C, 8.0), (Submode::D700D, 5.0), (Submode::D700E, 7.0)]
    {
        let provider = freedv(mode);
        let (signal, rate) = transmit(&provider, &said, &settings(&[]));
        assert_eq!(rate, 8_000);
        let heard = receive(&provider, &over_the_air(&signal, snr, 0.3), 48_000, &BTreeMap::new());
        let score = envelope_match(&said, &heard.audio);
        let got = heard.audio.len() as f32 / said.len() as f32;
        println!("{mode:?}: envelope {score:.2}, {got:.2} of the speech, text {:?}", heard.text);
        assert!(heard.synced, "{mode:?} never synchronised");
        assert!(got > 0.6, "{mode:?} decoded only {got:.2}");
        assert!(rms(&heard.audio) > 0.01, "{mode:?} is silent");
        assert!(score > 0.6, "{mode:?} envelope {score}");
        if mode != Submode::D700C {
            assert!(heard.text.contains(&format!("text: {CALL}\n")), "{mode:?} text {:?}", heard.text);
        }
    }
}

#[test]
fn noise_alone_produces_no_freedv_speech_or_text() {
    for mode in Submode::ALL {
        let heard = receive(&freedv(mode), &noise(8_000 * 20, 0.1), 8_000, &BTreeMap::new());
        assert!(heard.audio.is_empty(), "{mode:?}: {} samples from noise", heard.audio.len());
        assert!(heard.text.is_empty(), "{mode:?}: {:?}", heard.text);
    }
}

/// Fraction of the signal's power between two frequencies.
fn share(signal: &[f32], rate: u32, low: f64, high: f64) -> f64 {
    let analyzer = SpectrumAnalyzer::new(4_096);
    let (mut inside, mut all) = (0.0, 0.0);
    for end in (4_096..signal.len()).step_by(2_048) {
        for (bin, db) in analyzer.dbfs_ending_at(signal, end).iter().enumerate() {
            let power = 10f64.powf(f64::from(*db) / 10.0);
            let hz = bin as f64 * f64::from(rate) / 4_096.0;
            all += power;
            if hz >= low && hz <= high {
                inside += power;
            }
        }
    }
    inside / all
}

#[test]
fn freedv_stays_inside_the_band_it_declares() {
    for mode in Submode::ALL {
        let (signal, rate) = transmit(&freedv(mode), &speech(), &settings(&[]));
        let (low, high) = mode.audio_band();
        let inside = share(&signal, rate, low, high);
        println!("{mode:?}: {inside:.4} of the power in {low}-{high} Hz");
        assert!(inside > 0.98, "{mode:?}: {inside}");
        assert_eq!(freedv(mode).voice_band(), Some((low, high)));
        assert_eq!(FreeDvProvider(mode, Sideband::Lsb).voice_band(), Some((-high, -low)));
        assert!(signal.iter().all(|v| v.abs() <= 1.0));
    }
}

fn m17_heard(signal: &[f32], rate: u32, invert: f64) -> Heard {
    receive(&M17Provider, signal, rate, &settings(&[("invert", invert)]))
}

fn assert_voice(label: &str, said: &[f32], heard: &Heard, least: f32) {
    let score = envelope_match(said, &heard.audio);
    let got = heard.audio.len() as f32 / said.len() as f32;
    println!("{label}: envelope {score:.2}, {got:.2} of the speech, text {:?}", heard.text);
    assert!(heard.synced, "{label}: no sync");
    assert!(got > least && got < 1.1, "{label}: decoded {got}");
    assert!(score > 0.8, "{label}: envelope {score}");
}

#[test]
fn m17_decodes_speech_and_callsigns() {
    let said = speech();
    let (signal, rate) = transmit(&M17Provider, &said, &settings(&[("can", 3.0)]));
    assert_eq!(rate, 48_000);
    assert!(signal.iter().all(|v| v.abs() <= 0.8001));
    let header = format!("M17 voice: {CALL} to @ALL (CAN 3)\n");

    let clean = m17_heard(&signal, rate, 0.0);
    assert_voice("clean", &said, &clean, 0.95);
    assert_eq!(clean.text, header);

    // A weaker, offset and noisy discriminator, as after a real FM receiver.
    let mut rough: Vec<f32> = signal.iter().map(|v| v * 0.15 + 0.04).collect();
    add_noise(&mut rough, rms(&signal) * 0.15 * 0.3);
    let heard = m17_heard(&rough, rate, 0.0);
    assert_voice("noisy", &said, &heard, 0.95);
    assert_eq!(heard.text, header);

    let upside_down: Vec<f32> = signal.iter().map(|v| -v).collect();
    let heard = m17_heard(&upside_down, rate, 1.0);
    assert_voice("inverted", &said, &heard, 0.95);
    assert!(m17_heard(&upside_down, rate, 0.0).audio.is_empty());

    // Other capture rates, and a sound card whose clock is 100 ppm off.
    for other in [24_000u32, 44_100] {
        let heard = m17_heard(&resample(&signal, rate, other, 9_000.0), other, 0.0);
        assert_voice(&format!("{other} Hz"), &said, &heard, 0.95);
    }
    let skewed = resample(&signal, 48_000, 48_005, 9_000.0);
    assert_voice("clock skew", &said, &m17_heard(&skewed, 48_000, 0.0), 0.95);
}

#[test]
fn m17_late_entry_learns_the_callsign_from_the_link_channel() {
    let said = speech();
    let (signal, rate) = transmit(&M17Provider, &said, &settings(&[]));
    // Past the preamble, the link setup frame and part of the stream.
    let heard = m17_heard(&signal[rate as usize..], rate, 0.0);
    assert_eq!(heard.text, format!("M17 voice: {CALL} to @ALL (CAN 0)\n"));
    assert!(heard.audio.len() > said.len() * 7 / 10, "{}", heard.audio.len());
}

#[test]
fn m17_reports_each_transmission_and_noise_gives_nothing() {
    let (one, rate) = transmit(&M17Provider, &speech()[..16_000], &settings(&[]));
    let mut twice = one.clone();
    twice.extend(noise(48_000, 0.2));
    twice.extend(&one);
    assert_eq!(m17_heard(&twice, rate, 0.0).text.matches(CALL).count(), 2);

    let nothing = m17_heard(&noise(48_000 * 30, 0.2), 48_000, 0.0);
    assert!(nothing.audio.is_empty() && nothing.text.is_empty() && !nothing.synced);
}

#[test]
fn m17_will_not_transmit_without_a_callsign() {
    assert!(M17Provider.voice_modulator(&BTreeMap::new()).is_none());
}

#[test]
fn manifests_are_distinct_and_offer_voice() {
    let manifests: Vec<_> = providers().iter().map(|p| p.manifest()).collect();
    let ids: std::collections::BTreeSet<_> = manifests.iter().map(|m| m.id.clone()).collect();
    assert_eq!(ids.len(), manifests.len());
    for m in manifests {
        assert!(m.capabilities.iter().any(|c| c == "digital_voice"), "{}", m.id);
        assert!(!m.frequencies.is_empty() && !m.radio_mode.is_empty());
    }
}
