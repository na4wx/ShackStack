use crate::live::{system_clock, AudioBackend, UnixClock};
use crate::rig::{PttMethod, RigLink, RigOpener, Setup};
use crate::source::{Sidecar, Source, KEEP_S};
use crate::txops::Running;
use crate::worker::Worker;
use crate::{registry::Registry, tx::Coordinator};
use shackstack_domain::alerts::{AlertRules, Alerter};
use shackstack_domain::module::{Field, ModeSession, Output, Picture, SessionConfig, Sink, Tagged};
use shackstack_domain::protocol::*;
use shackstack_dsp::SpectrumAnalyzer;
use shackstack_storage::Logbook;
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};

const MAX_EVENTS: usize = 2_000;
const MAX_ROWS: usize = 240;
/// Spectrum rows per second of source time.
const ROW_RATE: f64 = 30.0;
/// History rebuilt after a seek.
const PREROLL_S: f64 = 8.0;
/// Seconds between attempts to reopen a sound card that dropped out.
const REOPEN_S: f64 = 2.0;
/// Seconds between attempts to reconnect the radio after its link dropped out.
const RECONNECT_S: u64 = 2;
const BLOCK_S: f64 = 0.02;
/// (file stem under the fixtures directory, label)
const RECORDINGS: &[(&str, &str)] = &[
    ("practice-receive", "Explore a recording"),
    ("ft8-offair", "Explore an FT8 recording"),
    ("rtty-2125", "Explore an RTTY recording"),
    ("packet-1200", "Explore a packet recording"),
];

#[derive(Clone)]
struct RigArgs {
    model: String,
    address: String,
    baud: u32,
    ptt_method: String,
    ptt_port: String,
    rts_high: bool,
}

/// Nothing is arriving in real time: a file, or an IQ recording being replayed.
fn source_is_recording(source: Option<&Source>) -> bool {
    source.is_some_and(|s| s.live.as_ref().is_none_or(|l| l.replay))
}

pub(crate) struct Active {
    pub(crate) id: String,
    session: Worker,
}

pub struct Station {
    pub(crate) registry: Registry,
    pub(crate) active: Option<Active>,
    pub(crate) source: Option<Source>,
    pub(crate) audio: Option<Box<dyn AudioBackend>>,
    pub(crate) clock: UnixClock,
    pub(crate) rig: Option<RigLink>,
    /// How the radio was last connected, to open it again if its link drops out. Cleared by an
    /// explicit disconnect.
    rig_args: Option<RigArgs>,
    /// Whether that connection has ever answered; one that never did is not retried.
    rig_was_up: bool,
    rig_retry_at: Option<std::time::Instant>,
    pub(crate) opener: RigOpener,
    pub(crate) stop: crate::StopHandle,
    pub(crate) hand: Option<crate::hand_key::HandKey>,
    /// Hand key contacts last reported.
    pub(crate) hand_contacts: (bool, bool),
    pub(crate) profile: Profile,
    pub(crate) clock_status: Option<ClockStatus>,
    pub(crate) clock_error: Option<String>,
    pub(crate) clock_pending: Option<Receiver<Result<ClockStatus, String>>>,
    pub(crate) analyzer: SpectrumAnalyzer,
    pub(crate) rows: VecDeque<(u64, Vec<f32>)>,
    pub(crate) next_row: u64,
    pub(crate) next_row_at: usize,
    pub(crate) generation: u64,
    pub(crate) analysis_hz: f64,
    pub(crate) events: VecDeque<OutputEvent>,
    pub(crate) event_seq: u64,
    pub(crate) measurements: Vec<Field>,
    pub(crate) dropped: u64,
    pub(crate) out_tx: SyncSender<Tagged>,
    pub(crate) out_rx: Receiver<Tagged>,
    pub(crate) tx: Coordinator,
    pub(crate) radio_allowed: bool,
    pub(crate) radio_output: Option<String>,
    /// The radio's audio input and level, as chosen in Settings.
    pub(crate) radio_audio: Option<(String, f32)>,
    pub(crate) memory: Option<crate::clips::Recording>,
    pub(crate) transcriber: crate::transcribe::Transcriber,
    /// Repeater shift last set from here.
    pub(crate) tx_shift_hz: i64,
    pub(crate) talk: Option<crate::voice::Talk>,
    pub(crate) monitor: Option<crate::voice::Monitor>,
    /// Device ID of the live input being received.
    pub(crate) input_id: String,
    pub(crate) logbook: Logbook,
    pub(crate) live_log: Logbook,
    pub(crate) recordings_dir: PathBuf,
    pub(crate) export_dir: PathBuf,
    pub(crate) saved_dir: PathBuf,
    pub(crate) data_dir: PathBuf,
    pub(crate) exchange: Option<Running>,
    pub(crate) notice: Option<String>,
    /// Messages that finished going to the transmit output.
    pub(crate) sent: VecDeque<String>,
    pub(crate) tnc: Option<crate::inbox::Tnc>,
    pub(crate) heard: Vec<Heard>,
    pub(crate) alert_rules: AlertRules,
    pub(crate) alerter: Alerter,
    pub(crate) alerts: VecDeque<String>,
    pub(crate) online: crate::online::Online,
    pub(crate) sdr: Option<crate::sdr::Handle>,
    /// Live capture kept running while part of its buffer is replayed.
    pub(crate) parked: Option<(Source, Option<crate::sdr::Handle>)>,
    pub(crate) confirmations: crate::confirmations::Pending,
    pub(crate) band: crate::bandmon::Book,
    pub(crate) operating: crate::operating::State,
    pub(crate) callers: crate::callers::Callers,
    pub(crate) accessories: crate::accessories::Accessories,
    pub(crate) local_ai: crate::assist::LocalAi,
}

impl Station {
    pub fn new(registry: Registry, data_dir: PathBuf, recordings_dir: PathBuf) -> Result<Self, StationError> {
        let (out_tx, out_rx) = sync_channel(1024);
        let mut station = Self {
            registry,
            active: None,
            source: None,
            audio: None,
            clock: system_clock(),
            rig: None,
            rig_args: None,
            rig_was_up: false,
            rig_retry_at: None,
            opener: crate::rig::system_opener(),
            stop: Default::default(),
            hand: None,
            hand_contacts: (false, false),
            profile: Profile::default(),
            clock_status: None,
            clock_error: None,
            clock_pending: None,
            analyzer: SpectrumAnalyzer::new(2048),
            rows: VecDeque::new(),
            next_row: 0,
            next_row_at: 0,
            generation: 1,
            analysis_hz: 700.0,
            events: VecDeque::new(),
            event_seq: 0,
            measurements: Vec::new(),
            dropped: 0,
            out_tx,
            out_rx,
            tx: Coordinator::receive_only(),
            radio_allowed: false,
            radio_output: None,
            radio_audio: None,
            memory: None,
            transcriber: Default::default(),
            tx_shift_hz: 0,
            talk: None,
            monitor: None,
            input_id: String::new(),
            logbook: Logbook::open_practice(&data_dir)?,
            live_log: Logbook::open_live(&data_dir)?,
            recordings_dir,
            export_dir: data_dir.join("exports"),
            saved_dir: data_dir.join("recordings"),
            data_dir,
            exchange: None,
            notice: None,
            sent: VecDeque::new(),
            tnc: None,
            heard: Vec::new(),
            alert_rules: AlertRules::default(),
            alerter: Alerter::default(),
            alerts: VecDeque::new(),
            online: Default::default(),
            sdr: None,
            parked: None,
            confirmations: Default::default(),
            band: Default::default(),
            operating: Default::default(),
            callers: Default::default(),
            accessories: Default::default(),
            local_ai: Default::default(),
        };
        station.restore_profile()?;
        station.restore_online()?;
        station.restore_transcription()?;
        station.restore_operating()?;
        if let Some(text) = station.logbook.load_draft("station.alerts")? {
            station.alert_rules = serde_json::from_str(&text).unwrap_or_default();
        }
        let first = station.registry.entries.first().map(|e| e.manifest.id.clone());
        if let Some(id) = first {
            station.select_module(&id)?;
        }
        Ok(station)
    }

