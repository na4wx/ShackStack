//! IQ receive: a SigMF or IQ WAV recording, or an `rtl_tcp` server the operator
//! runs. One software receiver feeds the ordinary audio path, so every mode,
//! the spectrum and the headset work as they do with a sound card. Receive only.

use crate::live::{Capture, CaptureHealth};
use crate::recorder::IqRecorder;
use crate::source::Source;
use crate::Station;
use shackstack_domain::protocol::{Reply, SdrStatus, StationError};
use shackstack_domain::records::SdrReceiverInfo;
use shackstack_sdr::{
    Demod, IqReader, IqSource, ReceiverConfig, ReceiverId, RtlTcp, RtlTcpConfig, SdrSession,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

const AUDIO_RATE: u32 = 12_000;
const FFT: usize = 1024;

/// More would crowd the screen; each costs processing time.
const MAX_RECEIVERS: usize = 8;

struct Rx {
    id: ReceiverId,
    config: ReceiverConfig,
    level_dbfs: Option<f32>,
}

pub(crate) struct Shared {
    pub(crate) session: SdrSession,
    /// Never empty. `selected` names the one feeding the decoder and headset.
    receivers: Vec<Rx>,
    selected: ReceiverId,
    pub(crate) name: String,
    pub(crate) rate: f64,
    pub(crate) center_hz: Option<f64>,
    pub(crate) gain_db: Option<f64>,
    /// The open recording, for bookmarks.
    pub(crate) path: Option<PathBuf>,
    row: Vec<f32>,
    /// Set for a recording: samples due, added by [`Station::pace_iq`].
    pub(crate) replay: Option<f64>,
    /// Samples in the recording.
    length: u64,
    pub(crate) error: Option<String>,
    pub(crate) recorder: Option<IqRecorder>,
    /// Why a recording stopped by itself, until it has been shown.
    notice: Option<String>,
}

impl Shared {
    fn rx(&self) -> &Rx {
        self.receivers.iter().find(|r| r.id == self.selected).unwrap_or(&self.receivers[0])
    }

    pub(crate) fn selected_config(&self) -> ReceiverConfig {
        self.rx().config
    }
}

pub(crate) type Handle = Arc<Mutex<Shared>>;

pub(crate) fn lock(handle: &Handle) -> MutexGuard<'_, Shared> {
    handle.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn fail(e: impl ToString) -> StationError {
    StationError::new("sdr", e.to_string())
}

fn demod(name: &str) -> Result<Demod, StationError> {
    Ok(match name {
        "usb" => Demod::Usb,
        "lsb" => Demod::Lsb,
        "cw" => Demod::Cw { pitch_hz: 700.0 },
        "am" => Demod::Am,
        "fm" => Demod::Fm { deemphasis_us: Some(75.0) },
        // Flat audio, for data modems.
        "data-fm" => Demod::Fm { deemphasis_us: None },
        _ => return Err(fail("Choose USB, LSB, CW, AM or FM.")),
    })
}

pub(crate) fn demod_name(d: Demod) -> &'static str {
    match d {
        Demod::Usb => "usb",
        Demod::Lsb => "lsb",
        Demod::Cw { .. } => "cw",
        Demod::Am => "am",
        Demod::Fm { deemphasis_us: Some(_) } => "fm",
        Demod::Fm { deemphasis_us: None } => "data-fm",
    }
}

fn session(source: Box<dyn IqSource>, name: String, replay: bool) -> Result<Handle, StationError> {
    let info = source.info();
    let rate = info.sample_rate;
    let mut session = SdrSession::new(source, FFT, 10.0).map_err(fail)?;
    let config = ReceiverConfig { audio_rate: AUDIO_RATE, ..ReceiverConfig::new(0.0, Demod::Usb) };
    let receiver = session.receivers.add(config).map_err(fail)?;
    Ok(Arc::new(Mutex::new(Shared {
        session,
        receivers: vec![Rx { id: receiver, config, level_dbfs: None }],
        selected: receiver,
        name,
        rate,
        center_hz: info.center_hz,
        gain_db: None,
        path: None,
        row: Vec::new(),
        replay: replay.then_some(0.0),
        length: 0,
        error: None,
        recorder: None,
        notice: None,
    })))
}

struct SdrCapture(Handle);

impl Capture for SdrCapture {
    fn name(&self) -> String {
        lock(&self.0).name.clone()
    }

    fn sample_rate(&self) -> u32 {
        AUDIO_RATE
    }

    fn channels(&self) -> u16 {
        1
    }

