//! IQ recordings: SigMF (`.sigmf-meta` + `.sigmf-data`) and stereo WAV
//! (left = I, right = Q).

use crate::{
    bookmarks::{read_meta, sidecar_path, wav_data_offset, write_meta},
    IqSource, Read, SdrError, SourceInfo,
};
use chrono::{DateTime, SecondsFormat, Utc};
use rustfft::num_complex::Complex32;
use serde_json::{json, Map, Value};
use std::{
    fs::File,
    io::{BufReader, BufWriter, Read as _, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

const MAX_RATE: f64 = 20_000_000.0;
/// RIFF sizes are 32-bit.
const MAX_WAV_DATA: u64 = u32::MAX as u64 - 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IqFormat {
    Cu8,
    Ci8,
    Ci16,
    Cf32,
}

impl IqFormat {
    pub fn datatype(self) -> &'static str {
        match self {
            IqFormat::Cu8 => "cu8",
            IqFormat::Ci8 => "ci8",
            IqFormat::Ci16 => "ci16_le",
            IqFormat::Cf32 => "cf32_le",
        }
    }

    fn from_datatype(s: &str) -> Option<Self> {
        [IqFormat::Cu8, IqFormat::Ci8, IqFormat::Ci16, IqFormat::Cf32].into_iter().find(|f| f.datatype() == s)
    }

    /// Bytes per complex sample.
    pub fn bytes(self) -> u64 {
        match self {
            IqFormat::Cu8 | IqFormat::Ci8 => 2,
            IqFormat::Ci16 => 4,
            IqFormat::Cf32 => 8,
        }
    }

    pub(crate) fn decode(self, raw: &[u8], out: &mut Vec<Complex32>) {
        let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
        match self {
            IqFormat::Cu8 => out.extend(raw.as_chunks::<2>().0.iter().map(|b| {
                Complex32::new((f32::from(b[0]) - 127.5) / 127.5, (f32::from(b[1]) - 127.5) / 127.5)
            })),
            IqFormat::Ci8 => out.extend(
                raw.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| Complex32::new(f32::from(b[0] as i8) / 128.0, f32::from(b[1] as i8) / 128.0)),
            ),
            IqFormat::Ci16 => out.extend(raw.as_chunks::<4>().0.iter().map(|b| {
                let v = |i: usize| f32::from(i16::from_le_bytes([b[i], b[i + 1]])) / 32768.0;
                Complex32::new(v(0), v(2))
            })),
            IqFormat::Cf32 => out.extend(raw.as_chunks::<8>().0.iter().map(|b| {
                let v = |i: usize| finite(f32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]));
                Complex32::new(v(0), v(4))
            })),
        }
    }

    fn encode(self, samples: &[Complex32], out: &mut Vec<u8>) {
        for c in samples {
            for v in [c.re, c.im] {
                let v = if v.is_finite() { v } else { 0.0 };
                match self {
                    IqFormat::Cu8 => out.push((v * 127.5 + 127.5).round().clamp(0.0, 255.0) as u8),
                    IqFormat::Ci8 => out.push((v * 128.0).round().clamp(-128.0, 127.0) as i8 as u8),
                    IqFormat::Ci16 => {
                        out.extend(((v * 32768.0).round().clamp(-32768.0, 32767.0) as i16).to_le_bytes())
                    }
                    IqFormat::Cf32 => out.extend(v.to_le_bytes()),
                }
            }
        }
    }
}

/// Disk space a recording will need (samples only; metadata is negligible).
pub fn estimate_bytes(sample_rate: f64, format: IqFormat, seconds: f64) -> u64 {
    (sample_rate.max(0.0) * seconds.max(0.0)).ceil() as u64 * format.bytes()
}

/// Facts about a recording. `None` means unknown and is not written.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecordingMeta {
    pub sample_rate: f64,
    pub center_hz: Option<f64>,
    /// UTC of the first sample.
    pub start: Option<DateTime<Utc>>,
    /// How good `start` is, e.g. "gps", "ntp" or "system".
    pub clock: Option<String>,
    pub gain_db: Option<f64>,
    pub ppm: Option<f64>,
    pub mode: Option<String>,
    pub hardware: Option<String>,
}

/// A continuous stretch of a recording.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    pub sample_start: u64,
    pub center_hz: Option<f64>,
    /// Samples missing just before this stretch.
    pub lost_before: u64,
}

pub struct IqWriter {
    meta_path: PathBuf,
    data: BufWriter<File>,
    format: IqFormat,
    doc: Value,
    written: u64,
    lost: u64,
}