    pub fn handle(&mut self, command: Command) -> Result<Reply, StationError> {
        self.obey_stop();
        self.sync_accessories();
        match command {
            Command::Accessory { request } => return self.accessory(request),
            Command::LocalAi { request } => return self.local_ai(request),
            Command::Snapshot { after, modules_rev } => {
                let mut snapshot = self.snapshot(after);
                if snapshot.modules_rev == modules_rev {
                    snapshot.modules.clear();
                }
                return Ok(Reply::Snapshot(Box::new(snapshot)));
            }
            Command::LoadRecording { id } => {
                let path = self.recording_path(&id)?;
                self.load(Source::open(&path)?)?;
            }
            Command::OpenFile { path } => self.load(Source::open(std::path::Path::new(&path))?)?,
            Command::ListAudioInputs => {
                let inputs = self.backend()?.inputs().map_err(|e| StationError::new("audio", e))?;
                return Ok(Reply::AudioInputs(inputs));
            }
            Command::StartLive { device_id } => {
                if crate::remote_audio::is_remote_device(&device_id) {
                    return Err(StationError::new(
                        "audio",
                        "That is the connecting computer, not a radio's audio.",
                    ));
                }
                let capture = self.backend()?.open(&device_id).map_err(|e| StationError::new("audio", e))?;
                let now = (self.clock)();
                self.load(Source::from_capture(capture, now))?;
                self.input_id = device_id;
            }
            Command::SaveRecording { seconds } => return self.save_recording(seconds),
            Command::CheckClock { server } => {
                if server.trim().is_empty() || server.len() > 200 {
                    return Err(StationError::new("clock", "Name an NTP server."));
                }
                self.clock_error = None;
                self.clock_pending = Some(crate::clock::start(server.trim().to_string()));
            }
            Command::ConnectRig { model, address, baud, ptt_method, ptt_port, rts_high } => {
                let address = address.trim();
                if address.is_empty() || address.len() > 200 {
                    return Err(StationError::new("rig", "Give the radio's serial port."));
                }
                if !(1200..=115_200).contains(&baud) {
                    return Err(StationError::new("rig", "Baud rate must be 1200 to 115200."));
                }
                self.connect_rig(&model, address, baud, &ptt_method, ptt_port.trim(), rts_high)?;
            }
            Command::DisconnectRig => {
                self.rig_args = None;
                self.drop_rig();
            }
            Command::ListAudioOutputs => {
                let outputs = self.backend()?.outputs().map_err(|e| StationError::new("audio", e))?;
                return Ok(Reply::AudioOutputs(outputs));
            }
            Command::ArmRadioTransmit { output_id, level, minutes } => {
                self.arm_radio(&output_id, level, minutes)?
            }
            Command::SetRadioOutput { output_id, level } => self.set_radio_output(output_id, level)?,
            Command::TalkStart { mic_id } => self.start_talk(&mic_id)?,
            Command::TalkHold => self.hold_talk(),
            Command::TalkStop => self.stop_talk(),
            Command::SetMonitor { output_id, volume } => self.set_monitor(output_id, volume)?,
            Command::SetPower { watts } => self.set_power(watts)?,
            Command::TuneRadio { dial_hz, mode } => self.tune(dial_hz, mode.as_deref())?,
            Command::SetRepeater { shift, offset_hz, tone, tone_dhz, dcs_code } => {
                self.set_repeater(&shift, offset_hz, &tone, tone_dhz, dcs_code)?
            }
            Command::TuneAudio { hz, generation } => self.tune_audio(hz, generation)?,
            Command::HandKey { dit, dah, key, wpm, tone_hz, generation } => {
                self.hand_key_input(dit, dah, &key, wpm, tone_hz, generation)?
            }
            Command::MidiEvent { data } => return self.midi_event(&data),
            Command::GetMidiBindings => return Ok(Reply::MidiBindings(self.midi_bindings()?)),
            Command::SaveMidiBindings { bindings } => return self.save_midi_bindings(bindings),
            Command::RecordMemory { mic_id } => return self.record_memory(mic_id.as_deref()),
            Command::DeleteClip { name } => return self.delete_clip(&name),
            Command::Transcription => return Ok(self.transcription()),
            Command::SetTranscription { enabled, model } => self.set_transcription(enabled, &model)?,
            Command::DownloadSpeechModel { id } => self.download_model(&id)?,
            Command::CancelSpeechDownload => self.cancel_download(),
            Command::DeleteSpeechModel { id } => self.delete_model(&id)?,
            Command::ListFrequencies => return self.list_frequencies(),
            Command::SaveFrequency { entry } => return self.save_frequency(entry),
            Command::DeleteFrequency { id } => return self.delete_frequency(id),
            Command::RecallFrequency { id } => self.recall_frequency(id)?,
            Command::ListClips => return Ok(self.clips()),
            Command::ImportClip { path } => return self.import_clip(&path),
            Command::RecordClip { seconds } => return self.record_clip(seconds),
            Command::ListSerialPorts => {
                let ports = shackstack_rig::ports().map_err(|e| StationError::new("rig", e))?;
                return Ok(Reply::SerialPorts(ports));
            }
            Command::ListRadios => {
                let radios = shackstack_rig::MODELS
                    .iter()
                    .map(|m| RadioModel { id: m.id.into(), name: m.name.into() });
                return Ok(Reply::Radios(radios.collect()));
            }
            Command::ListProfiles => return Ok(Reply::Profiles(self.profiles()?)),
            Command::SaveProfile { profile } => return self.save_profile(profile),
            Command::DeleteProfile { name } => return self.delete_profile(&name),
            Command::ActivateProfile { name } => self.activate_profile(&name)?,
            Command::CloseSource => {
                self.source = None;
                self.sdr = None;
                self.parked = None;
                self.restart_session()?;
                self.rows.clear();
            }
            Command::Play if self.iq_replay() => self.play_iq(true)?,
            Command::Pause if self.iq_replay() => self.play_iq(false)?,
            Command::Play => {
                let source = self.recording()?;
                if source.position >= source.end() {
                    self.seek(0.0)?;
                }
                self.recording()?.playing = true;
            }
            Command::Pause => self.recording()?.playing = false,
            Command::Seek { seconds } => self.seek(seconds)?,
            Command::SelectAudioFrequency { hz, generation } => self.select_frequency(hz, generation)?,
            Command::SelectModule { id } => self.select_module(&id)?,
            Command::SetModuleEnabled { id, enabled } => self.set_enabled(&id, enabled)?,
            Command::ListMacros => return Ok(Reply::Macros(self.macros()?)),
            Command::SaveMacros { macros } => return Ok(Reply::Macros(self.save_macros(macros)?)),
            Command::ExpandMacro { template, call, rst } => {
                let contest = &self.operating.contest;
                let running = !contest.contest.is_empty();
                let serial = if running { contest.serial() } else { String::new() };
                let exchange = if running { contest.sent_exchange() } else { String::new() };
                let values = shackstack_domain::macros::Values {
                    mycall: &self.profile.callsign,
                    mygrid: &self.profile.grid,
                    call: &call,
                    rst: &rst,
                    serial: &serial,
                    exchange: &exchange,
                };
                let text = shackstack_domain::macros::expand(&template, &values)
                    .map_err(|e| StationError::new("macro", e))?;
                return Ok(Reply::Text(text));
            }
            Command::SetModuleSetting { id, key, value } => self.set_setting(&id, &key, value)?,
            Command::SetFftSize { size } => {
                if !(256..=16384).contains(&size) || !size.is_power_of_two() {
                    return Err(StationError::new(
                        "invalid_fft",
                        "FFT size must be a power of two, 256-16384.",
                    ));
                }
                self.analyzer = SpectrumAnalyzer::new(size as usize);
                self.rebuild_rows();
            }
            Command::StopTx => {
                self.exchange = None;
                self.talk = None;
                self.hand = None;
                let status = self.tx.stop();
                self.halt_operating();
                return Ok(Reply::Tx(status));
            }
            Command::SetContest { setting } => self.set_contest(setting)?,
            Command::LogContestContact { contact, received, practice } => {
                return Ok(Reply::Contact(self.log_contact(&contact, &received, practice)?))
            }
            Command::SetAssistant { settings } => self.set_assistant(settings)?,
            Command::AcknowledgeMessage { id, audio_hz, generation } => {
                self.fresh(generation)?;
                self.ready_radio()?;
                self.acknowledge(id, audio_hz)?;
            }
            Command::LinkStart { target, bandwidth_hz, listen, winlink, password, generation } => {
                self.fresh(generation)?;
                self.ready_radio()?;
                self.start_link(target, bandwidth_hz, listen, winlink, &password)?;
            }
            Command::LinkSend { text } => self.link_send(&text)?,
            Command::LinkDisconnect => self.link_disconnect()?,
            Command::LinkAbort => self.abort_link("aborted."),
            Command::NetStart { settings, generation } => {
                self.fresh(generation)?;
                if !settings.listen {
                    self.ready_radio()?;
                }
                self.start_net(settings)?;
            }
            Command::NetStop => self.stop_net(),
            Command::NetSend { to, content } => self.net_send(to.as_deref(), content)?,
            Command::NetPresent => self.net_present(),
            Command::ListNetMessages { all } => return Ok(Reply::NetMessages(self.net_messages(all)?)),
            Command::ClearNetMessages => self.clear_net_messages()?,
            Command::NetFile { id } => return Ok(Reply::NetFile(self.net_file(id)?)),
            Command::ArmTestTransmit { dial_hz, minutes } => self.arm_test(dial_hz, minutes)?,
            Command::TransmitMessage { text, audio_hz, parity, generation } => {
                self.fresh(generation)?;
                self.ready_radio()?;
                self.exchange = None;
                self.transmit_message(&text, audio_hz, parity)?;
            }
            Command::TransmitPicture { width, height, rgb, generation } => {
                self.fresh(generation)?;
                self.ready_radio()?;
                self.exchange = None;
                let rgb = shackstack_domain::module::from_base64(&rgb)
                    .ok_or_else(|| StationError::new("tx_message", "That is not a usable picture."))?;
                self.transmit_picture(&Picture { width, height, rgb })?;
            }
            Command::StartExchange { partner, audio_hz, parity, generation } => {
                self.fresh(generation)?;
                self.ready_radio()?;
                self.notice = None;
                let worked = partner.clone();
                self.start_exchange(partner, audio_hz, parity)?;
                if let Some(call) = worked {
                    self.remove_caller(Some(&call));
                }
            }
            Command::QueueCaller { call } => self.queue_caller(&call)?,
            Command::RemoveCaller { call } => self.remove_caller(call.as_deref()),
            Command::WorkCaller { call, audio_hz, generation } => {
                self.fresh(generation)?;
                self.work_caller(&call, audio_hz)?;
            }
            Command::SetQueueAuto { on, audio_hz } => self.callers.auto = on.then_some(audio_hz),
            Command::SetRepeat { repeat, generation } => {
                if repeat.is_some() {
                    self.fresh(generation)?;
                    self.exchange = None;
                    self.callers.auto = None;
                }
                self.set_repeat(repeat)?;
            }
            Command::StopExchange => {
                self.callers.auto = None;
                self.exchange = None;
                self.tx.unschedule();
            }
            Command::RequestTransmit { generation } => {
                // Immediate keying is not offered; only scheduled, checked jobs transmit.
                if self.conditions().replay {
                    return Err(StationError::new("tx_replay", "Transmit is disconnected during replay."));
                }
                self.fresh(generation)?;
                return Err(StationError::new("tx_unavailable", "No transmitter is connected."));
            }
            Command::SaveContact { contact, practice } => {
                return Ok(Reply::Contact(self.log_contact(&contact, "", practice)?));
            }
            Command::UpdateContact { id, contact, practice } => {
                return Ok(Reply::Contact(self.log(practice).update(id, &contact)?))
            }
            Command::DeleteContact { id, practice } => self.log(practice).delete(id)?,
            Command::ListContacts { query, practice } => {
                return Ok(Reply::Contacts(self.log(practice).list(&query)?))
            }
            Command::ImportAdif { text, practice, commit } => {
                return Ok(Reply::Import(self.log(practice).import(&text, commit)?))
            }
            Command::RollbackImport { batch, practice } => {
                self.log(practice).rollback_import(batch)?;
            }
            Command::OpenIq { path } => self.open_iq(&path)?,
            Command::ConnectSdr { address, center_hz, sample_rate, gain_db } => {
                self.connect_sdr(&address, center_hz, sample_rate, gain_db)
            }
            Command::TuneSdr { center_hz } => self.tune_sdr(center_hz)?,
            Command::SetSdrReceiver { offset_hz, demod } => self.set_sdr_receiver(offset_hz, &demod)?,
            Command::SdrStatus => return Ok(self.sdr_status()),
            Command::Winlink { address, telnet_password, password } => {
                self.winlink(&address, &telnet_password, &password)?
            }
            Command::Awards { practice } => return self.awards(practice),
            Command::Lookup { call, practice } => return self.lookup(&call, practice),
            Command::ExportCabrillo { contest, since, my_exchange, tags, practice } => {
                return self.export_cabrillo(&contest, &since, &my_exchange, tags, practice)
            }
            Command::ExportQsl { id, message, practice } => return self.export_qsl(id, &message, practice),
            Command::SetActivation { programme, reference } => self.set_activation(&programme, &reference)?,
            Command::ActivationStatus { practice } => return self.activation_status(practice),
            Command::ConnectCluster { address } => self.connect_cluster(&address)?,
            Command::DisconnectCluster => self.disconnect_cluster(),
            Command::ListSpots => return Ok(self.spots()),
            Command::PointRotator { address, azimuth, elevation } => {
                self.rotator(&address, Some((azimuth, elevation)))?
            }
            Command::StopRotator { address } => self.rotator(&address, None)?,
            Command::GridFromGps { address } => self.gps_grid(&address)?,
            Command::FetchSolar => self.fetch_solar(),
            Command::Solar => return Ok(Reply::Solar(self.online.solar.clone())),
            Command::UploadLog { account, since } => self.upload_log(account, &since)?,
            Command::SetReporting { psk_reporter, wsprnet } => self.set_reporting(psk_reporter, wsprnet)?,
            Command::Reporting => return Ok(self.reporting()),
            Command::SetMqtt { address, user, password } => {
                self.set_mqtt(address.as_deref(), &user, &password)?
            }
            Command::ListMessages => return Ok(Reply::Messages(self.messages()?)),
            Command::DraftMessage { to, body, transport } => {
                return Ok(Reply::Messages(self.draft_message(&to, &body, &transport)?))
            }
            Command::DeleteMessage { id } => return Ok(Reply::Messages(self.delete_message(id)?)),
            Command::ConnectTnc { address } => self.connect_tnc(&address)?,
            Command::DisconnectTnc => self.tnc = None,
            Command::GetAlertRules => return Ok(Reply::AlertRules(self.alert_rules.clone())),
            Command::SetAlertRules { rules } => return self.set_alert_rules(rules),
            Command::Map { practice } => return Ok(Reply::Map(self.map(practice)?)),
            Command::SetElements { text } => return self.set_elements(&text),
            Command::Satellites { hours } => return Ok(Reply::Satellites(self.satellites(hours)?)),
            Command::BackupLogs => return self.backup(),
            Command::ListBackups => return Ok(Reply::Backups(self.backups())),
            Command::RestoreBackup { name } => return self.restore(&name),
            Command::ExportAdif { practice } => return self.export(practice),
            Command::SaveDraft { key, value } => self.logbook.save_draft(&key, &value)?,
            Command::LoadDraft { key } => return Ok(Reply::Draft(self.logbook.load_draft(&key)?)),
            Command::StartIqRecording { format, max_seconds } => {
                self.start_iq_recording(&format, max_seconds)?
            }
            Command::StopIqRecording => return self.stop_iq_recording(),
            Command::RecorderStatus => return Ok(self.recorder_status()),
            Command::AddBookmark { label } => self.add_bookmark(&label)?,
            Command::DeleteBookmark { index } => self.delete_bookmark(index)?,
            Command::SeekBookmark { index } => self.seek_bookmark(index)?,
            Command::ReplayBuffer { back_s, seconds } => self.replay_buffer(back_s, seconds)?,
            Command::ReturnToLive => self.return_to_live()?,
            Command::AddSdrReceiver { offset_hz, demod } => self.add_sdr_receiver(offset_hz, &demod)?,
            Command::RemoveSdrReceiver { id } => self.remove_sdr_receiver(id)?,
            Command::SelectSdrReceiver { id } => self.select_sdr_receiver(id)?,
            Command::DownloadConfirmations { account, since } => {
                self.download_confirmations(account, &since)?
            }
            Command::PreviewConfirmations { source, text } => self.load_confirmations(&source, text)?,
            Command::ConfirmationStatus { practice } => return self.confirmation_status(practice),
            Command::ApplyConfirmations { practice } => return self.apply_confirmations(practice),
            Command::DiscardConfirmations => self.discard_confirmations(),
            Command::ListAttachments => return self.list_attachments(),
            Command::AttachFile { message_id, name, data } => {
                return self.attach_file(message_id, &name, &data)
            }
            Command::RemoveAttachment { message_id, name } => {
                return self.remove_attachment(message_id, &name)
            }
            Command::ExportQslCards { ids, message, practice } => {
                return self.export_qsl_cards(&ids, &message, practice)
            }
            Command::BandMonitor => return Ok(Reply::BandMonitor(self.band_report())),
        }
        Ok(Reply::Ok)
    }

