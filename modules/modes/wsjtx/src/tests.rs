use super::*;
use crate::session::decode;

/// A period of faint noise with the mode's own transmission in its place.
fn period(mode: &'static Mode, message: &str) -> (Vec<f32>, String) {
    let kind = mode.kind;
    let sent = synth::prepare(kind, message, 1500.0, 12_000).unwrap();
    let mut seed = 1u32;
    let mut audio: Vec<f32> = (0..kind.period_s() * 12_000)
        .map(|_| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            ((seed >> 16) as f32 / 32_768.0 - 1.0) * 0.02
        })
        .collect();
    let start = (kind.start_s() * 12_000.0) as usize;
    for (a, s) in audio.iter_mut().skip(start).zip(&sent.samples) {
        *a += s * 0.2;
    }
    (audio, sent.message)
}

fn message_for(kind: Kind) -> &'static str {
    match kind {
        Kind::Wspr | Kind::Fst4w { .. } => "K1ABC FN42 30",
        _ => "CQ N0CAL FN42",
    }
}

fn decodes(mode: &'static Mode, message: &str) -> bool {
    let (mut audio, sent) = period(mode, message);
    audio.truncate((mode.kind.decode_after_s() * 12_000.0) as usize);
    let found = decode(mode.kind, &audio, 12_000, 1500.0).unwrap();
    println!("{:<10} {found:?}", mode.name);
    found.iter().any(|d| d.message.contains(&sent))
}

fn mode(id: &str) -> &'static Mode {
    MODES.iter().find(|m| m.id == id).unwrap()
}

/// WSJT-X's decoder on audio built from WSJT-X's symbols by our synthesiser:
/// proves the pieces are joined correctly, not that it works over the air.
#[test]
fn every_mode_decodes_what_it_sends() {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failed = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(mode) = MODES.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    if !decodes(mode, message_for(mode.kind)) {
                        failed.lock().unwrap().push(mode.name);
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap();
    assert!(failed.is_empty(), "did not decode: {failed:?}");
}

#[test]
fn a_live_decode_arrives_before_the_period_ends() {
    let mode = mode("q65-15a");
    let (audio, message) = period(mode, message_for(mode.kind));
    let (tx, rx) = std::sync::mpsc::sync_channel(64);
    let mut config = SessionConfig::new(12_000, 1500.0);
    config.utc_origin_s = Some(30.0);
    let mut session = WsjtxProvider(mode).create(config, Sink::new(0, tx)).unwrap();
    // All but the last half second of the period, and the source stays open.
    for (i, block) in audio[..174_000].chunks(1200).enumerate() {
        session.process(block, i as f64 * 0.1);
    }
    let began = std::time::Instant::now();
    let found = loop {
        session.process(&[], 14.5);
        if let Ok(t) = rx.try_recv() {
            break t;
        }
        assert!(began.elapsed().as_secs() < 60, "no decode: {:?}", session.fault());
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert!(found.at_s < 15.0);
    assert!(matches!(found.output, Output::Decode { message: m, .. } if m == message));
    // The rest of the period does not decode it again.
    session.process(&audio[174_000..], 14.5);
    session.source_ended(15.0);
    assert!(rx.try_recv().is_err());
}

/// Contest forms sent as typed text go through WSJT-X's packing and decoders.
#[test]
fn contest_messages_are_carried_as_written() {
    let messages = [
        "CQ TEST K1ABC FN42",
        "K1ABC W9XYZ R FN42",
        "K1ABC W9XYZ 6A EMA",
        "K1ABC W9XYZ R 17B DX",
        "K1ABC W9XYZ 579 MA",
        "TU; K1ABC W9XYZ R 559 0013",
    ];
    for id in ["q65-15a", "msk144", "fst4-60"] {
        for message in messages {
            // WSJT-X's MSK144 decoder drops the Field Day and RTTY Roundup
            // message types, so only the grid forms get through there.
            let dropped = id == "msk144" && !message.ends_with("FN42");
            assert_eq!(decodes(mode(id), message), !dropped, "{id}: {message}");
        }
        // EU VHF sends both calls as hashes. They are sent whole, but the
        // decoder has not been told them, so it prints neither.
        let (audio, _) = period(mode(id), "<PA9XYZ> <G4ABC/P> R 570123 IO91NP");
        let found = decode(mode(id).kind, &audio, 12_000, 1500.0).unwrap();
        assert!(found.iter().any(|d| d.message == "<...> <...> R 570123 IO91NP"), "{id}: {found:?}");
    }
}

#[test]
fn long_transmissions_state_their_bound_and_longer_ones_are_refused() {
    for mode in MODES {
        let provider = WsjtxProvider(mode);
        let signal = mode.kind.signal_s();
        let manifest = provider.manifest();
        let transmits = manifest.capabilities.iter().any(|c| c == "transmit");
        assert_eq!(transmits, signal <= 300.0, "{}", mode.name);
        match provider.max_transmit_s() {
            Some(limit) => assert!(limit >= signal && limit <= 300.0 && signal > 60.0, "{}", mode.name),
            None => assert!(!transmits || signal <= 60.0, "{}", mode.name),
        }
        let one_way = matches!(mode.kind, Kind::Wspr | Kind::Fst4w { .. });
        let exchange = provider.exchange("N0AAA", "AA00", None);
        assert_eq!(exchange.is_some(), transmits && !one_way, "{}", mode.name);
    }
    let refused =
        WsjtxProvider(mode("fst4-900")).prepare("CQ N0CAL FN42", 1500.0, 12_000, &Default::default());
    assert!(refused.is_err());
}

/// Block by block at a sound-card rate, as the station feeds a session.
#[test]
fn a_session_decodes_each_utc_period_from_sound_card_audio() {
    let mode = mode("q65-15a");
    let (audio, message) = period(mode, message_for(mode.kind));
    // To 48 kHz by repetition: crude, and the images are far above the band.
    let audio: Vec<f32> = audio.iter().flat_map(|&v| [v; 4]).collect();
    let (tx, rx) = std::sync::mpsc::sync_channel(64);
    let mut config = SessionConfig::new(48_000, 1500.0);
    config.utc_origin_s = Some(30.0);
    let mut session = WsjtxProvider(mode).create(config, Sink::new(0, tx)).unwrap();
    for (i, block) in audio.chunks(4800).enumerate() {
        session.process(block, i as f64 * 0.1);
    }
    session.source_ended(15.0);
    let found: Vec<_> = rx
        .try_iter()
        .filter_map(|t| match t.output {
            Output::Decode { utc, message, .. } => Some((utc, message)),
            _ => None,
        })
        .collect();
    assert_eq!(found, [(Some("000030".to_string()), message)]);
    assert_eq!(session.fault(), None);
}
