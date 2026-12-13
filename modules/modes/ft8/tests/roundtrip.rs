//! Self-consistency only: ft8_lib packs and unpacks both sides, so this does
//! NOT show interoperability. It does check our GFSK synthesis and timing.

use shackstack_mode_ft8::{decode, encode, synthesize, Calls};

fn noisy_slot(message: &str, ft4: bool, hz: f64) -> Vec<f32> {
    let (_, tones) = encode(message, ft4).expect("encodes");
    let audio = synthesize(&tones, ft4, hz, 12_000);
    let slot = if ft4 { 90_000 } else { 180_000 };
    let mut state = 7u32;
    let mut out: Vec<f32> = (0..slot)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((state >> 16) as f32 / 65_536.0 - 0.5) * 0.2
        })
        .collect();
    for (i, s) in audio.iter().enumerate() {
        out[6000 + i] += s * 0.2;
    }
    out
}

#[test]
fn generated_audio_decodes_at_the_right_frequency_and_time() {
    for (ft4, nominal) in [(false, 0.66f32), (true, 0.55)] {
        for message in ["CQ N0XYZ AA00", "N0XYZ N1AAA -12", "N1AAA N0XYZ R-07", "N0XYZ N1AAA RR73"] {
            let got = decode(&noisy_slot(message, ft4, 1200.0), 12_000, ft4, &mut Calls::new()).unwrap();
            assert_eq!(got.len(), 1, "{message} ft4={ft4}: {got:?}");
            assert_eq!(got[0].message, message);
            assert!((got[0].freq_hz - 1200.0).abs() < 7.0, "{}", got[0].freq_hz);
            assert!((got[0].time_s - nominal).abs() < 0.1, "ft4={ft4} dt {}", got[0].time_s - nominal);
        }
    }
}

#[test]
fn unsendable_text_is_refused() {
    for bad in ["THIS MESSAGE IS FAR TOO LONG TO SEND", "héllo", "A\nB", ""] {
        assert!(encode(bad, false).is_none_or(|(c, _)| c.is_empty()), "{bad:?}");
    }
}

/// The contest forms must survive the air, not only the packer.
#[test]
fn contest_messages_are_sent_and_read_back() {
    for text in ["CQ TEST N0AAA AA00", "N0AAA N1BBB R BB11", "N0AAA N1BBB BB11", "N0AAA N1BBB RR73"] {
        for ft4 in [false, true] {
            let (canonical, tones) = shackstack_mode_ft8::encode(text, ft4).expect(text);
            assert_eq!(canonical, text);
            let slot = if ft4 { 7 } else { 15 };
            let mut samples = vec![0.0; 6000];
            samples.extend(shackstack_mode_ft8::synthesize(&tones, ft4, 1500.0, 12_000));
            samples.resize(12_000 * slot, 0.0);
            // A little noise, so the decoder has a floor to measure.
            let mut noise = 12_345u32;
            for s in &mut samples {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *s += ((noise >> 16) as f32 / 65_536.0 - 0.5) * 0.01;
            }
            let mut calls = shackstack_mode_ft8::Calls::new();
            let found = shackstack_mode_ft8::decode(&samples, 12_000, ft4, &mut calls).unwrap();
            assert!(found.iter().any(|d| d.message == text), "{text} ft4={ft4}: {found:?}");
        }
    }
}