    /// Advances playback or drains live capture. Call from a timer.
    pub fn tick(&mut self, elapsed_s: f64) {
        self.obey_stop();
        self.sync_accessories();
        self.poll_tnc();
        self.poll_online();
        self.drain_parked();
        self.advance_source(elapsed_s);
        self.reopen_rig();
        self.follow_sdr();
        self.drive_link();
        self.drive_net();
        self.drive_tx();
        self.drive_automation();
        self.drive_talk();
        self.pump_memory();
        self.poll_transcription();
        self.drive_hand_key();
    }

    /// A radio whose link dropped out (a USB cable pulled, say) is reconnected the way it was, as a
    /// sound card is. Only a connection that had answered is retried, never after an explicit
    /// disconnect, and not once transmitting has been armed or has faulted: then a person decides.
    fn reopen_rig(&mut self) {
        let Some(rig) = self.rig.as_ref() else { return };
        if rig.status.connected {
            (self.rig_was_up, self.rig_retry_at) = (true, None);
            return;
        }
        let may_retry = self.rig_was_up
            && rig.ended()
            && !self.tx.status().radiates
            && !matches!(
                self.tx.state(),
                TxState::Fault | TxState::Armed | TxState::Scheduled | TxState::Transmitting
            );
        let Some(args) = self.rig_args.clone().filter(|_| may_retry) else { return };
        let now = std::time::Instant::now();
        match self.rig_retry_at {
            Some(at) if now < at => return,
            None => {
                let why = rig.status.error.clone().unwrap_or_else(|| "no answer".into());
                self.notice = Some(format!(
                    "Radio link lost: {why}. Trying the same port again every {RECONNECT_S} s."
                ));
            }
            Some(_) => {}
        }
        let _ = self.connect_rig(
            &args.model,
            &args.address,
            args.baud,
            &args.ptt_method,
            &args.ptt_port,
            args.rts_high,
        );
        (self.rig_was_up, self.rig_retry_at) =
            (true, Some(now + std::time::Duration::from_secs(RECONNECT_S)));
    }

