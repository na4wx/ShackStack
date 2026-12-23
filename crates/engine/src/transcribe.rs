//! Voice to text for the voice modes. Received audio that sounds like speech is
//! recognised on a worker thread, on this computer. The model is downloaded only
//! when the operator asks. Transcripts are shown and nothing else: they are not
//! logged, reported or acted on.

use crate::Station;
use shackstack_domain::protocol::{Reply, StationError, TxState};
use shackstack_domain::transcript::{ModelDownload, SpeechModel, TranscriptLine, Transcription};
use shackstack_transcribe::{Detector, Model, Recognizer, Utterance, MODELS, MODEL_BASE, RATE};
use std::collections::VecDeque;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};

const STORE: &str = "station.transcribe";
const KEEP: usize = 200;
/// Stretches of speech waiting for the recogniser; later ones are dropped.
const WAITING: usize = 4;

struct Job {
    time: String,
    samples: Vec<f32>,
}

struct Worker {
    jobs: SyncSender<Job>,
    results: Receiver<Result<(String, String), String>>,
}

struct Download {
    model: &'static Model,
    child: Child,
}

#[derive(Default)]
pub(crate) struct Transcriber {
    enabled: bool,
    model: String,
    detector: Option<(u32, Detector)>,
    worker: Option<Worker>,
    download: Option<Download>,
    /// Checking a finished download, off the station lock.
    checking: Option<(&'static Model, Receiver<Result<(), String>>)>,
    lines: VecDeque<TranscriptLine>,
    seq: u64,
    pending: usize,
    error: Option<String>,
}

fn fail(message: impl ToString) -> StationError {
    StationError::new("transcribe", message.to_string())
}

fn find(id: &str) -> Result<&'static Model, StationError> {
    MODELS.iter().find(|m| m.id == id).ok_or_else(|| fail("There is no such speech model."))
}

fn sha256(path: &Path) -> std::io::Result<String> {
    use sha2::{Digest, Sha256};
    let mut file = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    let mut block = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut block)?;
        if n == 0 {
            break;
        }
        hash.update(&block[..n]);
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn worker(model: PathBuf) -> Worker {
    let (jobs, inbox) = sync_channel::<Job>(WAITING);
    let (out, results) = sync_channel(WAITING * 2);
    std::thread::spawn(move || {
        let mut recognizer = None;
        for job in inbox {
            if recognizer.is_none() {
                match Recognizer::load(&model) {
                    Ok(r) => recognizer = Some(r),
                    Err(e) => {
                        let _ = out.send(Err(e));
                        return;
                    }
                }
            }
            let Some(r) = recognizer.as_mut() else { return };
            let result = r.transcribe(&job.samples).map(|text| (job.time, text));
            if out.send(result).is_err() {
                return;
            }
        }
    });
    Worker { jobs, results }
}

impl Station {
    pub(crate) fn restore_transcription(&mut self) -> Result<(), StationError> {
        if let Some(text) = self.kv().load_draft(STORE)? {
            let (enabled, model): (bool, String) = serde_json::from_str(&text).unwrap_or_default();
            self.transcriber.enabled = enabled;
            self.transcriber.model = model;
        }
        Ok(())
    }

    fn model_dir(&self) -> PathBuf {
        self.data_dir.join("models")
    }

    fn installed(&self, model: &Model) -> bool {
        std::fs::metadata(self.model_dir().join(model.file)).is_ok_and(|m| m.len() == model.bytes)
    }

    pub(crate) fn transcription(&self) -> Reply {
        let t = &self.transcriber;
        let models = MODELS
            .iter()
            .map(|m| SpeechModel {
                id: m.id.into(),
                label: m.label.into(),
                bytes: m.bytes,
                installed: self.installed(m),
            })
            .collect();
        let part = |m: &Model| self.model_dir().join(format!("{}.part", m.file));
        let download = t.download.as_ref().map(|d| d.model).or(t.checking.as_ref().map(|c| c.0)).map(|m| {
            ModelDownload {
                id: m.id.into(),
                done: std::fs::metadata(part(m)).map_or(0, |f| f.len()),
                total: m.bytes,
            }
        });
        Reply::Transcription(Transcription {
            enabled: t.enabled,
            model: t.model.clone(),
            models,
            download,
            error: t.error.clone(),
            working: t.pending > 0,
            lines: t.lines.iter().cloned().collect(),
        })
    }

