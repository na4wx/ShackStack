//! SigMF annotations as bookmarks on any recording, IQ or audio. Metadata is
//! edited as JSON, so fields written by other programs survive.

use crate::SdrError;
use serde_json::{json, Value};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

const MAX_META: u64 = 16 * 1024 * 1024;

/// Where a recording's metadata lives: `x.sigmf-meta` for a SigMF recording,
/// otherwise `<file name>.sigmf-meta` beside the file.
pub fn sidecar_path(recording: &Path) -> PathBuf {
    let ext = recording.extension().and_then(|e| e.to_str()).unwrap_or_default();
    match ext {
        "sigmf-meta" => recording.to_path_buf(),
        "sigmf-data" => recording.with_extension("sigmf-meta"),
        _ => {
            let mut name = recording.as_os_str().to_owned();
            name.push(".sigmf-meta");
            PathBuf::from(name)
        }
    }
}

pub(crate) fn read_meta(path: &Path) -> Result<Value, SdrError> {
    if std::fs::metadata(path)?.len() > MAX_META {
        return Err(SdrError::Unsupported("metadata over 16 MB".into()));
    }
    let doc: Value = serde_json::from_slice(&std::fs::read(path)?)?;
    if !doc["global"].is_object() {
        return Err(SdrError::Unsupported("not SigMF metadata".into()));
    }
    Ok(doc)
}

/// Replaces the file whole, so a full disk cannot leave half of it.
pub(crate) fn write_meta(path: &Path, doc: &Value) -> Result<(), SdrError> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    let written =
        std::fs::write(&temp, serde_json::to_vec_pretty(doc)?).and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    Ok(written?)
}

/// Offset and declared length of a WAV file's sample data.
pub(crate) fn wav_data_offset(path: &Path) -> Result<(u64, u64), SdrError> {
    let bad = || SdrError::Unsupported("no WAV data chunk".into());
    let mut file = File::open(path)?;
    let mut head = [0u8; 12];
    file.read_exact(&mut head)?;
    if &head[..4] != b"RIFF" || &head[8..] != b"WAVE" {
        return Err(bad());
    }
    let mut at = 12u64;
    for _ in 0..1000 {
        let mut chunk = [0u8; 8];
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(&mut chunk).map_err(|_| bad())?;
        let size = u64::from(u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
        if &chunk[..4] == b"data" {
            return Ok((at + 8, size));
        }
        at += 8 + size + (size & 1);
    }
    Err(bad())
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bookmark {
    /// Sample (for audio, frame) index within the recording.
    pub sample_start: u64,
    pub sample_count: Option<u64>,
    pub label: String,
    pub comment: Option<String>,
    /// RF frequency range the bookmark refers to.
    pub freq_hz: Option<(f64, f64)>,
}

pub struct Bookmarks {
    path: PathBuf,
    doc: Value,
    sample_rate: f64,
}

impl Bookmarks {
    /// Reads the recording's metadata. For a WAV without any, it is prepared
    /// in memory and written only when a bookmark is saved.
    pub fn open(recording: &Path) -> Result<Self, SdrError> {
        let path = sidecar_path(recording);
        let doc = if path.exists() {
            read_meta(&path)?
        } else {
            let spec = hound::WavReader::open(recording)?.spec();
            let (offset, _) = wav_data_offset(recording)?;
            let datatype = match (spec.channels, spec.sample_format, spec.bits_per_sample) {
                (1 | 2, hound::SampleFormat::Int, 8) => "u8",
                (1 | 2, hound::SampleFormat::Int, 16) => "i16_le",
                (1 | 2, hound::SampleFormat::Int, 32) => "i32_le",
                (1 | 2, hound::SampleFormat::Float, 32) => "f32_le",
                _ => return Err(SdrError::Unsupported("this WAV format".into())),
            };
            // Stereo is taken as IQ; mono as real audio.
            let kind = if spec.channels == 2 { "c" } else { "r" };
            let name = recording.file_name().and_then(|n| n.to_str());
            json!({
                "global": {
                    "core:datatype": format!("{kind}{datatype}"),
                    "core:sample_rate": spec.sample_rate,
                    "core:version": "1.0.0",
                    "core:dataset": name,
                },
                "captures": [{"core:sample_start": 0, "core:header_bytes": offset}],
                "annotations": [],
            })
        };
        let sample_rate = doc["global"]["core:sample_rate"]
            .as_f64()
            .filter(|r| *r > 0.0)
            .ok_or_else(|| SdrError::Unsupported("no sample rate".into()))?;
        Ok(Self { path, doc, sample_rate })
    }

    pub fn sample_rate(&self) -> f64 {
        self.sample_rate
    }

    /// In time order. Indices are what [`remove`](Self::remove) takes.
    pub fn list(&self) -> Vec<Bookmark> {
        let Some(list) = self.doc["annotations"].as_array() else { return Vec::new() };
        list.iter()
            .map(|a| Bookmark {
                sample_start: a["core:sample_start"].as_u64().unwrap_or(0),
                sample_count: a["core:sample_count"].as_u64(),
                label: a["core:label"].as_str().unwrap_or_default().into(),
                comment: a["core:comment"].as_str().map(String::from),
                freq_hz: a["core:freq_lower_edge"].as_f64().zip(a["core:freq_upper_edge"].as_f64()),
            })
            .collect()
    }

    pub fn add(&mut self, b: &Bookmark) -> Result<(), SdrError> {
        let mut a = json!({"core:sample_start": b.sample_start, "core:label": b.label,
                           "core:generator": "ShackStack"});
        if let Some(n) = b.sample_count {
            a["core:sample_count"] = json!(n);
        }
        if let Some(c) = &b.comment {
            a["core:comment"] = json!(c);
        }
        if let Some((low, high)) = b.freq_hz {
            a["core:freq_lower_edge"] = json!(low);
            a["core:freq_upper_edge"] = json!(high);
        }
        if !self.doc["annotations"].is_array() {
            self.doc["annotations"] = json!([]);
        }
        let list = self.doc["annotations"].as_array_mut().expect("just made an array");
        list.push(a);
        list.sort_by_key(|a| a["core:sample_start"].as_u64().unwrap_or(0));
        self.save()
    }

    pub fn remove(&mut self, index: usize) -> Result<(), SdrError> {
        match self.doc["annotations"].as_array_mut() {
            Some(list) if index < list.len() => list.remove(index),
            _ => return Err(SdrError::OutOfRange(format!("no bookmark {index}"))),
        };
        self.save()
    }

    fn save(&self) -> Result<(), SdrError> {
        write_meta(&self.path, &self.doc)
    }
}