fn capture(start: u64, global: u64, center_hz: Option<f64>) -> Value {
    let mut c = json!({"core:sample_start": start, "core:global_index": global});
    if let Some(hz) = center_hz {
        c["core:frequency"] = json!(hz);
    }
    c
}

impl IqWriter {
    /// Creates `<base>.sigmf-meta` and `<base>.sigmf-data`. Refuses to
    /// overwrite. The metadata is written at once, so an interrupted
    /// recording can still be opened.
    pub fn create(base: &Path, format: IqFormat, meta: &RecordingMeta) -> Result<Self, SdrError> {
        if !(meta.sample_rate > 0.0 && meta.sample_rate <= MAX_RATE) {
            return Err(SdrError::Unsupported(format!("sample rate {}", meta.sample_rate)));
        }
        let mut name = base.as_os_str().to_owned();
        name.push(".sigmf-data");
        let data_path = PathBuf::from(name);
        let meta_path = sidecar_path(&data_path);
        if meta_path.exists() {
            return Err(SdrError::Io(std::io::Error::from(std::io::ErrorKind::AlreadyExists)));
        }
        let data = File::options().write(true).create_new(true).open(&data_path)?;

        let mut global = Map::new();
        global.insert("core:datatype".into(), json!(format.datatype()));
        global.insert("core:sample_rate".into(), json!(meta.sample_rate));
        global.insert("core:version".into(), json!("1.0.0"));
        global.insert("core:recorder".into(), json!("ShackStack"));
        global.insert(
            "core:extensions".into(),
            json!([{"name": "shackstack", "version": "1.0.0", "optional": true}]),
        );
        let optional = [
            ("core:hw", meta.hardware.as_ref().map(|v| json!(v))),
            ("shackstack:clock", meta.clock.as_ref().map(|v| json!(v))),
            ("shackstack:gain_db", meta.gain_db.map(|v| json!(v))),
            ("shackstack:ppm", meta.ppm.map(|v| json!(v))),
            ("shackstack:mode", meta.mode.as_ref().map(|v| json!(v))),
        ];
        global.extend(optional.into_iter().filter_map(|(k, v)| Some((k.to_string(), v?))));
        let mut first = capture(0, 0, meta.center_hz);
        if let Some(start) = meta.start {
            first["core:datetime"] = json!(start.to_rfc3339_opts(SecondsFormat::Micros, true));
        }
        let doc = json!({"global": global, "captures": [first], "annotations": []});
        write_meta(&meta_path, &doc)?;
        Ok(Self { meta_path, data: BufWriter::new(data), format, doc, written: 0, lost: 0 })
    }

    pub fn write(&mut self, samples: &[Complex32]) -> Result<(), SdrError> {
        let mut raw = Vec::with_capacity(samples.len() * self.format.bytes() as usize);
        self.format.encode(samples, &mut raw);
        self.data.write_all(&raw)?;
        self.written += samples.len() as u64;
        Ok(())
    }

    /// Records a discontinuity: samples lost and/or a new centre frequency.
    pub fn mark(&mut self, lost: u64, center_hz: Option<f64>) -> Result<(), SdrError> {
        self.lost += lost;
        let next = capture(self.written, self.written + self.lost, center_hz);
        if let Some(list) = self.doc["captures"].as_array_mut() {
            if list.len() > 1
                && list.last().and_then(|c| c["core:sample_start"].as_u64()) == Some(self.written)
            {
                list.pop();
            }
            list.push(next);
        }
        Ok(())
    }

    pub fn samples(&self) -> u64 {
        self.written
    }

    pub fn finish(mut self) -> Result<PathBuf, SdrError> {
        let flushed = self.data.flush();
        // Keep any bookmarks added to the sidecar while recording.
        if let Ok(on_disk) = read_meta(&self.meta_path) {
            self.doc["annotations"] = on_disk["annotations"].clone();
        }
        write_meta(&self.meta_path, &self.doc)?;
        flushed?;
        Ok(self.meta_path)
    }
}

/// 16-bit stereo IQ WAV. WAV has no field for the centre frequency: put it in
/// the file name (`..._14074000Hz...`) or keep it in a SigMF recording instead.
pub struct WavIqWriter {
    wav: hound::WavWriter<BufWriter<File>>,
    bytes: u64,
}

impl WavIqWriter {
    pub fn create(path: &Path, sample_rate: u32) -> Result<Self, SdrError> {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let file = File::options().write(true).create_new(true).open(path)?;
        Ok(Self { wav: hound::WavWriter::new(BufWriter::new(file), spec)?, bytes: 0 })
    }