    /// Waits for the decoding of the audio read so far. For a caller that feeds
    /// audio faster than it would arrive.
    pub fn settle(&mut self) {
        self.guarded(|session| session.settle());
        self.drain_outputs();
    }

    /// Carries out a STOP pressed through a [`crate::StopHandle`].
    fn obey_stop(&mut self) {
        if self.stop.take() {
            self.exchange = None;
            self.talk = None;
            self.hand = None;
            self.tx.stop();
            self.halt_operating();
        }
    }

    /// STOP for hosts: releases without waiting for the engine lock.
    pub fn stop_handle(&self) -> crate::StopHandle {
        self.stop.clone()
    }

    pub fn set_rig_opener(&mut self, opener: RigOpener) {
        self.opener = opener;
    }

    fn advance_source(&mut self, elapsed_s: f64) {
        if let Some(rig) = self.rig.as_mut() {
            rig.poll();
            // A connected rig is the authority for a live source; it never rewrites a recording.
            if let Some(source) = self.source.as_mut().filter(|s| s.live.is_some()) {
                source.info.dial_hz = rig.status.dial_hz;
                source.info.radio_mode = rig.status.mode.clone();
            }
        }
        if let Some(result) = self.clock_pending.as_ref().and_then(|r| r.try_recv().ok()) {
            self.clock_pending = None;
            match result {
                Ok(status) => self.clock_status = Some(status),
                Err(e) => self.clock_error = Some(e),
            }
        }
        if self.source.as_ref().is_some_and(|s| s.live.is_some()) {
            self.pace_iq(elapsed_s);
            self.tick_live();
            return;
        }
        let Some(source) = self.source.as_mut().filter(|r| r.playing) else {
            self.drain_outputs();
            return;
        };
        let rate = source.rate();
        let owed = elapsed_s.max(0.0) * rate + source.carry;
        let remaining = (owed as usize).min(source.end() - source.position);
        source.carry = owed.fract();
        self.process_samples(remaining);
        let Some(r) = self.source.as_mut().filter(|r| r.position >= r.end()) else { return };
        r.playing = false;
        let end = r.seconds();
        self.guarded(|session| {
            session.source_ended(end);
            session.settle();
        });
        self.end_speech();
        self.drain_outputs();
    }

