use crate::assembly::{Assembler, Message};
use crate::varicode::{self, Content};
use crate::{ffi, synth, Js8Provider, Submode, SUBMODES};
use shackstack_domain::module::*;
use std::sync::mpsc::{sync_channel, Receiver};

/// Tones printed by JS8Call's original Fortran encoder, `lib/js8/genjs8.f90`,
/// built with gfortran: frame, Costas set, frame type, the 79 tones.
const GENJS8: [(&str, u8, u8, &str); 8] = [
    ("0123456789AB", 1, 2, "4256130015127277165132113243223175214256130000102030405060710111213240304256130"),
    ("0123456789AB", 2, 3, "0623541243777631024715033252771501441502364000102030405060710111213360222506413"),
    ("HELLOworld-+", 1, 3, "4256130551564163435716303221065515334256130211625253072626557477677317224256130"),
    ("HELLOworld-+", 2, 4, "0623541463014541532152261653634305471502364211625253072626557477677417422506413"),
    ("zzzzzzzzzzzz", 1, 4, "4256130767023761420507273103555421664256130757575757575757575757575430044256130"),
    ("zzzzzzzzzzzz", 2, 5, "0623541531673327561320353112007055031502364757575757575757575757575510162506413"),
    ("KN4CRDnYz-04", 1, 5, "4256130635004232765267503713021544604256130242704143315614275760004537704256130"),
    ("KN4CRDnYz-04", 2, 6, "0623541375245742443767331652570363231502364242704143315614275760004657462506413"),
];

#[test]
fn tones_match_the_fortran_reference_encoder() {
    for (frame, costas, kind, expected) in GENJS8 {
        let tones = ffi::tones(kind, costas == 2, frame).unwrap();
        let tones: String = tones.iter().map(|t| char::from(b'0' + t)).collect();
        assert_eq!(tones, expected, "{frame} {costas} {kind}");
    }
}

fn heard(line: &str, fast: bool) -> Vec<Message> {
    let mode = &SUBMODES[usize::from(fast)];
    let frames = synth::frames(mode, line).unwrap();
    let mut a = Assembler::new(f64::from(mode.period_s), mode.tolerance_hz);
    frames
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let content = varicode::unpack(&f.text, f.bits).expect("own frame unpacks");
            a.frame(i as f64 * f64::from(mode.period_s), 1500.0, f.bits, &content)
        })
        .collect()
}