    fn read(&mut self, out: &mut Vec<f32>) -> CaptureHealth {
        let shared = &mut *lock(&self.0);
        let max = match shared.replay.as_mut() {
            Some(due) => {
                // Never more than a second at once, so the station stays responsive.
                let n = due.min(shared.rate) as usize;
                *due = (*due - n as f64).min(shared.rate);
                n
            }
            None => shared.rate as usize,
        };
        if max > 0 && shared.error.is_none() {
            match shared.session.pump(max) {
                Ok(block) => {
                    if block.read.center_hz.is_some() {
                        shared.center_hz = block.read.center_hz;
                    }
                    if let Some(row) = block.rows.into_iter().last() {
                        shared.row = row;
                    }
                    let written =
                        shared.recorder.as_mut().map(|r| r.write(&block.iq, &block.read, shared.center_hz));
                    match written {
                        None | Some(Ok(true)) if !block.read.end => {}
                        None => {}
                        Some(result) => {
                            shared.recorder = None;
                            shared.notice = Some(match result {
                                Ok(_) => "IQ recording finished.".into(),
                                Err(e) => format!("IQ recording stopped: {e}"),
                            });
                        }
                    }
                    for audio in block.audio {
                        if let Some(rx) = shared.receivers.iter_mut().find(|r| r.id == audio.id) {
                            rx.level_dbfs = audio.level_dbfs.or(rx.level_dbfs);
                        }
                        if audio.id == shared.selected {
                            out.extend(audio.samples);
                        }
                    }
                    if block.read.end {
                        shared.error = Some("End of the recording.".into());
                    }
                }
                Err(e) => shared.error = Some(e.to_string()),
            }
        }
        CaptureHealth { dropped: 0, error: shared.error.clone() }
    }
}

impl Station {
    pub(crate) fn open_iq(&mut self, path: &str) -> Result<(), StationError> {
        let path = Path::new(path.trim());
        let reader = IqReader::open(path).map_err(fail)?;
        let info = reader.recording();
        let (length, start) = (info.samples, info.meta.start);
        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let handle = session(Box::new(reader), name, true)?;
        let rate = {
            let mut shared = lock(&handle);
            shared.path = Some(path.to_path_buf());
            shared.length = length;
            shared.rate
        };
        self.attach_sdr(handle, true)?;
        // The recording's own time and length, never this moment.
        if let Some(source) = self.source.as_mut() {
            source.info.utc_origin = start.map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
            source.info.duration_s = length as f64 / rate;
        }
        // The decoder is told that time too.
        self.restart_session()
    }

    /// Whether the source is an IQ recording being replayed, which can be paused
    /// and sought.
    pub(crate) fn iq_replay(&self) -> bool {
        self.sdr.is_some() && self.source.as_ref().is_some_and(|s| s.live.as_ref().is_some_and(|l| l.replay))
    }

    /// Lets `elapsed_s` of the recording be read.
    pub(crate) fn pace_iq(&mut self, elapsed_s: f64) {
        if !self.source.as_ref().is_some_and(|s| s.playing) {
            return;
        }
        let Some(handle) = self.sdr.as_ref() else { return };
        let shared = &mut *lock(handle);
        if let Some(due) = shared.replay.as_mut() {
            *due += elapsed_s.max(0.0) * shared.rate;
        }
    }

    /// Plays or pauses an IQ replay; from the end it starts again.
    pub(crate) fn play_iq(&mut self, on: bool) -> Result<(), StationError> {
        let handle = self.software_receiver()?;
        let ended = {
            let shared = lock(&handle);
            shared.session.source.position().is_some_and(|p| p >= shared.length)
        };
        if on && ended {
            self.seek_iq(0.0)?;
        }
        if let Some(source) = self.source.as_mut() {
            source.playing = on;
        }
        Ok(())
    }

    /// Moves an IQ replay. The decoder starts again from there.
    pub(crate) fn seek_iq(&mut self, seconds: f64) -> Result<(), StationError> {
        if !seconds.is_finite() {
            return Err(StationError::new("invalid_seek", "Seek time must be a number."));
        }
        let handle = self.software_receiver()?;
        let at = {
            let shared = &mut *lock(&handle);
            let sample = ((seconds.max(0.0) * shared.rate) as u64).min(shared.length);
            shared.session.source.seek(sample).map_err(fail)?;
            (shared.error, shared.replay) = (None, Some(0.0));
            (sample as f64 / shared.rate * f64::from(AUDIO_RATE)) as usize
        };
        if let Some(source) = self.source.as_mut() {
            source.samples.clear();
            (source.base, source.position, source.info.fault) = (at, at, None);
        }
        self.restart_session()?;
        self.rows.clear();
        self.next_row_at = at;
        Ok(())
    }

    /// Connects on its own thread: a server that does not answer must not hold up
    /// the station.
    pub(crate) fn connect_sdr(
        &mut self,
        address: &str,
        center_hz: u64,
        sample_rate: u32,
        gain_db: Option<f64>,
    ) {
        let address = address.trim().to_string();
        let config = RtlTcpConfig {
            center_hz: center_hz as f64,
            sample_rate,
            gain_db,
            ppm: 0,
            direct_sampling: if center_hz < 24_000_000 { 2 } else { 0 },
        };
        self.background_sdr(move || {
            let source = RtlTcp::connect(&address, config).map_err(fail)?;
            let handle = session(Box::new(source), format!("SDR {address}"), false)?;
            lock(&handle).gain_db = gain_db;
            Ok(handle)
        });
    }