    /// A sound card that dropped out (a USB reset, say) is reopened by id, never swapped for another.
    fn reopen_input(&mut self, now: f64) {
        let Some(source) = self.source.as_mut().filter(|s| !s.playing) else { return };
        let Some(live) = source.live.as_mut().filter(|l| l.retry_at.is_some_and(|at| now >= at)) else {
            return;
        };
        live.retry_at = Some(now + REOPEN_S);
        let Ok(capture) =
            self.backend().and_then(|b| b.open(&self.input_id).map_err(|e| StationError::new("audio", e)))
        else {
            return;
        };
        let Some(source) = self.source.as_mut() else { return };
        let Some(live) = source.live.as_mut() else { return };
        (live.capture, live.dropped, live.retry_at) = (capture, 0, None);
        source.info.fault = None;
        source.info.dropped_samples = 0;
        source.playing = true;
        self.guarded(|session| session.gap());
    }

    fn tick_live(&mut self) {
        let now = (self.clock)();
        self.reopen_input(now);
        let Some(source) = self.source.as_mut() else { return };
        let Some(live) = source.live.as_mut() else { return };
        let replay = live.replay;
        if !source.playing {
            self.drain_outputs();
            return;
        }
        let before = source.samples.len();
        let health = live.capture.read(&mut source.samples);
        let fresh = source.samples.len() - before;
        let clipped = source.samples[before..].iter().filter(|s| s.abs() >= 0.999).count();
        source.info.clipped_samples = source.info.clipped_samples.saturating_add(clipped as u32);

        let mut gap = health.dropped > live.dropped;
        live.dropped = health.dropped;
        source.info.dropped_samples = health.dropped;
        // Sound-card and system clocks drift; re-anchor rather than let slots slide.
        if let Some(origin) = source.utc_origin_s().filter(|_| !replay) {
            if let Some(live) = source.live.as_mut() {
                let sample_time = origin
                    + live.time_offset
                    + source.samples.len() as f64 / source.info.sample_rate as f64
                    + source.base as f64 / f64::from(source.info.sample_rate);
                if fresh > 0 && (now - sample_time).abs() > 0.5 {
                    live.time_offset += now - sample_time;
                    gap = true;
                }
            }
        }
        let mut ended = false;
        if let Some(error) = health.error {
            source.playing = false;
            // The end of a recording is not a gap: what is buffered is decoded.
            ended = replay;
            gap |= !replay;
            let sound_card = !replay && self.sdr.is_none() && !self.input_id.is_empty();
            if let Some(live) = source.live.as_mut().filter(|_| sound_card) {
                live.retry_at = Some(now + REOPEN_S);
            }
            source.info.fault = Some(if replay {
                error
            } else if sound_card {
                format!("Audio input lost: {error}. Trying the same device again every {REOPEN_S} s.")
            } else {
                format!("Input lost: {error}. No other device was selected.")
            });
        }
        if gap {
            self.guarded(|session| session.gap());
        }
        self.play_monitor(before);
        self.process_samples(fresh);
        self.play_decoded_speech();
        if ended {
            let end = self.seconds_now();
            self.guarded(|session| {
                session.source_ended(end);
                session.settle();
            });
            self.drain_outputs();
        }
        if let Some(source) = self.source.as_mut() {
            if !replay {
                source.info.duration_s = source.seconds();
            }
            source.trim();
        }
    }

    fn process_samples(&mut self, mut remaining: usize) {
        let Some(source) = self.source.as_ref() else { return };
        let block = (BLOCK_S * source.rate()) as usize;
        while remaining > 0 {
            let n = remaining.min(block);
            self.advance(n);
            remaining -= n;
        }
        self.drain_outputs();
    }

    /// Speech a digital voice mode has decoded since the last call.
    pub(crate) fn take_speech(&mut self, out: &mut Vec<f32>) -> Option<u32> {
        let mut rate = None;
        self.guarded(|session| rate = session.take_audio(out));
        rate
    }