#[test]
fn directed_messages_survive_fragmentation() {
    let cases = [
        ("K1ABC SNR?", "K1ABC", "SNR?"),
        ("K1ABC SNR -05", "K1ABC", "SNR -05"),
        ("K1ABC HEARTBEAT SNR +12", "K1ABC", "HEARTBEAT SNR +12"),
        ("K1ABC GRID?", "K1ABC", "GRID?"),
        ("K1ABC GRID AA00", "K1ABC", "GRID AA00"),
        ("K1ABC INFO?", "K1ABC", "INFO?"),
        ("K1ABC STATUS?", "K1ABC", "STATUS?"),
        ("K1ABC HEARING?", "K1ABC", "HEARING?"),
        ("K1ABC ACK", "K1ABC", "ACK"),
        ("K1ABC 73", "K1ABC", "73"),
        ("@ALLCALL QUERY CALL K2XYZ?", "@ALLCALL", "QUERY CALL K2XYZ?"),
        (
            "K1ABC MSG THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG 0123456789",
            "K1ABC",
            "MSG THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG 0123456789",
        ),
        ("K1ABC MSG TO:K2XYZ SEE YOU AT 1800Z", "K1ABC", "MSG TO: K2XYZ SEE YOU AT 1800Z"),
        ("K1ABC>K2XYZ HELLO THERE", "K1ABC", "> K2XYZ HELLO THERE"),
        ("K1ABC QUERY MSGS", "K1ABC", "QUERY MSGS"),
        ("K1ABC QUERY MSG 3", "K1ABC", "QUERY MSG 3"),
        (
            "@EMCOMM NET STARTS NOW, ALL STATIONS CHECK IN.",
            "@EMCOMM",
            "NET STARTS NOW, ALL STATIONS CHECK IN.",
        ),
        ("@MYGROUP HELLO", "@MYGROUP", "HELLO"),
        ("K1ABC/P HELLO", "K1ABC/P", "HELLO"),
        ("KP4/K1ABC SNR +03", "KP4/K1ABC", "SNR +03"),
        ("KP4/K1ABC MSG COMPOUND CALLS WORK", "KP4/K1ABC", "MSG COMPOUND CALLS WORK"),
    ];
    for fast in [false, true] {
        for (line, to, body) in cases {
            let got = heard(&format!("N0CALL: {line}"), fast);
            assert_eq!(got.len(), 1, "{line} fast={fast} {got:?}");
            assert_eq!((got[0].from.as_str(), got[0].to.as_str()), ("N0CALL", to), "{line}");
            assert_eq!(got[0].body, body, "{line} fast={fast}");
        }
        // Standard callsigns both ways fit the command in one frame; the other
        // cases above send N0CALL, which JS8 treats as compound.
        let got = heard("K1ABC: W1AW GRID?", fast);
        assert_eq!((got[0].from.as_str(), got[0].to.as_str(), got[0].frames), ("K1ABC", "W1AW", 1));
        // A compound sender is named in a frame of its own.
        let got = heard("VE3/N0CALL: K1ABC HELLO FROM ABROAD", fast);
        assert_eq!((got[0].from.as_str(), got[0].body.as_str()), ("VE3/N0CALL", "HELLO FROM ABROAD"));
    }
}

#[test]
fn free_text_carries_the_callsign() {
    for fast in [false, true] {
        let got = heard("N0CALL: just some words, 5 by 9 (ok?) @ home", fast);
        assert_eq!(got[0].from, "N0CALL");
        assert_eq!(got[0].to, "");
        assert_eq!(got[0].body, "JUST SOME WORDS, 5 BY 9 (OK?) @ HOME");
        assert!(got[0].frames > 1);
    }
}

fn contents(line: &str) -> Vec<Content> {
    let frames = synth::frames(&SUBMODES[0], line).unwrap();
    frames.iter().map(|f| varicode::unpack(&f.text, f.bits).unwrap()).collect()
}

#[test]
fn beacons_round_trip() {
    for (line, cq, grid) in [
        ("N0CALL: CQ CQ CQ FN31", Some("CQ CQ CQ"), "FN31"),
        ("N0CALL: @ALLCALL CQ DX AA00", Some("CQ DX"), "AA00"),
        ("N0CALL: CQ", Some("CQ"), ""),
        ("N0CALL: HB EM73", None, "EM73"),
        ("N0CALL: @ALLCALL HB", None, ""),
        ("N0CALL: @HB HEARTBEAT RR99", None, "RR99"),
    ] {
        assert_eq!(
            contents(line),
            [Content::Beacon { call: "N0CALL".into(), cq, grid: grid.into() }],
            "{line}"
        );
    }
    assert_eq!(varicode::grid_centre("FN31"), Some((41.5, -73.0)));
}

#[test]
fn a_damaged_or_incomplete_message_is_not_reported() {
    let mode = &SUBMODES[1];
    let frames =
        synth::frames(mode, "N0CALL: K1ABC MSG THE QUICK BROWN FOX JUMPS OVER THE LAZY DOG").unwrap();
    assert!(frames.len() > 3);
    for lost in 0..frames.len() {
        let mut a = Assembler::new(10.0, 16.0);
        let got: Vec<_> = frames
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != lost)
            .filter_map(|(i, f)| a.frame(i as f64 * 10.0, 900.0, f.bits, &varicode::unpack(&f.text, f.bits)?))
            .collect();
        assert!(got.is_empty(), "lost {lost}: {got:?}");
    }
}

