//! IQ recording, SigMF bookmarks and the time machine. Everything here is
//! receive only; a replayed part of the live buffer is an ordinary recording,
//! which the transmit checks refuse.

use crate::sdr::Handle;
use crate::source::Source;
use crate::Station;
use shackstack_domain::protocol::{Reply, SourceInfo, StationError};
use shackstack_domain::records::{BookmarkInfo, IqFormatInfo, IqRecordingState, RecorderStatus};
use shackstack_sdr::{
    estimate_bytes, sidecar_path, Bookmark, Bookmarks, Complex32, IqFormat, IqWriter, Read, RecordingMeta,
};
use std::path::{Path, PathBuf};

/// Longest single IQ recording.
const MAX_SECONDS: u32 = 3600;
const MAX_BOOKMARKS: usize = 500;
const FORMATS: [(&str, IqFormat); 3] =
    [("ci16", IqFormat::Ci16), ("cu8", IqFormat::Cu8), ("cf32", IqFormat::Cf32)];

fn fail(e: impl ToString) -> StationError {
    StationError::new("recording", e.to_string())
}

/// An IQ recording being written. Dropping it finishes the file.
pub(crate) struct IqRecorder {
    writer: Option<IqWriter>,
    path: PathBuf,
    format: IqFormat,
    rate: f64,
    max_samples: u64,
    max_seconds: u32,
    center_hz: Option<f64>,
}

impl IqRecorder {
    /// Writes one block; `Ok(false)` once the chosen length is reached.
    pub(crate) fn write(
        &mut self,
        iq: &[Complex32],
        read: &Read,
        center_hz: Option<f64>,
    ) -> Result<bool, String> {
        let Some(writer) = self.writer.as_mut() else { return Ok(false) };
        if read.lost_before > 0 || center_hz != self.center_hz {
            writer.mark(read.lost_before, center_hz).map_err(|e| e.to_string())?;
            self.center_hz = center_hz;
        }
        let room = self.max_samples.saturating_sub(writer.samples());
        let take = (iq.len() as u64).min(room) as usize;
        writer.write(&iq[..take]).map_err(|e| e.to_string())?;
        Ok(writer.samples() < self.max_samples)
    }

    fn samples(&self) -> u64 {
        self.writer.as_ref().map_or(0, IqWriter::samples)
    }

    fn state(&self) -> IqRecordingState {
        IqRecordingState {
            path: self.path.display().to_string(),
            seconds: self.samples() as f64 / self.rate,
            bytes: (self.samples() * self.format.bytes()) as f64,
            max_seconds: self.max_seconds,
        }
    }
}

impl Drop for IqRecorder {
    fn drop(&mut self) {
        if let Some(writer) = self.writer.take() {
            // The metadata was written at the start, so a failure here loses
            // only the discontinuity marks.
            let _ = writer.finish();
        }
    }
}

/// Where bookmarks would go now.
struct Target {
    recording: PathBuf,
    /// The sample a new bookmark marks.
    position: u64,
}

impl Station {
    fn iq_dir(&self) -> PathBuf {
        self.data_dir.join("iq")
    }

    fn sdr_handle(&self) -> Result<Handle, StationError> {
        self.sdr.clone().ok_or_else(|| fail("Open an IQ source first."))
    }

    pub(crate) fn start_iq_recording(&mut self, format: &str, max_seconds: u32) -> Result<(), StationError> {
        let format = FORMATS
            .iter()
            .find(|f| f.0 == format)
            .map(|f| f.1)
            .ok_or_else(|| fail("Choose ci16, cu8 or cf32."))?;
        if !(1..=MAX_SECONDS).contains(&max_seconds) {
            return Err(fail("Record between 1 second and 1 hour."));
        }
        let handle = self.sdr_handle()?;
        let shared = &mut *crate::sdr::lock(&handle);
        if shared.recorder.is_some() {
            return Err(fail("Already recording."));
        }
        let now = (self.clock)();
        let start = chrono::DateTime::from_timestamp_millis((now * 1000.0) as i64);
        std::fs::create_dir_all(self.iq_dir()).map_err(fail)?;
        let stamp = start.map_or_else(|| "iq".into(), |t| t.format("iq-%Y%m%dT%H%M%S%3fZ").to_string());
        let base = (1..)
            .map(|n| self.iq_dir().join(if n == 1 { stamp.clone() } else { format!("{stamp}-{n}") }))
            .find(|base| !base.with_extension("sigmf-meta").exists())
            .expect("an unused name");
        let live = shared.replay.is_none();
        let meta = RecordingMeta {
            sample_rate: shared.rate,
            center_hz: shared.center_hz,
            // A copy of a recording did not happen now, so no time is claimed.
            start: start.filter(|_| live),
            clock: live.then(|| {
                if self.clock_status.is_some() { "system, checked by NTP" } else { "system" }.into()
            }),
            gain_db: shared.gain_db,
            mode: Some(crate::sdr::demod_name(shared.selected_config().demod).into()),
            hardware: Some(shared.name.clone()),
            ..RecordingMeta::default()
        };
        let writer = IqWriter::create(&base, format, &meta).map_err(fail)?;
        let mut path = base.into_os_string();
        path.push(".sigmf-meta");
        shared.recorder = Some(IqRecorder {
            writer: Some(writer),
            path: path.into(),
            format,
            rate: shared.rate,
            max_samples: (shared.rate * f64::from(max_seconds)) as u64,
            max_seconds,
            center_hz: shared.center_hz,
        });
        Ok(())
    }