    /// Runs a module call; a panic quarantines the module and leaves receive running.
    pub(crate) fn guarded(&mut self, call: impl FnOnce(&mut Worker)) {
        let Some(active) = self.active.as_mut() else { return };
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            call(&mut active.session);
            active.session.fault()
        }));
        match outcome {
            Ok(None) => {}
            Ok(Some(reason)) => self.quarantine(&reason),
            Err(_) => self.quarantine("module panicked while processing samples"),
        }
    }

    fn advance(&mut self, n: usize) {
        let Some(source) = self.source.as_mut() else { return };
        let start = source.position;
        let start_s = source.seconds() + source.live.as_ref().map_or(0.0, |l| l.time_offset);
        source.position += n;
        // The borrow of the buffer must end before the module call.
        let block = source.slice(start, start + n).to_vec();
        if self.net_on() {
            let rate = self.source.as_ref().map_or(0, |s| s.info.sample_rate);
            self.feed_net(&block, rate);
        } else if self.operating.link.is_some() {
            let rate = self.source.as_ref().map_or(0, |s| s.info.sample_rate);
            self.feed_link(&block, rate);
        } else {
            // A live source is paced by the clock; a recording waits for its decodes.
            let recording = source_is_recording(self.source.as_ref());
            self.guarded(|session| {
                session.process(&block, start_s);
                if recording {
                    session.settle();
                }
            });
            let rate = self.source.as_ref().map_or(0, |s| s.info.sample_rate);
            self.hear_speech(&block, rate);
        }
        self.produce_rows();
        self.drain_outputs();
    }

    fn produce_rows(&mut self) {
        let Some(source) = self.source.as_ref() else { return };
        let step = (source.rate() / ROW_RATE) as usize;
        while self.next_row_at <= source.position {
            let at = self.next_row_at.saturating_sub(source.base);
            let row = self.analyzer.dbfs_ending_at(&source.samples, at);
            self.rows.push_back((self.next_row, row));
            self.next_row += 1;
            self.next_row_at += step;
            if self.rows.len() > MAX_ROWS {
                self.rows.pop_front();
            }
        }
    }

    fn rebuild_rows(&mut self) {
        self.rows.clear();
        let Some(source) = self.source.as_ref() else { return };
        let rate = source.rate();
        let step = (rate / ROW_RATE) as usize;
        let from = source.position.saturating_sub((PREROLL_S * rate) as usize).max(source.base);
        self.next_row_at = from.div_ceil(step) * step;
        self.produce_rows();
    }

    /// Rows with sequence >= `from`, little-endian:
    /// u32 generation, u32 bins, u32 rows, u32 first sequence, then f32 dBFS.
    pub fn spectrum_frame(&self, from: u32) -> Vec<u8> {
        let rows: Vec<&(u64, Vec<f32>)> = self.rows.iter().filter(|r| r.0 >= u64::from(from)).collect();
        let bins = self.analyzer.size() / 2;
        let first = rows.first().map_or(self.next_row, |r| r.0);
        let mut out = Vec::with_capacity(16 + rows.len() * bins * 4);
        for v in [self.generation as u32, bins as u32, rows.len() as u32, first as u32] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for (_, row) in rows {
            for v in row {
                out.extend_from_slice(&v.to_le_bytes());
            }
        }
        out
    }

    pub fn snapshot(&mut self, after: u64) -> Snapshot {
        self.drain_outputs();
        Snapshot {
            alerts: self.alerts.iter().cloned().collect(),
            talking: self.talk.is_some(),
            radio_ready: self.radio_ready(),
            radio_allowed: self.radio_allowed,
            callers: self.callers.list.clone(),
            queue_auto: self.callers.auto.is_some(),
            repeat: self.repeat_status(),
            radio_output: self.radio_audio.clone().map(|(output_id, level)| RadioOutput { output_id, level }),
            monitor_id: self.monitor.as_ref().map(|m| m.id.clone()),
            tnc: self.tnc.as_ref().map(|t| t.status()),
            recordings: self.recording_list(),
            rig: self.rig.as_ref().map(|r| r.status.clone()),
            repeater: self.repeater_support(),
            profile: self.profile.clone(),
            clock: self.clock_status.clone(),
            clock_error: self.clock_error.clone(),
            generation: self.generation,
            source: self.source.as_ref().map(|r| r.info.clone()),
            playing: self.source.as_ref().is_some_and(|r| r.playing),
            position_s: self.source.as_ref().map_or(0.0, Source::seconds),
            analysis_hz: self.analysis_hz,
            fft_size: self.analyzer.size() as u32,
            active_module: self.active.as_ref().map(|a| a.id.clone()),
            modules_rev: self.registry.revision(),
            modules: self.registry.status(),
            settings: self.active.as_ref().map(|a| self.settings_for(&a.id)).unwrap_or_default(),
            sent: self.sent.iter().cloned().collect(),
            events: self.events.iter().filter(|e| e.seq > after).cloned().collect(),
            measurements: self.measurements.clone(),
            tx: self.tx.status(),
            exchange: self.exchange.as_ref().map(|r| r.exchange.summary()),
            exchange_next: self.exchange.as_ref().and_then(|r| r.exchange.next_message()),
            operating: self.operating_status(),
            notice: self.notice.clone(),
            dropped_outputs: self.dropped,
        }
    }

    /// The current recording; live sources cannot be paused or sought.
    fn recording(&mut self) -> Result<&mut Source, StationError> {
        match self.source.as_mut() {
            Some(s) if s.live.is_none() => Ok(s),
            Some(_) => Err(StationError::new("live_source", "Live input cannot be paused or sought.")),
            None => Err(StationError::new("no_source", "Open a recording first.")),
        }
    }

    pub(crate) fn backend(&self) -> Result<&dyn AudioBackend, StationError> {
        self.audio
            .as_deref()
            .ok_or_else(|| StationError::new("audio", "This station has no audio input support."))
    }

    pub(crate) fn release_hardware(&mut self) -> Result<(), StationError> {
        self.tx.stop();
        self.drop_rig();
        self.source = None;
        self.parked = None;
        self.rows.clear();
        self.restart_session()
    }

    pub(crate) fn kv(&self) -> &Logbook {
        &self.logbook
    }

    pub(crate) fn profile_mut(&mut self) -> &mut Profile {
        &mut self.profile
    }

    /// Unkeys through the link before closing it.
    pub(crate) fn drop_rig(&mut self) {
        if self.tx.status().radiates {
            self.exchange = None;
            self.tx.detach();
        }
        self.tx_shift_hz = 0;
        self.stop.watch_rig(None);
        self.rig = None;
    }

    pub(crate) fn connect_rig(
        &mut self,
        model: &str,
        address: &str,
        baud: u32,
        ptt_method: &str,
        ptt_port: &str,
        rts_high: bool,
    ) -> Result<(), StationError> {
        let fail = |e: String| StationError::new("rig", e);
        let ptt = PttMethod::parse(ptt_method).ok_or_else(|| fail("Unknown PTT method.".into()))?;
        if ptt_port.len() > 200 {
            return Err(fail("The PTT port name is too long.".into()));
        }
        if rts_high && matches!(ptt, PttMethod::Line(shackstack_rig::Line::Rts)) {
            return Err(fail("RTS cannot be held high when it is the PTT line.".into()));
        }
        if rts_high && address.starts_with("tcp://") {
            return Err(fail("A network connection has no RTS line.".into()));
        }
        self.drop_rig(); // release the port before reopening it
        let line = matches!(ptt, PttMethod::Line(_));
        // Only a host that may transmit ever touches a PTT line.
        let open_line = line && self.radio_allowed;
        let setup = Setup {
            address: address.to_string(),
            baud,
            ptt,
            ptt_port: ptt_port.to_string(),
            rts_high,
            open_line,
        };
        let link = RigLink::start(model, setup, self.opener.clone(), self.stop.flag()).map_err(fail)?;
        self.stop.watch_rig(Some(link.ptt()));
        self.rig = Some(link);
        self.rig_args = Some(RigArgs {
            model: model.into(),
            address: address.into(),
            baud,
            ptt_method: ptt_method.into(),
            ptt_port: ptt_port.into(),
            rts_high,
        });
        (self.rig_was_up, self.rig_retry_at) = (false, None);
        if line && !open_line {
            self.notice = Some("The PTT line was left closed: this host cannot transmit.".into());
        }
        Ok(())
    }

    pub fn set_audio(&mut self, audio: Box<dyn AudioBackend>) {
        self.audio = Some(audio);
    }

    pub fn set_clock(&mut self, clock: UnixClock) {
        self.clock = clock;
    }

    fn saved_stems(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(&self.saved_dir) else { return Vec::new() };
        let mut stems: Vec<String> = entries
            .filter_map(|e| {
                let path = e.ok()?.path();
                (path.extension()? == "wav").then(|| path.file_stem()?.to_str().map(String::from))?
            })
            .collect();
        stems.sort();
        stems.reverse();
        stems
    }

    fn recording_list(&self) -> Vec<RecordingInfo> {
        let bundled = RECORDINGS
            .iter()
            .filter(|r| self.recordings_dir.join(format!("{}.wav", r.0)).is_file())
            .map(|r| RecordingInfo { id: r.0.into(), label: r.1.into() });
        let saved = self
            .saved_stems()
            .into_iter()
            .take(20)
            .map(|s| RecordingInfo { id: format!("saved:{s}"), label: s });
        bundled.chain(saved).collect()
    }

    fn recording_path(&self, id: &str) -> Result<PathBuf, StationError> {
        let unknown = || StationError::new("unknown_recording", "No such recording.");
        if let Some(stem) = id.strip_prefix("saved:") {
            // Only names that are actually listed, so an ID cannot traverse paths.
            let found = self.saved_stems().into_iter().find(|s| s == stem).ok_or_else(unknown)?;
            return Ok(self.saved_dir.join(format!("{found}.wav")));
        }
        let found = RECORDINGS.iter().find(|r| r.0 == id).ok_or_else(unknown)?;
        Ok(self.recordings_dir.join(format!("{}.wav", found.0)))
    }

    fn save_recording(&mut self, seconds: u32) -> Result<Reply, StationError> {
        let io = |e: std::io::Error| StationError::new("recording", e.to_string());
        let source = self
            .source
            .as_ref()
            .filter(|s| s.live.is_some())
            .ok_or_else(|| StationError::new("no_source", "Only live input can be saved."))?;
        let rate = source.info.sample_rate;
        let want = (seconds.clamp(1, KEEP_S as u32) as usize) * rate as usize;
        let from = source.end().saturating_sub(want).max(source.base);
        if from == source.end() {
            return Err(StationError::new("recording", "Nothing has been captured yet."));
        }
        let offset = source.live.as_ref().map_or(0.0, |l| l.time_offset);
        let start = source.utc_origin_s().map(|o| o + offset + from as f64 / source.rate());
        let time = start.and_then(|t| chrono::DateTime::from_timestamp_millis((t * 1000.0) as i64));
        let stem = time.map_or_else(|| "rx".into(), |t| format!("rx-{}", t.format("%Y%m%dT%H%M%S%3fZ")));
        std::fs::create_dir_all(&self.saved_dir).map_err(io)?;
        let path = self.saved_dir.join(format!("{stem}.wav"));
        shackstack_dsp::save_wav(&path, source.slice(from, source.end()), rate)
            .map_err(|e| StationError::new("recording", e.to_string()))?;
        let sidecar = Sidecar {
            name: Some(stem),
            provenance: Some(format!("Live capture from {}", source.info.name)),
            utc_origin: time.map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
            dial_hz: source.info.dial_hz,
            radio_mode: source.info.radio_mode.clone(),
        };
        let text = serde_json::to_string_pretty(&sidecar)
            .map_err(|e| StationError::new("recording", e.to_string()))?;
        std::fs::write(path.with_extension("json"), text).map_err(io)?;
        Ok(Reply::Saved { path: path.display().to_string() })
    }

    pub(crate) fn load(&mut self, source: Source) -> Result<(), StationError> {
        self.sdr = None;
        self.parked = None;
        self.tx.disarm();
        let live = source.live.is_some();
        self.source = Some(source);
        self.next_row_at = 0;
        self.rows.clear();
        self.restart_session()?;
        if !live {
            self.produce_rows();
        }
        Ok(())
    }

    pub(crate) fn seek(&mut self, seconds: f64) -> Result<(), StationError> {
        if self.iq_replay() {
            return self.seek_iq(seconds);
        }
        let source = self.recording()?;
        if !seconds.is_finite() {
            return Err(StationError::new("invalid_seek", "Seek time must be a number."));
        }
        let target = (seconds.max(0.0) * source.rate()) as usize;
        source.position = target.min(source.end());
        source.carry = 0.0;
        self.restart_session()?;
        self.rebuild_rows();
        Ok(())
    }

    pub(crate) fn fresh(&self, generation: u64) -> Result<(), StationError> {
        if generation != self.generation {
            return Err(StationError::new("tx_stale", "The request belongs to an earlier session."));
        }
        Ok(())
    }

    fn select_frequency(&mut self, hz: f64, generation: u64) -> Result<(), StationError> {
        if generation != self.generation {
            return Err(StationError::new("stale", "The display changed; select again."));
        }
        let nyquist = self.source.as_ref().map_or(24_000.0, |r| r.rate() / 2.0);
        if !hz.is_finite() || !(50.0..nyquist).contains(&hz) {
            return Err(StationError::new("out_of_range", "Tone is outside the source passband."));
        }
        self.analysis_hz = hz;
        self.measurements.clear();
        if let Some(a) = self.active.as_mut() {
            a.session.set_analysis_frequency(hz);
        }
        Ok(())
    }

    /// Prepares the new session first; on failure the current one keeps running.
    pub(crate) fn select_module(&mut self, id: &str) -> Result<(), StationError> {
        self.close_link();
        self.close_net();
        let sample_rate = self.source.as_ref().map_or(12_000, |r| r.info.sample_rate);
        let utc_origin_s = self.source.as_ref().and_then(Source::utc_origin_s);
        let mut config = SessionConfig::new(sample_rate, self.analysis_hz);
        config.utc_origin_s = utc_origin_s;
        config.settings = self.settings_for(id);
        let generation = self.generation + 1;
        let sink = Sink::new(generation, self.out_tx.clone());
        let entry = self
            .registry
            .get_mut(id)
            .ok_or_else(|| StationError::new("unknown_module", format!("No module {id}.")))?;
        if !entry.enabled {
            return Err(StationError::new(
                "module_disabled",
                format!("{} is disabled.", entry.manifest.name),
            ));
        }
        let session = catch_unwind(AssertUnwindSafe(|| entry.provider.create(config, sink)))
            .map_err(|_| StationError::new("module_failed", "Module crashed while starting."))?
            .map_err(|e| StationError::new("module_failed", e.to_string()))?;
        self.retire();
        self.tx.disarm();
        self.exchange = None;
        self.callers = Default::default();
        let _ = self.set_repeat(None);
        self.generation = generation;
        self.active = Some(Active { id: id.into(), session: Worker::new(session, sample_rate) });
        self.open_net();
        Ok(())
    }

    /// New generation for the same module (seek or source change).
    pub(crate) fn restart_session(&mut self) -> Result<(), StationError> {
        match self.active.as_ref().map(|a| a.id.clone()) {
            Some(id) => self.select_module(&id),
            None => {
                self.retire();
                self.generation += 1;
                Ok(())
            }
        }
    }

    /// A fresh session for the current mode in the same generation, keeping what
    /// is on screen; used when a link hands the modem back.
    pub(crate) fn revive_session(&mut self) {
        let Some(id) = self.active.as_ref().map(|a| a.id.clone()) else { return };
        let sample_rate = self.source.as_ref().map_or(12_000, |r| r.info.sample_rate);
        let mut config = SessionConfig::new(sample_rate, self.analysis_hz);
        config.utc_origin_s = self.source.as_ref().and_then(Source::utc_origin_s);
        config.settings = self.settings_for(&id);
        let sink = Sink::new(self.generation, self.out_tx.clone());
        let Some(entry) = self.registry.get_mut(&id) else { return };
        let session = catch_unwind(AssertUnwindSafe(|| entry.provider.create(config, sink)));
        match session {
            Ok(Ok(session)) => {
                let session = Worker::new(session, sample_rate);
                if let Some(mut old) = self.active.replace(Active { id, session }) {
                    let _ = catch_unwind(AssertUnwindSafe(|| old.session.close()));
                }
            }
            _ => self.quarantine("module could not restart after the link"),
        }
    }

    fn retire(&mut self) {
        if let Some(mut old) = self.active.take() {
            let _ = catch_unwind(AssertUnwindSafe(|| old.session.close()));
        }
        while self.out_rx.try_recv().is_ok() {}
        self.events.clear();
        self.measurements.clear();
    }

    pub(crate) fn settings_for(&self, id: &str) -> std::collections::BTreeMap<String, f64> {
        let stored = self.logbook.load_draft(&format!("settings.{id}")).ok().flatten();
        stored.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn set_setting(&mut self, id: &str, key: &str, value: f64) -> Result<(), StationError> {
        let invalid = || StationError::new("invalid_setting", "Unknown setting or value out of range.");
        let spec = self
            .registry
            .get_mut(id)
            .and_then(|e| e.manifest.settings.iter().find(|s| s.key == key))
            .ok_or_else(invalid)?;
        if !(value >= spec.min && value <= spec.max) {
            return Err(invalid());
        }
        let mut values = self.settings_for(id);
        values.insert(key.to_string(), value);
        let text = serde_json::to_string(&values).map_err(|_| invalid())?;
        self.logbook.save_draft(&format!("settings.{id}"), &text)?;
        if self.active.as_ref().is_some_and(|a| a.id == id) {
            self.restart_session()?;
        }
        Ok(())
    }

    fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), StationError> {
        let entry = self
            .registry
            .get_mut(id)
            .ok_or_else(|| StationError::new("unknown_module", format!("No module {id}.")))?;
        entry.enabled = enabled;
        if enabled {
            entry.fault = None;
        } else if self.active.as_ref().is_some_and(|a| a.id == id) {
            self.retire();
            self.generation += 1;
        }
        Ok(())
    }

    fn quarantine(&mut self, reason: &str) {
        if let Some(id) = self.active.as_ref().map(|a| a.id.clone()) {
            if let Some(entry) = self.registry.get_mut(&id) {
                entry.enabled = false;
                entry.fault = Some(reason.into());
            }
            self.retire();
            self.generation += 1;
        }
    }

    fn set_alert_rules(&mut self, mut rules: AlertRules) -> Result<Reply, StationError> {
        let bad = || StationError::new("alerts", "Up to 50 callsigns of 20 characters.");
        rules.watch.retain(|w| !w.trim().is_empty());
        if rules.watch.len() > 50 || rules.watch.iter().any(|w| w.len() > 20) {
            return Err(bad());
        }
        let text = serde_json::to_string(&rules).map_err(|_| bad())?;
        self.logbook.save_draft("station.alerts", &text)?;
        self.alert_rules = rules;
        Ok(Reply::AlertRules(self.alert_rules.clone()))
    }

    fn alert_on(&mut self, output: &Output) {
        let Output::Decode { message, .. } = output else { return };
        let replay = self.source.as_ref().is_some_and(|s| s.live.is_none());
        let now = self.utc();
        for call in self.alerter.check(&self.alert_rules, &self.profile.callsign, message, now) {
            let prefix = if replay { "Replay: " } else { "" };
            self.alerts.push_back(format!("{prefix}{call} heard: {message}"));
            if self.alerts.len() > 10 {
                self.alerts.pop_front();
            }
        }
    }

    pub(crate) fn event(&mut self, at_s: f64, output: Output) {
        self.alert_on(&output);
        self.note_heard(&output);
        self.note_station(&output);
        self.event_seq += 1;
        self.events.push_back(OutputEvent { seq: self.event_seq, at_s, output });
        if self.events.len() > MAX_EVENTS {
            self.events.pop_front();
        }
    }

    pub(crate) fn seconds_now(&self) -> f64 {
        self.source.as_ref().map_or(0.0, Source::seconds)
    }

    pub(crate) fn drain_outputs(&mut self) {
        while let Ok(t) = self.out_rx.try_recv() {
            if t.generation != self.generation {
                self.dropped += 1;
                continue;
            }
            match t.output {
                Output::Measurements { fields } => self.measurements = fields,
                Output::Message { from, to, body, transport, number } => {
                    self.received(from.clone(), to.clone(), body.clone(), transport.clone(), number);
                    self.assist(&from, &to, &body, &transport);
                }
                Output::Position { station, lat, lon } => self.heard_at(station, lat, lon),
                output @ (Output::Text { .. } | Output::Decode { .. } | Output::ImageRow { .. }) => {
                    if let Output::Decode { message, snr_db, .. } = &output {
                        self.exchange_heard(message, *snr_db);
                        self.note_caller(&output);
                    }
                    self.note_decode(&output);
                    self.event(t.at_s, output);
                }
            }
        }
    }

    /// Practice and live contacts are separate databases.
    pub(crate) fn log(&self, practice: bool) -> &Logbook {
        if practice {
            &self.logbook
        } else {
            &self.live_log
        }
    }

    fn export(&self, practice: bool) -> Result<Reply, StationError> {
        let text = self.log(practice).export_adif()?;
        let io = |e: std::io::Error| StationError::new("export", e.to_string());
        std::fs::create_dir_all(&self.export_dir).map_err(io)?;
        let name = if practice { "shackstack-practice.adi" } else { "shackstack-log.adi" };
        let path = self.export_dir.join(name);
        std::fs::write(&path, &text).map_err(io)?;
        Ok(Reply::Export { path: path.display().to_string(), text })
    }

    fn backups(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.data_dir.join("backups")) else { return Vec::new() };
        let mut names: Vec<String> = entries
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(".sqlite"))
            .collect();
        names.sort();
        names.reverse();
        names
    }

    fn backup(&mut self) -> Result<Reply, StationError> {
        let dir = self.data_dir.join("backups");
        std::fs::create_dir_all(&dir).map_err(|e| StationError::new("backup", e.to_string()))?;
        let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%S%3f");
        for practice in [false, true] {
            let kind = if practice { "practice" } else { "live" };
            self.log(practice).backup_to(&dir.join(format!("{stamp}-{kind}.sqlite")))?;
        }
        Ok(Reply::Backups(self.backups()))
    }

    fn restore(&mut self, name: &str) -> Result<Reply, StationError> {
        // Only listed names, so a request cannot reach other files.
        if !self.backups().iter().any(|n| n == name) {
            return Err(StationError::new("backup", "No such backup."));
        }
        let practice = name.ends_with("-practice.sqlite");
        let path = self.data_dir.join("backups").join(name);
        Ok(Reply::Import(self.log(practice).restore_from(&path)?))
    }
}