/// CRC-16/KERMIT of "123456789" is 0x2189 (the catalogue's check value).
#[test]
fn checksum_is_kermit_in_base_41() {
    let n = 0x2189;
    let alphabet: Vec<char> = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ+-./?".chars().collect();
    let expected: String = [n / 1681, n % 1681 / 41, n % 41].iter().map(|&i| alphabet[i]).collect();
    assert_eq!(varicode::checksum16("123456789"), expected);
}

#[test]
fn bad_input_is_refused() {
    let provider = Js8Provider(&SUBMODES[0]);
    let prepare = |m: &str| provider.prepare(m, 1500.0, 12_000, &Default::default());
    for line in ["", "HELLO", "N0CALL:", "@ALLCALL: HI", "N0CALL: caf\u{e9}", "N0CALL: `K1ABC"] {
        assert!(prepare(line).is_err(), "{line:?}");
    }
    let long = format!("N0CALL: K1ABC {}", "LONG MESSAGE ".repeat(60));
    assert!(prepare(&long).unwrap_err().0.contains("frames"));
    assert!(provider.prepare("N0CALL: CQ", 5990.0, 12_000, &Default::default()).is_err());
}

const SEED: u32 = 0x1234_5678;

fn noise(audio: &mut [f32], level: f32, seed: u32) {
    let mut x = seed;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as f32 / u32::MAX as f32 - 0.5
    };
    for v in audio {
        // Sum of uniforms: near enough to Gaussian, unit variance.
        let g: f32 = (0..12).map(|_| next()).sum();
        *v = *v * 0.1 + g * level;
    }
}

fn run(mode: &'static Submode, audio: &[f32], rate: u32) -> Vec<Output> {
    let (tx, rx): (_, Receiver<Tagged>) = sync_channel(256);
    let mut config = SessionConfig::new(rate, 1200.0);
    config.utc_origin_s = Some(0.0);
    let mut session = Js8Provider(mode).create(config, Sink::new(1, tx)).unwrap();
    for (i, block) in audio.chunks(4096).enumerate() {
        session.process(block, (i * 4096) as f64 / f64::from(rate));
    }
    session.source_ended(audio.len() as f64 / f64::from(rate));
    assert_eq!(session.fault(), None);
    rx.try_iter().map(|t| t.output).collect()
}

/// Prepares a line, delays it into its slot, adds noise and decodes it.
fn over_the_air(
    mode: &'static Submode,
    line: &str,
    hz: f64,
    rate: u32,
    level: f32,
    seed: u32,
) -> Vec<Output> {
    let p = Js8Provider(mode).prepare(line, hz, rate, &Default::default()).unwrap();
    assert!(p.samples.len() as f64 / f64::from(rate) <= 300.0);
    let mut audio = vec![0.0; (p.start_offset_s * f64::from(rate)) as usize];
    audio.extend(&p.samples);
    let period = (mode.period_s * rate) as usize;
    audio.resize(audio.len().div_ceil(period) * period, 0.0);
    noise(&mut audio, level, seed);
    run(mode, &audio, rate)
}

fn messages(out: &[Output]) -> Vec<(&str, &str, &str)> {
    out.iter()
        .filter_map(|o| match o {
            Output::Message { from, to, body, transport, .. } if transport == "js8" => {
                Some((from.as_str(), to.as_str(), body.as_str()))
            }
            _ => None,
        })
        .collect()
}