    pub(crate) fn set_transcription(&mut self, enabled: bool, model: &str) -> Result<(), StationError> {
        if enabled && !self.installed(find(model)?) {
            return Err(fail("Download that speech model first."));
        }
        if model != self.transcriber.model || !enabled {
            self.transcriber.worker = None;
            self.transcriber.pending = 0;
        }
        self.transcriber.enabled = enabled;
        self.transcriber.model = model.to_string();
        self.transcriber.detector = None;
        self.transcriber.error = None;
        let text = serde_json::to_string(&(enabled, model)).map_err(fail)?;
        self.kv().save_draft(STORE, &text)
    }

    /// Starts fetching a model with the system's `curl`, from the pinned address.
    pub(crate) fn download_model(&mut self, id: &str) -> Result<(), StationError> {
        let model = find(id)?;
        if self.transcriber.download.is_some() || self.transcriber.checking.is_some() {
            return Err(fail("A model is already downloading."));
        }
        std::fs::create_dir_all(self.model_dir()).map_err(fail)?;
        let part = self.model_dir().join(format!("{}.part", model.file));
        let child = Command::new("curl")
            .args(["-q", "--silent", "--fail", "--location", "--proto", "=https", "--proto-redir", "=https"])
            .args(["--max-filesize", "600000000", "--output"])
            .arg(&part)
            .arg(format!("{MODEL_BASE}{}", model.file))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| fail("The system's curl program could not be started."))?;
        self.transcriber.error = None;
        self.transcriber.download = Some(Download { model, child });
        Ok(())
    }

    pub(crate) fn cancel_download(&mut self) {
        if let Some(mut d) = self.transcriber.download.take() {
            let _ = d.child.kill();
            let _ = d.child.wait();
            let _ = std::fs::remove_file(self.model_dir().join(format!("{}.part", d.model.file)));
        }
    }

    pub(crate) fn delete_model(&mut self, id: &str) -> Result<(), StationError> {
        let model = find(id)?;
        if self.transcriber.model == model.id {
            self.set_transcription(false, "")?;
        }
        std::fs::remove_file(self.model_dir().join(model.file)).map_err(fail)
    }

    fn finish_download(&mut self) {
        let dir = self.model_dir();
        if let Some(download) = self.transcriber.download.as_mut() {
            if let Ok(Some(status)) = download.child.try_wait() {
                let model = download.model;
                self.transcriber.download = None;
                let part = dir.join(format!("{}.part", model.file));
                if !status.success() {
                    let _ = std::fs::remove_file(part);
                    self.transcriber.error =
                        Some("The download failed. Check the internet connection.".into());
                    return;
                }
                let (done, checked) = sync_channel(1);
                let target = dir.join(model.file);
                std::thread::spawn(move || {
                    let result = match sha256(&part) {
                        Ok(sum) if sum == model.sha256 => {
                            std::fs::rename(&part, &target).map_err(|e| e.to_string())
                        }
                        Ok(_) => Err("The downloaded file is damaged and was removed.".into()),
                        Err(e) => Err(e.to_string()),
                    };
                    if result.is_err() {
                        let _ = std::fs::remove_file(&part);
                    }
                    let _ = done.send(result);
                });
                self.transcriber.checking = Some((model, checked));
            }
        }
        let Some((model, checked)) = self.transcriber.checking.as_ref() else { return };
        let Ok(result) = checked.try_recv() else { return };
        let model = *model;
        self.transcriber.checking = None;
        match result {
            Ok(()) => {
                if let Err(e) = self.set_transcription(true, model.id) {
                    self.transcriber.error = Some(e.message);
                }
            }
            Err(e) => self.transcriber.error = Some(e),
        }
    }

    /// Whether the mode on screen is one whose audio is speech.
    fn hearing_voice(&self) -> bool {
        self.transcriber.enabled
            && self.active.as_ref().is_some_and(|a| self.registry.has_capability(&a.id, "voice_clips"))
    }

    /// Takes a block of received audio.
    pub(crate) fn hear_speech(&mut self, block: &[f32], rate: u32) {
        let speech = self.hearing_voice() && self.tx.state() != TxState::Transmitting;
        self.detect(block, rate, speech);
    }

    /// Whether voice to text is turned on here.
    pub fn transcribing(&self) -> bool {
        self.transcriber.enabled
    }

    /// Takes a block of audio received by a station on another computer, so that the speech is
    /// recognised on this one. `speech` says whether that station is receiving a voice mode now.
    pub fn hear_elsewhere(&mut self, block: &[f32], rate: u32, speech: bool) {
        let speech = speech && self.transcriber.enabled;
        self.detect(block, rate, speech);
    }

    fn detect(&mut self, block: &[f32], rate: u32, speech: bool) {
        if !speech {
            self.transcriber.detector = None;
            return;
        }
        if self.transcriber.detector.as_ref().is_none_or(|d| d.0 != rate) {
            self.transcriber.detector = Some((rate, Detector::new(rate)));
        }
        let Some((_, detector)) = self.transcriber.detector.as_mut() else { return };
        for utterance in detector.push(block) {
            self.recognise(utterance, rate);
        }
    }

    /// The source ended: recognise what was still being said.
    pub(crate) fn end_speech(&mut self) {
        let Some((rate, mut detector)) = self.transcriber.detector.take() else { return };
        if let Some(utterance) = detector.finish() {
            self.recognise(utterance, rate);
        }
    }

    fn recognise(&mut self, utterance: Utterance, rate: u32) {
        let Ok(model) = find(&self.transcriber.model) else { return };
        if !self.installed(model) {
            return;
        }
        let cutoff = (f64::from(rate.min(RATE)) * 0.45).max(3_000.0);
        let samples = shackstack_dsp::resample(&utterance.samples, rate, RATE, cutoff);
        let when = self.source.as_ref().and_then(|s| s.utc_origin_s().map(|o| o + s.seconds()));
        let time = chrono::DateTime::from_timestamp(when.unwrap_or_else(|| self.utc()) as i64, 0)
            .map_or_else(String::new, |t| t.format("%H:%M:%S").to_string());
        let path = self.model_dir().join(model.file);
        let worker = self.transcriber.worker.get_or_insert_with(|| worker(path));
        if worker.jobs.try_send(Job { time, samples }).is_ok() {
            self.transcriber.pending += 1;
        } else {
            self.transcriber.error = Some("Speech is arriving faster than it can be recognised; some was skipped. A smaller model is faster.".into());
        }
    }

    pub(crate) fn poll_transcription(&mut self) {
        self.finish_download();
        let t = &mut self.transcriber;
        let Some(worker) = t.worker.as_ref() else { return };
        let results: Vec<_> = worker.results.try_iter().collect();
        for result in results {
            t.pending = t.pending.saturating_sub(1);
            match result {
                Ok((time, text)) => {
                    if !text.is_empty() {
                        t.seq += 1;
                        t.lines.push_back(TranscriptLine { seq: t.seq, time, text });
                        if t.lines.len() > KEEP {
                            t.lines.pop_front();
                        }
                    }
                }
                Err(e) => {
                    t.error = Some(e);
                    t.pending = 0;
                }
            }
        }
    }
}

impl Drop for Transcriber {
    fn drop(&mut self) {
        if let Some(d) = self.download.as_mut() {
            let _ = d.child.kill();
        }
    }
}
