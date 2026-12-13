//! Recordings and bookmarks, in temporary directories.

use chrono::{TimeZone, Utc};
use shackstack_sdr::*;
use std::path::PathBuf;

struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("shackstack-sdr-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn samples(n: usize) -> Vec<Complex32> {
    (0..n).map(|i| Complex32::new((i as f32 * 0.1).cos(), (i as f32 * 0.1).sin()) * 0.8).collect()
}

fn read_all(reader: &mut IqReader) -> (Vec<Complex32>, Vec<Read>) {
    let (mut out, mut reads) = (Vec::new(), Vec::new());
    loop {
        let read = reader.read(&mut out, 300).unwrap();
        reads.push(read);
        if read.end {
            return (out, reads);
        }
    }
}

fn close(a: &[Complex32], b: &[Complex32], tolerance: f32) {
    assert_eq!(a.len(), b.len());
    assert!(a.iter().zip(b).all(|(a, b)| (a - b).norm() <= tolerance));
}

#[test]
fn sigmf_round_trip_keeps_metadata_gaps_and_retunes() {
    let temp = Temp::new("sigmf");
    let input = samples(1_000);
    for (format, tolerance) in
        [(IqFormat::Cu8, 0.012), (IqFormat::Ci8, 0.012), (IqFormat::Ci16, 1e-4), (IqFormat::Cf32, 0.0)]
    {
        let meta = RecordingMeta {
            sample_rate: 250_000.0,
            center_hz: Some(14_074_000.0),
            start: Some(Utc.with_ymd_and_hms(2026, 12, 13, 1, 2, 3).unwrap()),
            clock: Some("system".into()),
            gain_db: Some(20.7),
            ppm: Some(1.0),
            mode: Some("usb".into()),
            hardware: Some("RTL-SDR".into()),
        };
        let base = temp.0.join(format.datatype());
        let mut writer = IqWriter::create(&base, format, &meta).unwrap();
        writer.write(&input[..400]).unwrap();
        writer.mark(5_000, Some(7_074_000.0)).unwrap();
        writer.write(&input[400..]).unwrap();
        let path = writer.finish().unwrap();
        assert!(IqWriter::create(&base, format, &meta).is_err(), "overwrote a recording");

        let mut reader = IqReader::open(&path).unwrap();
        assert_eq!(reader.recording().meta, meta);
        assert_eq!(reader.recording().samples, 1_000);
        assert!(!reader.recording().truncated);
        let data = std::fs::metadata(path.with_extension("sigmf-data")).unwrap().len();
        assert_eq!(data, estimate_bytes(250_000.0, format, 0.004));
        let (out, reads) = read_all(&mut reader);
        close(&out, &input, tolerance);
        assert_eq!(reads[0].center_hz, Some(14_074_000.0));
        assert_eq!(reads[1].samples, 100, "read ran past the retune");
        assert_eq!((reads[2].lost_before, reads[2].discontinuity), (5_000, true));
        assert_eq!(reads[2].center_hz, Some(7_074_000.0));

        reader.seek(990).unwrap();
        let mut rest = Vec::new();
        let read = reader.read(&mut rest, 300).unwrap();
        assert!(read.discontinuity && read.end);
        close(&rest, &input[990..], tolerance);
    }
}

#[test]
fn iq_wav_round_trip_and_center_from_the_name() {
    let temp = Temp::new("wav");
    let input = samples(500);
    let path = temp.0.join("SDR_20261213_14074kHz_IQ.wav");
    let mut writer = WavIqWriter::create(&path, 48_000).unwrap();
    writer.write(&input).unwrap();
    writer.finish().unwrap();
    let mut reader = IqReader::open(&path).unwrap();
    assert_eq!(reader.info().center_hz, Some(14_074_000.0));
    assert_eq!(reader.info().sample_rate, 48_000.0);
    close(&read_all(&mut reader).0, &input, 1e-4);

    let plain = temp.0.join("plain.wav");
    WavIqWriter::create(&plain, 48_000).unwrap().finish().unwrap();
    assert_eq!(IqReader::open(&plain).unwrap().info().center_hz, None);
}