    pub(crate) fn stop_iq_recording(&mut self) -> Result<Reply, StationError> {
        let handle = self.sdr_handle()?;
        let recorder = crate::sdr::lock(&handle).recorder.take();
        let recorder = recorder.ok_or_else(|| fail("Nothing is being recorded."))?;
        let path = recorder.path.display().to_string();
        drop(recorder);
        Ok(Reply::Saved { path })
    }

    fn iq_files(&self) -> Vec<String> {
        let entries = std::fs::read_dir(self.iq_dir()).into_iter().flatten().flatten();
        let mut files: Vec<String> = entries
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "sigmf-meta"))
            .map(|p| p.display().to_string())
            .collect();
        files.sort();
        files.reverse();
        files.truncate(20);
        files
    }

    /// The IQ recording being made, else the open recording. Bundled examples
    /// are read only.
    fn bookmark_target(&self) -> Option<Target> {
        if let Some(handle) = self.sdr.as_ref() {
            let shared = crate::sdr::lock(handle);
            if let Some(r) = shared.recorder.as_ref() {
                return Some(Target { recording: r.path.clone(), position: r.samples() });
            }
            let recording = shared.path.clone()?;
            return Some(Target { recording, position: shared.session.source.position()? });
        }
        let source = self.source.as_ref().filter(|s| s.live.is_none())?;
        let recording = source.path.clone()?;
        if recording.starts_with(&self.recordings_dir) {
            return None;
        }
        Some(Target { recording, position: source.position as u64 })
    }

    fn bookmarks(recording: &Path) -> Result<Bookmarks, StationError> {
        Bookmarks::open(recording).map_err(fail)
    }

    pub(crate) fn add_bookmark(&mut self, label: &str) -> Result<(), StationError> {
        let target = self.bookmark_target().ok_or_else(|| {
            fail("Bookmarks are kept with your own recordings. Open one, or start an IQ recording.")
        })?;
        let label = label.trim();
        if label.chars().count() > 200 {
            return Err(fail("Keep the label under 200 characters."));
        }
        let mut marks = Self::bookmarks(&target.recording)?;
        if marks.list().len() >= MAX_BOOKMARKS {
            return Err(fail("That recording has as many bookmarks as it can hold."));
        }
        let seconds = target.position as f64 / marks.sample_rate();
        let label = if label.is_empty() { format!("{seconds:.1} s") } else { label.to_string() };
        marks.add(&Bookmark { sample_start: target.position, label, ..Bookmark::default() }).map_err(fail)
    }

    pub(crate) fn delete_bookmark(&mut self, index: u32) -> Result<(), StationError> {
        let target = self.bookmark_target().ok_or_else(|| fail("No recording is open."))?;
        Self::bookmarks(&target.recording)?.remove(index as usize).map_err(fail)
    }

    pub(crate) fn seek_bookmark(&mut self, index: u32) -> Result<(), StationError> {
        let target = self.bookmark_target().ok_or_else(|| fail("No recording is open."))?;
        let marks = Self::bookmarks(&target.recording)?;
        let mark = marks.list().into_iter().nth(index as usize).ok_or_else(|| fail("No such bookmark."))?;
        let Some(handle) = self.sdr.clone() else {
            return self.seek(mark.sample_start as f64 / marks.sample_rate());
        };
        let rate = {
            let shared = crate::sdr::lock(&handle);
            if shared.path.as_deref().map(sidecar_path) != Some(sidecar_path(&target.recording)) {
                return Err(fail("Stop recording to go back; a receiver cannot be rewound."));
            }
            shared.rate
        };
        self.seek_iq(mark.sample_start as f64 / rate)?;
        if let Some(source) = self.source.as_mut() {
            source.playing = true;
        }
        Ok(())
    }

    /// Replays part of the live rolling buffer while capture carries on behind it.
    pub(crate) fn replay_buffer(&mut self, back_s: u32, seconds: u32) -> Result<(), StationError> {
        // From a replayed part, choose again from the live buffer behind it.
        let live = match self.parked.as_ref() {
            Some(parked) => Some(&parked.0),
            None => self.source.as_ref(),
        };
        let live = live
            .filter(|s| s.live.is_some())
            .ok_or_else(|| fail("Only live receive has a rolling buffer."))?;
        let rate = live.rate();
        let from = live.end().saturating_sub((f64::from(back_s) * rate) as usize).max(live.base);
        let to = from.saturating_add((f64::from(seconds) * rate) as usize).min(live.end());
        if to <= from {
            return Err(fail("That part of the buffer is empty."));
        }
        let offset = live.live.as_ref().map_or(0.0, |l| l.time_offset);
        let origin = live.utc_origin_s().and_then(|o| {
            chrono::DateTime::from_timestamp_millis(((o + offset + from as f64 / rate) * 1000.0) as i64)
        });
        let info = SourceInfo {
            live: false,
            name: format!("Time machine: {}", live.info.name),
            provenance: "rolling buffer".into(),
            duration_s: (to - from) as f64 / rate,
            utc_origin: origin.map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
            clipped_samples: 0,
            dropped_samples: 0,
            fault: None,
            ..live.info.clone()
        };
        let replay = Source {
            samples: live.slice(from, to).to_vec(),
            base: 0,
            info,
            position: 0,
            playing: true,
            carry: 0.0,
            live: None,
            path: None,
        };
        self.stop_talk();
        let parked = match self.parked.take() {
            Some(parked) => parked,
            None => {
                let sdr = self.sdr.take();
                (self.source.take().expect("checked above"), sdr)
            }
        };
        let loaded = self.load(replay);
        self.parked = Some(parked);
        loaded
    }

    pub(crate) fn return_to_live(&mut self) -> Result<(), StationError> {
        let (mut source, sdr) = self.parked.take().ok_or_else(|| fail("Already live."))?;
        // What arrived while replaying was not decoded; carry on from now.
        source.position = source.end();
        let position = source.position;
        let loaded = self.load(source);
        self.next_row_at = position;
        self.sdr = sdr;
        self.follow_sdr();
        loaded
    }

    /// Keeps a parked live source filling its buffer.
    pub(crate) fn drain_parked(&mut self) {
        let Some((source, _)) = self.parked.as_mut() else { return };
        let Some(live) = source.live.as_mut() else { return };
        if !source.playing {
            return;
        }
        let health = live.capture.read(&mut source.samples);
        source.info.dropped_samples = health.dropped;
        if let Some(error) = health.error {
            source.playing = false;
            source.info.fault = Some(format!("Audio input lost: {error}. No other device was selected."));
        }
        source.trim();
    }

    pub(crate) fn recorder_status(&self) -> Reply {
        let buffered = self.parked.as_ref().map(|p| &p.0).or(self.source.as_ref());
        let target = self.bookmark_target();
        let marks = target.as_ref().and_then(|t| Bookmarks::open(&t.recording).ok());
        let bookmarks = marks.map_or_else(Vec::new, |m| {
            let rate = m.sample_rate();
            m.list()
                .into_iter()
                .enumerate()
                .map(|(i, b)| BookmarkInfo {
                    index: i as u32,
                    seconds: b.sample_start as f64 / rate,
                    label: b.label,
                })
                .collect()
        });
        let shared = self.sdr.as_ref().map(crate::sdr::lock);
        let iq_formats = shared.as_ref().map_or_else(Vec::new, |s| {
            FORMATS
                .iter()
                .map(|(id, f)| IqFormatInfo {
                    id: (*id).into(),
                    bytes_per_second: estimate_bytes(s.rate, *f, 1.0) as f64,
                })
                .collect()
        });
        let iq = shared.as_ref().and_then(|s| s.recorder.as_ref().map(IqRecorder::state));
        drop(shared);
        Reply::Recorder(RecorderStatus {
            buffer_s: buffered.filter(|s| s.live.is_some()).map(|s| s.samples.len() as f64 / s.rate()),
            replaying_buffer: self.parked.is_some(),
            can_bookmark: target.is_some(),
            bookmarks,
            iq_formats,
            iq,
            iq_files: self.iq_files(),
        })
    }
}
