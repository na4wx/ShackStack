//! Voice to text through the station. The test that recognises speech needs a
//! downloaded model: `SHACKSTACK_MODEL=/path/ggml-base.en.bin cargo test -- --ignored`

use shackstack_domain::protocol::{Command, Reply};
use shackstack_domain::transcript::Transcription;
use shackstack_engine::{Registry, Station};
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn station(name: &str) -> (Station, PathBuf) {
    let dir = std::env::temp_dir().join(format!("shackstack-text-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let registry = Registry::new(shackstack_builtins::providers()).unwrap();
    let mut s = Station::new(registry, dir.clone(), dir.join("none")).unwrap();
    s.handle(Command::SelectModule { id: "shackstack.mode.usb".into() }).unwrap();
    (s, dir)
}

fn state(s: &mut Station) -> Transcription {
    let Reply::Transcription(t) = s.handle(Command::Transcription).unwrap() else { panic!() };
    t
}

#[test]
fn nothing_is_on_until_a_model_has_been_downloaded() {
    let (mut s, dir) = station("off");
    let t = state(&mut s);
    assert!(!t.enabled && t.download.is_none() && t.models.iter().all(|m| !m.installed));
    let on = Command::SetTranscription { enabled: true, model: "base.en".into() };
    assert!(s.handle(on).unwrap_err().message.contains("Download"));
    let unknown = Command::DownloadSpeechModel { id: "../x".into() };
    assert!(s.handle(unknown).is_err());
    assert!(!dir.join("models").exists(), "nothing was fetched");
    std::fs::remove_dir_all(dir).ok();
}

#[test]
#[ignore = "needs a downloaded speech model"]
fn speech_on_a_voice_mode_is_written_out() {
    let model = std::env::var("SHACKSTACK_MODEL").expect("SHACKSTACK_MODEL");
    let (mut s, dir) = station("speech");
    std::fs::create_dir_all(dir.join("models")).unwrap();
    std::fs::copy(&model, dir.join("models/ggml-base.en.bin")).unwrap();
    s.handle(Command::SetTranscription { enabled: true, model: "base.en".into() }).unwrap();

    let raw = std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../modules/modes/digital-voice/tests/fixtures/hts1a.raw"),
    )
    .unwrap();
    let mut audio = vec![0.0f32; 8_000];
    audio
        .extend(raw.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32768.0));
    audio.extend(vec![0.0; 12_000]);
    let wav = dir.join("speech.wav");
    shackstack_dsp::save_wav(&wav, &audio, 8_000).unwrap();
    s.handle(Command::OpenFile { path: wav.to_string_lossy().into_owned() }).unwrap();
    s.handle(Command::Play).unwrap();

    let end = Instant::now() + Duration::from_secs(120);
    let lines = loop {
        s.tick(0.1);
        let t = state(&mut s);
        if !t.lines.is_empty() {
            break t.lines;
        }
        assert!(Instant::now() < end, "no transcript; {:?}", t.error);
        std::thread::sleep(Duration::from_millis(10));
    };
    println!("{} {}", lines[0].time, lines[0].text);
    assert!(lines[0].text.to_lowercase().contains("navy"), "{lines:?}");
    std::fs::remove_dir_all(dir).ok();
}