#[test]
fn bookmarks_work_on_audio_and_iq_and_keep_foreign_fields() {
    let temp = Temp::new("marks");
    let audio = temp.0.join("qso.wav");
    shackstack_dsp::save_wav(&audio, &[0.1; 800], 8_000).unwrap();
    let mut marks = Bookmarks::open(&audio).unwrap();
    assert!(marks.list().is_empty() && !sidecar_path(&audio).exists());
    let later = Bookmark { sample_start: 500, label: "73".into(), ..Bookmark::default() };
    let first = Bookmark {
        sample_start: 10,
        sample_count: Some(100),
        label: "N0CALL".into(),
        comment: Some("weak".into()),
        freq_hz: Some((14_074_000.0, 14_077_000.0)),
    };
    marks.add(&later).unwrap();
    marks.add(&first).unwrap();
    assert_eq!(Bookmarks::open(&audio).unwrap().list(), [first, later.clone()]);
    marks.remove(0).unwrap();
    assert!(marks.remove(5).is_err());
    assert_eq!(Bookmarks::open(&audio).unwrap().list(), [later]);
    assert!(IqReader::open(&sidecar_path(&audio)).is_err(), "mono audio is not IQ");

    let base = temp.0.join("iq");
    let meta = RecordingMeta { sample_rate: 48_000.0, ..RecordingMeta::default() };
    let mut writer = IqWriter::create(&base, IqFormat::Ci16, &meta).unwrap();
    writer.write(&samples(100)).unwrap();
    let meta_path = temp.0.join("iq.sigmf-meta");
    // Added while the recording is still running: kept when it finishes.
    let mut doc: serde_json::Value = serde_json::from_slice(&std::fs::read(&meta_path).unwrap()).unwrap();
    doc["annotations"] = serde_json::json!([{"core:sample_start": 5, "core:label": "x", "other:field": 1}]);
    std::fs::write(&meta_path, doc.to_string()).unwrap();
    writer.finish().unwrap();
    let mut marks = Bookmarks::open(&temp.0.join("iq.sigmf-data")).unwrap();
    marks.add(&Bookmark { sample_start: 50, ..Bookmark::default() }).unwrap();
    assert!(std::fs::read_to_string(&meta_path).unwrap().contains("other:field"));
    assert_eq!(marks.list().len(), 2);
}

#[test]
fn hostile_or_unusable_metadata_is_refused() {
    let temp = Temp::new("bad");
    let path = temp.0.join("x.sigmf-meta");
    for global in [
        r#"{"core:datatype":"cf32_le","core:sample_rate":48000,"core:dataset":"../../etc/passwd"}"#,
        r#"{"core:datatype":"ri16_le","core:sample_rate":48000}"#,
        r#"{"core:datatype":"cf32_le","core:sample_rate":0}"#,
    ] {
        std::fs::write(&path, format!(r#"{{"global":{global}}}"#)).unwrap();
        std::fs::write(temp.0.join("x.sigmf-data"), [0u8; 16]).unwrap();
        assert!(IqReader::open(&path).is_err(), "{global}");
    }
}

#[test]
fn estimate_is_rate_times_width_times_time() {
    assert_eq!(estimate_bytes(2_400_000.0, IqFormat::Cu8, 3_600.0), 17_280_000_000);
    assert_eq!(estimate_bytes(48_000.0, IqFormat::Cf32, 1.0), 384_000);
}

#[test]
fn a_session_turns_a_recording_into_audio_and_rows() {
    let temp = Temp::new("session");
    let meta = RecordingMeta { sample_rate: 48_000.0, ..RecordingMeta::default() };
    let mut writer = IqWriter::create(&temp.0.join("s"), IqFormat::Cf32, &meta).unwrap();
    // 3 kHz above the centre, so it lands below once I and Q are exchanged.
    let iq: Vec<Complex32> = (0..48_000)
        .map(|i| {
            let a = std::f32::consts::TAU * (i % 16) as f32 / 16.0;
            Complex32::new(a.cos(), a.sin()) * 0.5
        })
        .collect();
    writer.write(&iq).unwrap();
    let path = writer.finish().unwrap();

    for (swap, demod) in [(false, Demod::Usb), (true, Demod::Lsb)] {
        let reader = IqReader::open(&path).unwrap();
        let mut session = SdrSession::new(Box::new(reader), 1024, 10.0).unwrap();
        session.swap_iq = swap;
        let offset = if swap { -1_500.0 } else { 1_500.0 };
        let id = session.receivers.add(ReceiverConfig::new(offset, demod)).unwrap();
        assert!(session.source.tune(1.0).is_err(), "a recording was retuned");
        let (mut audio, mut rows) = (Vec::new(), Vec::new());
        loop {
            let block = session.pump(4_800).unwrap();
            assert_eq!(block.audio[0].id, id);
            audio.extend_from_slice(&block.audio[0].samples);
            rows.extend(block.rows);
            if block.read.end {
                break;
            }
        }
        assert_eq!(rows.len(), 10);
        let peak = (0..1024).max_by(|&a, &b| rows[5][a].total_cmp(&rows[5][b])).unwrap();
        assert_eq!(bin_offset_hz(peak, 1024, 48_000.0), if swap { -3_000.0 } else { 3_000.0 });
        assert!(audio.len().abs_diff(12_000) < 200);
        let power = audio[2_000..].iter().map(|s| s * s).sum::<f32>() / (audio.len() - 2_000) as f32;
        assert!((power - 0.125).abs() < 0.01, "{power}");
    }
}