    pub fn write(&mut self, samples: &[Complex32]) -> Result<(), SdrError> {
        self.bytes += samples.len() as u64 * 4;
        if self.bytes > MAX_WAV_DATA {
            return Err(SdrError::Unsupported("WAV is limited to 4 GB; record SigMF".into()));
        }
        for c in samples {
            for v in [c.re, c.im] {
                self.wav.write_sample((v * 32768.0).round().clamp(-32768.0, 32767.0) as i16)?;
            }
        }
        Ok(())
    }

    pub fn finish(self) -> Result<(), SdrError> {
        Ok(self.wav.finalize()?)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct IqRecordingInfo {
    pub meta: RecordingMeta,
    pub format: IqFormat,
    pub samples: u64,
    pub segments: Vec<Segment>,
    /// The file ended part way through a sample or before the header said.
    pub truncated: bool,
}

/// An opened IQ recording; also a replayable [`IqSource`].
pub struct IqReader {
    data: BufReader<File>,
    offset: u64,
    info: IqRecordingInfo,
    position: u64,
    sought: bool,
}

/// `14074000Hz` or `14074kHz` delimited by `_` or `-`, as SDR programs write.
fn center_from_name(path: &Path) -> Option<f64> {
    let stem = path.file_stem()?.to_str()?;
    stem.split(['_', '-', ' ']).find_map(|part| {
        let lower = part.to_ascii_lowercase();
        let (digits, scale) = match lower.strip_suffix("khz") {
            Some(d) => (d, 1e3),
            None => (lower.strip_suffix("hz")?, 1.0),
        };
        digits.parse::<u64>().ok().map(|v| v as f64 * scale)
    })
}

impl IqReader {
    /// Opens a `.sigmf-meta`, `.sigmf-data` or two-channel `.wav` file.
    pub fn open(path: &Path) -> Result<Self, SdrError> {
        let is_wav = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav"));
        if is_wav {
            Self::open_wav(path)
        } else {
            Self::open_sigmf(path)
        }
    }

    fn open_sigmf(path: &Path) -> Result<Self, SdrError> {
        let meta_path = sidecar_path(path);
        let doc = read_meta(&meta_path)?;
        let global = &doc["global"];
        let bad = |what: &str| SdrError::Unsupported(what.to_string());
        let datatype = global["core:datatype"].as_str().ok_or_else(|| bad("no datatype"))?;
        let format = IqFormat::from_datatype(datatype)
            .ok_or_else(|| SdrError::Unsupported(format!("datatype {datatype} is not complex IQ")))?;
        if global["core:num_channels"].as_u64().unwrap_or(1) != 1 {
            return Err(bad("multichannel SigMF"));
        }
        let data_path = match global["core:dataset"].as_str() {
            // A bare file name beside the metadata, never a path elsewhere.
            Some(name) => {
                if Path::new(name).file_name().and_then(|n| n.to_str()) != Some(name) {
                    return Err(bad("core:dataset is not a plain file name"));
                }
                if name.to_ascii_lowercase().ends_with(".wav") {
                    return Self::open_wav(&meta_path.with_file_name(name));
                }
                meta_path.with_file_name(name)
            }
            None => meta_path.with_extension("sigmf-data"),
        };
        let rate = global["core:sample_rate"].as_f64().ok_or_else(|| bad("no sample rate"))?;
        let captures = doc["captures"].as_array().map(Vec::as_slice).unwrap_or_default();
        let offset = captures.first().and_then(|c| c["core:header_bytes"].as_u64()).unwrap_or(0);
        let file = File::open(&data_path)?;
        let length = file.metadata()?.len().saturating_sub(offset);

        let mut segments = Vec::new();
        let mut center = None;
        let mut lost = 0u64;
        for c in captures {
            let start = c["core:sample_start"].as_u64().unwrap_or(0);
            center = c["core:frequency"].as_f64().or(center);
            let total_lost = c["core:global_index"].as_u64().map_or(lost, |g| g.saturating_sub(start));
            segments.push(Segment {
                sample_start: start,
                center_hz: center,
                // The first capture's index says where it began, not a gap.
                lost_before: if segments.is_empty() { 0 } else { total_lost.saturating_sub(lost) },
            });
            lost = total_lost;
        }
        segments.sort_by_key(|s| s.sample_start);
        let first = captures.first().cloned().unwrap_or_default();
        let text = |v: &Value| v.as_str().map(String::from);
        let meta = RecordingMeta {
            sample_rate: rate,
            center_hz: first["core:frequency"].as_f64(),
            start: first["core:datetime"]
                .as_str()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.with_timezone(&Utc)),
            clock: text(&global["shackstack:clock"]),
            gain_db: global["shackstack:gain_db"].as_f64(),
            ppm: global["shackstack:ppm"].as_f64(),
            mode: text(&global["shackstack:mode"]),
            hardware: text(&global["core:hw"]),
        };
        Self::new(
            file,
            offset,
            IqRecordingInfo {
                meta,
                format,
                samples: length / format.bytes(),
                segments,
                truncated: !length.is_multiple_of(format.bytes()),
            },
        )
    }

    fn open_wav(path: &Path) -> Result<Self, SdrError> {
        let spec = hound::WavReader::open(path)?.spec();
        if spec.channels != 2 {
            return Err(SdrError::Unsupported(format!(
                "IQ needs a two-channel WAV; this has {}",
                spec.channels
            )));
        }
        let format = match (spec.sample_format, spec.bits_per_sample) {
            (hound::SampleFormat::Int, 8) => IqFormat::Cu8,
            (hound::SampleFormat::Int, 16) => IqFormat::Ci16,
            (hound::SampleFormat::Float, 32) => IqFormat::Cf32,
            (_, bits) => return Err(SdrError::Unsupported(format!("{bits}-bit IQ WAV"))),
        };
        let (offset, declared) = wav_data_offset(path)?;
        let file = File::open(path)?;
        let present = file.metadata()?.len().saturating_sub(offset);
        let length = declared.min(present);
        // The sidecar, if the recording has been bookmarked, may carry facts.
        let side = read_meta(&sidecar_path(path)).ok();
        let first = side.as_ref().map(|d| d["captures"][0].clone()).unwrap_or_default();
        let center_hz = first["core:frequency"].as_f64().or_else(|| center_from_name(path));
        let meta = RecordingMeta {
            sample_rate: f64::from(spec.sample_rate),
            center_hz,
            start: first["core:datetime"]
                .as_str()
                .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                .map(|d| d.with_timezone(&Utc)),
            ..RecordingMeta::default()
        };
        Self::new(
            file,
            offset,
            IqRecordingInfo {
                meta,
                format,
                samples: length / format.bytes(),
                segments: vec![Segment { sample_start: 0, center_hz, lost_before: 0 }],
                truncated: present < declared || !length.is_multiple_of(format.bytes()),
            },
        )
    }

    fn new(file: File, offset: u64, info: IqRecordingInfo) -> Result<Self, SdrError> {
        let rate = info.meta.sample_rate;
        if !(rate > 0.0 && rate <= MAX_RATE) {
            return Err(SdrError::Unsupported(format!("sample rate {rate}")));
        }
        let mut data = BufReader::new(file);
        data.seek(SeekFrom::Start(offset))?;
        Ok(Self { data, offset, info, position: 0, sought: false })
    }

    pub fn recording(&self) -> &IqRecordingInfo {
        &self.info
    }

    /// Index of the next sample.
    pub fn position(&self) -> u64 {
        self.position
    }

    pub fn seek(&mut self, sample: u64) -> Result<(), SdrError> {
        let sample = sample.min(self.info.samples);
        self.data.seek(SeekFrom::Start(self.offset + sample * self.info.format.bytes()))?;
        self.position = sample;
        self.sought = true;
        Ok(())
    }
}

impl IqSource for IqReader {
    fn info(&self) -> SourceInfo {
        SourceInfo {
            sample_rate: self.info.meta.sample_rate,
            center_hz: self.info.meta.center_hz,
            live: false,
        }
    }