    pub(crate) fn attach_sdr(&mut self, handle: Handle, replay: bool) -> Result<(), StationError> {
        let now = (self.clock)();
        let mut source = Source::from_capture(Box::new(SdrCapture(handle.clone())), now);
        source.info.provenance = if replay { "IQ recording" } else { "software-defined receiver" }.into();
        if let Some(live) = source.live.as_mut() {
            live.replay = replay;
        }
        source.info.live = !replay;
        self.load(source)?;
        self.sdr = Some(handle);
        self.follow_sdr();
        Ok(())
    }

    /// Keeps the shown dial frequency on the selected software receiver.
    pub(crate) fn follow_sdr(&mut self) {
        let Some(handle) = self.sdr.as_ref() else { return };
        let mut shared = lock(handle);
        let config = shared.selected_config();
        let dial = shared.center_hz.map(|c| (c + config.offset_hz).max(0.0) as u64);
        let mode = demod_name(config.demod).to_ascii_uppercase();
        let notice = shared.notice.take();
        drop(shared);
        if let Some(source) = self.source.as_mut() {
            (source.info.dial_hz, source.info.radio_mode) = (dial, Some(mode));
        }
        self.notice = notice.or_else(|| self.notice.take());
    }

    fn software_receiver(&self) -> Result<Handle, StationError> {
        self.sdr.clone().ok_or_else(|| fail("No software receiver is open."))
    }

    /// Moves or changes the selected receiver.
    pub(crate) fn set_sdr_receiver(&mut self, offset_hz: f64, mode: &str) -> Result<(), StationError> {
        let handle = self.software_receiver()?;
        let shared = &mut *lock(&handle);
        let id = shared.selected;
        let config = ReceiverConfig { offset_hz, demod: demod(mode)?, ..shared.selected_config() };
        shared.session.receivers.set(id, config).map_err(fail)?;
        if let Some(rx) = shared.receivers.iter_mut().find(|r| r.id == id) {
            rx.config = config;
        }
        Ok(())
    }

    pub(crate) fn add_sdr_receiver(&mut self, offset_hz: f64, mode: &str) -> Result<(), StationError> {
        let handle = self.software_receiver()?;
        let shared = &mut *lock(&handle);
        if shared.receivers.len() >= MAX_RECEIVERS {
            return Err(fail("Eight receivers is the most."));
        }
        let config = ReceiverConfig { offset_hz, demod: demod(mode)?, ..shared.selected_config() };
        let id = shared.session.receivers.add(config).map_err(fail)?;
        shared.receivers.push(Rx { id, config, level_dbfs: None });
        Ok(())
    }

    pub(crate) fn remove_sdr_receiver(&mut self, id: u32) -> Result<(), StationError> {
        let handle = self.software_receiver()?;
        let shared = &mut *lock(&handle);
        let id = ReceiverId(id);
        if id == shared.selected {
            return Err(fail("That receiver feeds the decoder; choose another first."));
        }
        if !shared.session.receivers.remove(id) {
            return Err(fail("No such receiver."));
        }
        shared.receivers.retain(|r| r.id != id);
        Ok(())
    }

    /// The decoder starts again, so nothing from the old receiver carries over.
    pub(crate) fn select_sdr_receiver(&mut self, id: u32) -> Result<(), StationError> {
        let handle = self.software_receiver()?;
        {
            let shared = &mut *lock(&handle);
            let id = ReceiverId(id);
            if !shared.receivers.iter().any(|r| r.id == id) {
                return Err(fail("No such receiver."));
            }
            if id == shared.selected {
                return Ok(());
            }
            shared.selected = id;
        }
        self.restart_session()?;
        self.follow_sdr();
        Ok(())
    }

    pub(crate) fn tune_sdr(&mut self, center_hz: u64) -> Result<(), StationError> {
        let handle = self.software_receiver()?;
        let shared = &mut *lock(&handle);
        shared.session.source.tune(center_hz as f64).map_err(fail)?;
        shared.center_hz = Some(center_hz as f64);
        Ok(())
    }

    pub(crate) fn sdr_status(&self) -> Reply {
        Reply::Sdr(self.sdr.as_ref().map(|handle| {
            let s = lock(handle);
            let rx = s.rx();
            SdrStatus {
                name: s.name.clone(),
                sample_rate: s.rate as u32,
                center_hz: s.center_hz,
                offset_hz: rx.config.offset_hz,
                demod: demod_name(rx.config.demod).into(),
                level_dbfs: rx.level_dbfs,
                row: s.row.clone(),
                receivers: s
                    .receivers
                    .iter()
                    .map(|r| SdrReceiverInfo {
                        id: r.id.0,
                        offset_hz: r.config.offset_hz,
                        demod: demod_name(r.config.demod).into(),
                        level_dbfs: r.level_dbfs,
                    })
                    .collect(),
                selected: s.selected.0,
                load: s.session.receivers.load(),
            }
        }))
    }
}