/// Signal amplitude 0.08 peak and noise of standard deviation 0.1 over 6 kHz:
/// about -1 dB in 2500 Hz.
#[test]
fn every_speed_decodes_its_own_audio_in_noise() {
    for mode in &SUBMODES {
        let out = over_the_air(mode, "K1ABC: W1AW SNR -07", 1234.0, 12_000, 0.1, SEED);
        let rows: Vec<_> = out
            .iter()
            .filter_map(|o| match o {
                Output::Decode { message, freq_hz, dt_s, snr_db, utc, .. } => {
                    Some((message.clone(), *freq_hz, *dt_s, *snr_db, utc.clone()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(rows.len(), 1, "{}: {out:?}", mode.name);
        let (message, freq, dt, snr, utc) = &rows[0];
        assert_eq!(message, "K1ABC: W1AW SNR -07 ♢", "{}", mode.name);
        assert!((f64::from(*freq) - 1234.0).abs() < mode.spacing_hz(), "{} {freq}", mode.name);
        assert!(dt.abs() < 0.2, "{} {dt}", mode.name);
        // JS8Call's SNR figure is its own estimate, well below true at some speeds.
        assert!((-30.0..=10.0).contains(&snr.unwrap()), "{} {snr:?}", mode.name);
        assert_eq!(utc.as_deref(), Some("000000"));
        assert_eq!(messages(&out), [("K1ABC", "W1AW", "SNR -07")]);
    }
}

#[test]
fn a_multi_frame_message_is_reassembled_from_audio() {
    let line = "N0CALL: K1ABC MSG MEET AT THE REPEATER SITE ON SATURDAY";
    for mode in &SUBMODES[..2] {
        let out = over_the_air(mode, line, 900.0, 48_000, 0.1, SEED);
        assert_eq!(
            messages(&out),
            [("N0CALL", "K1ABC", "MSG MEET AT THE REPEATER SITE ON SATURDAY")],
            "{out:?}"
        );
    }
}

#[test]
fn a_heartbeat_gives_a_caller_and_a_position() {
    let out = over_the_air(&SUBMODES[0], "N0CALL: HB FN31", 700.0, 12_000, 0.1, SEED);
    assert!(
        out.iter().any(|o| matches!(o, Output::Decode { caller: Some(c), .. } if c == "N0CALL")),
        "{out:?}"
    );
    assert!(out.contains(&Output::Position { station: "N0CALL".into(), lat: 41.5, lon: -73.0 }));
    // Passed to the assistant, which may acknowledge it; no one's inbox takes it.
    assert_eq!(messages(&out), [("N0CALL", "@HB", "HEARTBEAT FN31")]);
}

#[test]
fn noise_and_silence_decode_nothing() {
    for mode in &SUBMODES {
        let mut audio = vec![0.0; (mode.period_s * 12_000) as usize];
        assert!(run(mode, &audio, 12_000).is_empty());
        noise(&mut audio, 0.1, SEED);
        assert!(run(mode, &audio, 12_000).is_empty(), "{}", mode.name);
    }
}

#[test]
fn manifests_are_slotted_data_modes() {
    for p in crate::providers() {
        let m = p.manifest();
        assert_eq!((m.radio_mode.as_str(), m.view), ("data-usb", ViewKind::Decodes));
        assert!(m.capabilities.iter().any(|c| c == "slotted") && m.period_s.is_some());
        assert_eq!(p.max_transmit_s(), Some(300.0));
        assert!(m.frequencies.contains(&7_078_000));
    }
}

#[test]
#[ignore = "counts decodes over 20 noise seeds at several levels"]
fn sensitivity() {
    for mode in &SUBMODES {
        for level in [0.1, 0.2, 0.3, 0.4, 0.6, 0.8, 1.0, 1.2] {
            let decoded = (1..=20u32)
                .filter(|n| {
                    let seed = n.wrapping_mul(0x9E37_79B9);
                    !messages(&over_the_air(mode, "K1ABC: W1AW SNR -07", 1234.0, 12_000, level, seed))
                        .is_empty()
                })
                .count();
            // Amplitude 0.08 against noise of `level` over 6 kHz.
            let snr = 10.0 * (0.0032 / (level * level * 2500.0 / 6000.0)).log10();
            println!("{} {snr:.1} dB {decoded}/20", mode.name);
        }
    }
}