    fn position(&self) -> Option<u64> {
        Some(self.position)
    }

    fn seek(&mut self, sample: u64) -> Result<(), SdrError> {
        IqReader::seek(self, sample)
    }

    /// Stops at segment boundaries, so one read has one centre frequency.
    fn read(&mut self, out: &mut Vec<Complex32>, max: usize) -> Result<Read, SdrError> {
        let next = self.info.segments.iter().find(|s| s.sample_start > self.position);
        let until = next.map_or(self.info.samples, |s| s.sample_start.min(self.info.samples));
        let count = (until - self.position).min(max as u64) as usize;
        let segment = self.info.segments.iter().rev().find(|s| s.sample_start <= self.position);
        let entering = segment.is_some_and(|s| s.sample_start == self.position && s.sample_start > 0);
        let read = Read {
            samples: count,
            lost_before: segment.filter(|_| entering).map_or(0, |s| s.lost_before),
            discontinuity: count > 0 && (entering || self.sought),
            center_hz: segment.map_or(self.info.meta.center_hz, |s| s.center_hz),
            end: self.position + count as u64 >= self.info.samples,
        };
        let mut raw = vec![0; count * self.info.format.bytes() as usize];
        self.data.read_exact(&mut raw)?;
        self.info.format.decode(&raw, out);
        self.position += count as u64;
        if count > 0 {
            self.sought = false;
        }
        Ok(read)
    }
}
