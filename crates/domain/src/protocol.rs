//! Client <-> engine protocol. TypeScript bindings are generated from these.

use crate::module::{ExchangeSummary, Field, ModuleManifest, Output};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Command {
    /// Antennas, switch, tuner, amplifier and battery.
    Accessory {
        request: crate::accessory::AccessoryRequest,
    },
    /// The optional local assistant.
    LocalAi {
        request: crate::assist::LocalAiRequest,
    },
    /// The contest being operated; an empty name ends it.
    SetContest {
        setting: crate::operating::ContestSetting,
    },
    /// Logs a contact with the exchange received from the other station.
    LogContestContact {
        contact: NewContact,
        received: String,
        practice: bool,
    },
    /// Automatic replies, store and forward and heartbeats.
    SetAssistant {
        settings: crate::operating::AssistantSettings,
    },
    /// Sends the APRS acknowledgement of a numbered message.
    AcknowledgeMessage {
        #[ts(type = "number")]
        id: u64,
        audio_hz: f64,
        #[ts(type = "number")]
        generation: u64,
    },
    /// Opens a connected session under the current arm; every burst it makes
    /// goes through the transmit coordinator. With no `target` it only listens.
    LinkStart {
        target: Option<String>,
        bandwidth_hz: u32,
        listen: bool,
        /// Exchange Winlink mail once connected.
        winlink: bool,
        /// The Winlink account password, used for this session and not stored.
        password: String,
        #[ts(type = "number")]
        generation: u64,
    },
    LinkSend {
        text: String,
    },
    /// Ends the session, telling the other station.
    LinkDisconnect,
    /// Ends the session at once without transmitting anything more.
    LinkAbort,
    /// Switches the chat and file network on. From then it transmits by itself,
    /// through the transmit coordinator, until switched off or STOP.
    NetStart {
        settings: crate::net::NetSettings,
        #[ts(type = "number")]
        generation: u64,
    },
    /// Says goodbye to the net and switches it off.
    NetStop,
    /// Sends to one station on the net, or to everyone when `to` is `None`.
    NetSend {
        to: Option<String>,
        content: crate::net::NetContent,
    },
    /// The operator is at the controls.
    NetPresent,
    /// The content of a message that is a file.
    NetFile {
        id: u32,
    },
    /// Messages of the chat and file network: the latest, or `all` that are kept.
    ListNetMessages {
        all: bool,
    },
    /// Deletes every kept message and file of the network.
    ClearNetMessages,
    GetAlertRules,
    SetAlertRules {
        rules: crate::alerts::AlertRules,
    },
    ListMessages,
    /// Keeps an outgoing draft. Drafts are never sent by themselves.
    DraftMessage {
        to: String,
        body: String,
        transport: String,
    },
    DeleteMessage {
        #[ts(type = "number")]
        id: u64,
    },
    ConnectTnc {
        address: String,
    },
    DisconnectTnc,
    /// Contacts with grids, the terminator and paths from the profile grid.
    Map {
        practice: bool,
    },
    SetElements {
        text: String,
    },
    Satellites {
        hours: f64,
    },
    /// Current state plus module outputs newer than `after`.
    Snapshot {
        #[ts(type = "number")]
        after: u64,
        /// The `modules_rev` already held; the list is left out while it matches.
        #[serde(default)]
        modules_rev: u32,
    },
    /// Opens one of the recordings listed in the snapshot.
    LoadRecording {
        id: String,
    },
    CloseSource,
    SetModuleSetting {
        id: String,
        key: String,
        value: f64,
    },
    ListMacros,
    SaveMacros {
        macros: Vec<Macro>,
    },
    /// Fills a macro's variables. Text only; nothing is sent or executed.
    ExpandMacro {
        template: String,
        call: String,
        rst: String,
    },
    /// Read-only. `address` is a serial device or `tcp://host:port`.
    ConnectRig {
        model: String,
        address: String,
        baud: u32,
        /// How to key: `cat` (or empty), `rts`, `dtr` or `vox`.
        #[serde(default)]
        ptt_method: String,
        /// Serial port carrying the RTS or DTR line; empty for the CAT port.
        #[serde(default)]
        ptt_port: String,
        /// Hold RTS high on the CAT port, for a radio that answers only then.
        #[serde(default)]
        rts_high: bool,
    },
    DisconnectRig,
    ListRadios,
    ListSerialPorts,
    ListAudioOutputs,
    /// Arms the radio itself, on the frequency it reports. Locked by default.
    ArmRadioTransmit {
        output_id: String,
        /// 0.01 to 1.0 of full scale.
        level: f32,
        minutes: u32,
    },
    /// Recorded voice messages.
    ListClips,
    ListFrequencies,
    SaveFrequency {
        entry: crate::frequency::SavedFrequency,
    },
    DeleteFrequency {
        #[ts(type = "number")]
        id: u64,
    },
    /// Tunes the radio to a saved frequency with its repeater settings.
    RecallFrequency {
        #[ts(type = "number")]
        id: u64,
    },
    /// Voice-to-text settings, models and recent transcripts.
    Transcription,
    SetTranscription {
        enabled: bool,
        model: String,
    },
    DownloadSpeechModel {
        id: String,
    },
    CancelSpeechDownload,
    DeleteSpeechModel {
        id: String,
    },
    /// Starts recording a voice memory from this microphone; `None` stops and keeps it.
    RecordMemory {
        mic_id: Option<String>,
    },
    DeleteClip {
        name: String,
    },
    /// Changes the radio's frequency, mode or both, and disarms transmit.
    /// Sets the radio's transmit power. Nothing is keyed.
    SetPower {
        watts: u16,
    },
    TuneRadio {
        #[ts(type = "number | null")]
        dial_hz: Option<u64>,
        mode: Option<String>,
    },
    /// FM repeater settings: `simplex`, `plus` or `minus`; `off`, `encode` or
    /// `squelch`; the CTCSS tone in tenths of a hertz.
    SetRepeater {
        shift: String,
        offset_hz: u32,
        tone: String,
        tone_dhz: u16,
        /// DCS code as printed (023 is 23), for `dcs-encode` and `dcs-squelch`.
        #[serde(default)]
        dcs_code: u16,
    },
    /// Moves the radio so that what is heard at `hz` in the audio lands on the
    /// decoder's tone. Live input only; refused while transmitting.
    TuneAudio {
        hz: f64,
        #[ts(type = "number")]
        generation: u64,
    },
    /// The hand key's contacts, sent on every change and repeated while either
    /// is closed. `key` is `straight`, `iambic-a` or `iambic-b`. Keys only
    /// while transmit is armed.
    HandKey {
        dit: bool,
        dah: bool,
        key: String,
        wpm: f64,
        tone_hz: f64,
        #[ts(type = "number")]
        generation: u64,
    },
    /// One MIDI message from a controller. STOP is acted on at once; anything
    /// else is returned for the operator's screen to carry out.
    MidiEvent {
        data: Vec<u8>,
    },
    GetMidiBindings,
    SaveMidiBindings {
        bindings: Vec<MidiBinding>,
    },
    /// Hold-to-talk: keys and sends the microphone until [`Command::TalkStop`],
    /// or until [`Command::TalkHold`] stops arriving.
    /// The radio's audio input, chosen once in Settings; `None` for no radio.
    SetRadioOutput {
        output_id: Option<String>,
        level: f32,
    },
    TalkStart {
        mic_id: String,
    },
    TalkHold,
    TalkStop,
    /// Plays received audio to a headset; `None` stops it.
    SetMonitor {
        output_id: Option<String>,
        /// 1 is as received; up to 4 amplifies it.
        volume: f32,
    },
    ImportClip {
        path: String,
    },
    /// Keeps the last `seconds` of live input as a voice message.
    RecordClip {
        seconds: u32,
    },
    ListProfiles,
    SaveProfile {
        profile: Profile,
    },
    DeleteProfile {
        name: String,
    },
    /// Releases the current source and rig, then uses this profile.
    ActivateProfile {
        name: String,
    },
    /// Queries an NTP server the operator names. Nothing is contacted otherwise.
    CheckClock {
        server: String,
    },
    ListAudioInputs,
    StartLive {
        device_id: String,
    },
    /// Opens a WAV file on the station's own disk.
    OpenFile {
        path: String,
    },
    /// Writes the last `seconds` of live audio to the recordings folder.
    SaveRecording {
        seconds: u32,
    },
    Play,
    Pause,
    Seek {
        seconds: f64,
    },
    /// Changes the analysis tone only. Never a CAT dial change.
    SelectAudioFrequency {
        hz: f64,
        #[ts(type = "number")]
        generation: u64,
    },
    SelectModule {
        id: String,
    },
    SetModuleEnabled {
        id: String,
        enabled: bool,
    },
    SetFftSize {
        size: u32,
    },
    StopTx,
    /// Requests keying. Refused in every state this build can reach.
    /// Arms transmit into the test file sink for the current mode.
    ArmTestTransmit {
        #[ts(type = "number")]
        dial_hz: u64,
        minutes: u32,
    },
    TransmitMessage {
        text: String,
        audio_hz: f64,
        parity: u8,
        #[ts(type = "number")]
        generation: u64,
    },
    /// Sends a picture; `rgb` is base64 of `width * height` RGB triples.
    TransmitPicture {
        width: u32,
        height: u32,
        rgb: String,
        #[ts(type = "number")]
        generation: u64,
    },
    StartExchange {
        partner: Option<String>,
        audio_hz: f64,
        parity: u8,
        #[ts(type = "number")]
        generation: u64,
    },
    /// Puts a station that has been heard into the queue of those to work.
    QueueCaller {
        call: String,
    },
    /// Takes one station out of the queue, or all of them.
    RemoveCaller {
        call: Option<String>,
    },
    /// Starts the exchange with a station now, at the step its last message asks for.
    WorkCaller {
        call: String,
        audio_hz: f64,
        #[ts(type = "number")]
        generation: u64,
    },
    /// Whether the next station in the queue is called when an exchange ends.
    SetQueueAuto {
        on: bool,
        audio_hz: f64,
    },
    /// Sends a message again and again with a pause between (CQ calls, beacons); `None` stops.
    SetRepeat {
        repeat: Option<Repeat>,
        #[ts(type = "number")]
        generation: u64,
    },
    StopExchange,
    RequestTransmit {
        #[ts(type = "number")]
        generation: u64,
    },
    SaveContact {
        contact: NewContact,
        practice: bool,
    },
    UpdateContact {
        #[ts(type = "number")]
        id: i64,
        contact: NewContact,
        practice: bool,
    },
    DeleteContact {
        #[ts(type = "number")]
        id: i64,
        practice: bool,
    },
    ListContacts {
        query: String,
        practice: bool,
    },
    ExportAdif {
        practice: bool,
    },
    /// Previews unless `commit`. Nothing is written for a preview.
    ImportAdif {
        text: String,
        practice: bool,
        commit: bool,
    },
    RollbackImport {
        #[ts(type = "number")]
        batch: i64,
        practice: bool,
    },
    BackupLogs,
    ListBackups,
    /// Merges a listed backup into its log; existing contacts are kept.
    RestoreBackup {
        name: String,
    },
    /// Country, zones and bearing for a callsign, and whether it is logged.
    Lookup {
        call: String,
        practice: bool,
    },
    ExportCabrillo {
        contest: String,
        /// Contacts from this UTC time on, `YYYY-MM-DDTHH:MM`.
        since: String,
        my_exchange: String,
        /// Header lines such as `("CATEGORY-POWER", "LOW")`.
        tags: Vec<(String, String)>,
        practice: bool,
    },
    ExportQsl {
        #[ts(type = "number")]
        id: i64,
        message: String,
        practice: bool,
    },
    /// `programme` is `pota`, `sota` or empty to end.
    SetActivation {
        programme: String,
        reference: String,
    },
    ActivationStatus {
        practice: bool,
    },
    ConnectCluster {
        address: String,
    },
    DisconnectCluster,
    ListSpots,
    PointRotator {
        address: String,
        azimuth: f64,
        elevation: f64,
    },
    StopRotator {
        address: String,
    },
    GridFromGps {
        address: String,
    },
    FetchSolar,
    Solar,
    /// Uploads live-log contacts. The credentials are not kept.
    UploadLog {
        account: UploadAccount,
        since: String,
    },
    SetReporting {
        psk_reporter: bool,
        wsprnet: bool,
    },
    Reporting,
    SetMqtt {
        address: Option<String>,
        user: String,
        password: String,
    },
    /// Opens a SigMF or IQ WAV recording.
    OpenIq {
        path: String,
    },
    /// Connects to the operator's `rtl_tcp` server.
    ConnectSdr {
        address: String,
        #[ts(type = "number")]
        center_hz: u64,
        sample_rate: u32,
        /// Automatic tuner gain when absent.
        gain_db: Option<f64>,
    },
    TuneSdr {
        #[ts(type = "number")]
        center_hz: u64,
    },
    /// `demod` is `usb`, `lsb`, `cw`, `am`, `fm` or `data-fm`.
    SetSdrReceiver {
        offset_hz: f64,
        demod: String,
    },
    SdrStatus,
    /// Sends Winlink drafts and fetches mail over telnet.
    Winlink {
        address: String,
        telnet_password: String,
        password: String,
    },
    Awards {
        practice: bool,
    },
    SaveDraft {
        key: String,
        value: String,
    },
    LoadDraft {
        key: String,
    },
    /// Records the IQ source to SigMF, stopping by itself after `max_seconds`.
    StartIqRecording {
        /// `ci16`, `cu8` or `cf32`.
        format: String,
        max_seconds: u32,
    },
    StopIqRecording,
    RecorderStatus,
    /// Bookmarks the current position of a recording, or of the IQ recording
    /// being made.
    AddBookmark {
        label: String,
    },
    DeleteBookmark {
        index: u32,
    },
    SeekBookmark {
        index: u32,
    },
    /// Replays `seconds` of the live rolling buffer starting `back_s` ago. Live
    /// capture carries on; nothing can transmit.
    ReplayBuffer {
        back_s: u32,
        seconds: u32,
    },
    ReturnToLive,
    AddSdrReceiver {
        offset_hz: f64,
        demod: String,
    },
    RemoveSdrReceiver {
        id: u32,
    },
    /// Which software receiver feeds the decoder and headset.
    SelectSdrReceiver {
        id: u32,
    },
    /// Fetches confirmations from a log service. The credentials are not kept.
    DownloadConfirmations {
        account: crate::records::ConfirmAccount,
        /// `YYYY-MM-DD...`, for LoTW and eQSL.
        since: String,
    },
    /// Loads a confirmation report (ADIF) the operator saved from a service.
    PreviewConfirmations {
        /// `lotw`, `eqsl` or `qrz`.
        source: String,
        text: String,
    },
    ConfirmationStatus {
        practice: bool,
    },
    ApplyConfirmations {
        practice: bool,
    },
    DiscardConfirmations,
    ListAttachments,
    /// Adds a file to a Winlink draft; `data` is base64.
    AttachFile {
        #[ts(type = "number")]
        message_id: u64,
        name: String,
        data: String,
    },
    RemoveAttachment {
        #[ts(type = "number")]
        message_id: u64,
        name: String,
    },
    /// A printable page of QSL cards for these contacts.
    ExportQslCards {
        #[ts(type = "number[]")]
        ids: Vec<i64>,
        message: String,
        practice: bool,
    },
    BandMonitor,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct NewContact {
    pub call: String,
    /// `YYYY-MM-DDTHH:MM` or with seconds, UTC.
    pub start_utc: String,
    pub band: String,
    #[ts(type = "number")]
    pub freq_hz: u64,
    pub mode: String,
    pub rst_sent: String,
    pub rst_rcvd: String,
    pub grid: String,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Contact {
    #[ts(type = "number")]
    pub id: i64,
    pub contact: NewContact,
    pub practice: bool,
    /// Imported ADIF fields this app does not interpret.
    pub extra: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SourceInfo {
    pub live: bool,
    pub name: String,
    pub provenance: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_s: f64,
    pub utc_origin: Option<String>,
    /// Dial frequency recorded with the file; never read from a radio.
    #[ts(type = "number | null")]
    pub dial_hz: Option<u64>,
    pub radio_mode: Option<String>,
    pub clipped_samples: u32,
    /// Samples lost by live capture since it started.
    #[ts(type = "number")]
    pub dropped_samples: u64,
    /// Set when the live device stopped delivering.
    pub fault: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    /// Another device has the same name.
    pub ambiguous: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ModuleStatus {
    pub manifest: ModuleManifest,
    pub enabled: bool,
    /// Set when the module was quarantined after a crash.
    pub fault: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct OutputEvent {
    #[ts(type = "number")]
    pub seq: u64,
    pub at_s: f64,
    pub output: Output,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum TxState {
    /// No transmit path exists (replay or no radio).
    ReceiveOnly,
    Disarmed,
    Armed,
    Scheduled,
    Transmitting,
    /// Release was requested but not confirmed.
    Fault,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct TxStatus {
    pub state: TxState,
    pub detail: String,
    /// Where audio would go.
    pub output: Option<String>,
    /// The output puts a signal on the air.
    pub radiates: bool,
    pub pending: Option<String>,
    pub starts_at: Option<f64>,
    #[ts(type = "number | null")]
    pub dial_hz: Option<u64>,
    pub expires_at: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ClockStatus {
    pub server: String,
    /// Server time minus system time.
    pub offset_s: f64,
    /// Half the round trip.
    pub uncertainty_s: f64,
    pub checked_unix_s: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RigStatus {
    pub connected: bool,
    #[ts(type = "number | null")]
    pub dial_hz: Option<u64>,
    pub mode: Option<String>,
    /// `None` when the rig does not report it.
    pub ptt: Option<bool>,
    pub error: Option<String>,
    /// `None` for radios whose meters are not read.
    pub meters: Option<Meters>,
    /// The radio's power setting in watts; `None` when it is not read.
    pub power_w: Option<u16>,
}

/// The radio's own meter readings, 0-255. `None` when it did not say.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Meters {
    /// Whether the radio said it was transmitting, which decides which meters are read.
    pub transmitting: bool,
    pub signal: Option<u8>,
    pub alc: Option<u8>,
    pub power: Option<u8>,
    pub swr: Option<u8>,
}

impl RigStatus {
    pub fn lost(error: String) -> Self {
        Self {
            connected: false,
            dial_hz: None,
            mode: None,
            ptt: None,
            error: Some(error),
            meters: None,
            power_w: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RepeaterSupport {
    pub shift: bool,
    /// The offset size is set in the radio's menu.
    pub offset_on_radio: bool,
    /// CTCSS tones in tenths of a hertz.
    pub tones: Vec<u16>,
    pub dcs: bool,
    pub dcs_encode: bool,
    /// Standard DCS codes as printed, when `dcs`.
    pub dcs_codes: Vec<u16>,
}

/// A controller's button or knob and what it does.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MidiBinding {
    /// `channel/note|cc|bend/number`, as reported by [`Command::MidiEvent`].
    pub control: String,
    /// `stop_tx`, `tune`, `volume`, `waterfall`, `next_mode`, `previous_mode`,
    /// `mute`, `talk` (hold-to-talk) or `macro_1` to `macro_9`.
    pub action: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MidiResult {
    /// The control that moved.
    pub control: Option<String>,
    pub action: Option<String>,
    /// Steps for `tune`, percent for levels, 1 or 0 for `talk`.
    pub amount: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RadioModel {
    pub id: String,
    pub name: String,
}

/// A station profile. Holds no secrets.
#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(default)]
pub struct Profile {
    /// How to key: `cat` (or empty), `rts`, `dtr` or `vox`.
    pub ptt_method: String,
    /// Serial port carrying the RTS or DTR line; empty for the CAT port.
    pub ptt_port: String,
    /// Hold RTS high on the CAT port. Off unless the operator turns it on.
    pub rts_high: bool,
    pub name: String,
    pub callsign: String,
    pub grid: String,
    pub audio_device_id: String,
    /// Radio model id from `shackstack_rig::MODELS`, or empty.
    pub rig_model: String,
    /// Serial device or `tcp://host:port`, or empty.
    pub rig_address: String,
    pub rig_baud: u32,
    pub ntp_server: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ImportReport {
    pub new: u32,
    pub duplicates: u32,
    /// One line per rejected record.
    pub errors: Vec<String>,
    /// Set when committed; pass to RollbackImport to undo.
    #[ts(type = "number | null")]
    pub batch: Option<i64>,
}

/// A local estimate from logged data. Never official award credit.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Award {
    pub name: String,
    pub worked: u32,
    pub confirmed: u32,
    pub target: u32,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MapPoint {
    pub call: String,
    pub grid: String,
    pub lat: f64,
    pub lon: f64,
    /// Short and long path from the home grid, when it is set.
    pub km: Option<f64>,
    pub bearing_deg: Option<f64>,
    pub long_km: Option<f64>,
    pub long_bearing_deg: Option<f64>,
    /// (lat, lon) points of the short great-circle path.
    pub path: Vec<(f64, f64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct MapData {
    /// Positions heard over the air this session (APRS).
    pub heard: Vec<Heard>,
    pub home: Option<(f64, f64)>,
    pub points: Vec<MapPoint>,
    pub subsolar: (f64, f64),
    /// Contacts left out because they have no grid.
    pub without_grid: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Pass {
    pub aos_unix_s: f64,
    pub los_unix_s: f64,
    pub max_elevation_deg: f64,
    pub aos_azimuth_deg: f64,
    pub max_azimuth_deg: f64,
    pub los_azimuth_deg: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Satellite {
    pub name: String,
    pub element_age_days: f64,
    pub stale: bool,
    pub azimuth_deg: Option<f64>,
    pub elevation_deg: Option<f64>,
    pub range_rate_km_s: Option<f64>,
    pub passes: Vec<Pass>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "snake_case")]
pub enum MessageState {
    Received,
    /// Written by the operator, not sent.
    Draft,
    /// Kept for another station until it asks.
    Held,
    /// A held message that has been handed over.
    Delivered,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Message {
    #[ts(type = "number")]
    pub id: u64,
    pub time_unix_s: f64,
    pub from: String,
    pub to: String,
    pub body: String,
    /// How it travelled, e.g. `APRS`. Never silently changed.
    pub transport: String,
    pub state: MessageState,
    /// Heard from a recording, not the air.
    pub replayed: bool,
    /// The number to acknowledge it by, if the sender gave one.
    #[serde(default)]
    pub number: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Heard {
    pub station: String,
    pub lat: f64,
    pub lon: f64,
    pub time_unix_s: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Macro {
    pub label: String,
    pub template: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RecordingInfo {
    pub id: String,
    pub label: String,
}

/// A station waiting to be worked.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Caller {
    pub call: String,
    pub grid: Option<String>,
    pub snr_db: Option<f32>,
    /// The last thing heard from it.
    pub message: String,
    /// The slot to answer in: 0 even, 1 odd.
    pub parity: u8,
    /// Station time, seconds since 1970.
    pub heard_at: f64,
}

/// A message being repeated.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Repeat {
    /// Text, or in voice modes the name of a voice memory.
    pub message: String,
    pub audio_hz: f64,
    /// Seconds of listening between the end of one and the next.
    pub pause_s: u32,
}

/// The sound output chosen to feed the radio, and its level from 0 to 1.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct RadioOutput {
    pub output_id: String,
    pub level: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct Snapshot {
    /// Changes whenever a module is enabled, disabled or faults.
    pub modules_rev: u32,
    /// Most recent last.
    pub alerts: Vec<String>,
    pub tnc: Option<String>,
    pub recordings: Vec<RecordingInfo>,
    pub rig: Option<RigStatus>,
    /// Repeater settings the connected radio can be given; absent if none.
    pub repeater: Option<RepeaterSupport>,
    pub profile: Profile,
    pub clock: Option<ClockStatus>,
    pub clock_error: Option<String>,
    #[ts(type = "number")]
    pub generation: u64,
    pub source: Option<SourceInfo>,
    pub playing: bool,
    pub position_s: f64,
    pub analysis_hz: f64,
    pub fft_size: u32,
    pub active_module: Option<String>,
    pub modules: Vec<ModuleStatus>,
    /// Stored settings of the active module (defaults are in its manifest).
    pub settings: std::collections::BTreeMap<String, f64>,
    pub sent: Vec<String>,
    pub events: Vec<OutputEvent>,
    pub measurements: Vec<Field>,
    pub tx: TxStatus,
    /// The microphone is open and going to the transmit output.
    pub talking: bool,
    /// Pressing talk or send would transmit on the radio.
    pub radio_ready: bool,
    /// Stations waiting to be worked, in order.
    pub callers: Vec<Caller>,
    pub queue_auto: bool,
    pub repeat: Option<Repeat>,
    /// This host may key the radio. A station service may only when started to.
    pub radio_allowed: bool,
    /// The station's sound output that feeds the radio, once one is chosen.
    pub radio_output: Option<RadioOutput>,
    /// Output playing the received audio.
    pub monitor_id: Option<String>,
    pub exchange: Option<ExchangeSummary>,
    /// Text the running exchange will send next.
    pub exchange_next: Option<String>,
    pub operating: crate::operating::OperatingStatus,
    pub notice: Option<String>,
    #[ts(type = "number")]
    pub dropped_outputs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Reply {
    NetFile(crate::net::NetFile),
    NetMessages(Vec<crate::net::NetMessage>),
    Accessories(Box<crate::accessory::AccessoryStatus>),
    LocalAi(Box<crate::assist::LocalAiStatus>),
    AlertRules(crate::alerts::AlertRules),
    Messages(Vec<Message>),
    Map(MapData),
    Satellites(Vec<Satellite>),
    Ok,
    Midi(MidiResult),
    MidiBindings(Vec<MidiBinding>),
    Macros(Vec<Macro>),
    Text(String),
    Import(ImportReport),
    Backups(Vec<String>),
    Awards(Vec<Award>),
    AudioInputs(Vec<AudioDevice>),
    Radios(Vec<RadioModel>),
    SerialPorts(Vec<String>),
    AudioOutputs(Vec<AudioDevice>),
    Clips(Vec<String>),
    Profiles(Vec<Profile>),
    Saved { path: String },
    Snapshot(Box<Snapshot>),
    Contact(Contact),
    Contacts(Vec<Contact>),
    Export { path: String, text: String },
    Draft(Option<String>),
    Frequencies(Vec<crate::frequency::SavedFrequency>),
    Transcription(crate::transcript::Transcription),
    Sdr(Option<SdrStatus>),
    Recorder(crate::records::RecorderStatus),
    Confirmations(crate::records::ConfirmationPreview),
    Attachments(Vec<crate::records::AttachmentInfo>),
    BandMonitor(crate::records::BandReport),
    Lookup(CallInfo),
    Spots { connected: Option<String>, spots: Vec<ClusterSpot> },
    Solar(Vec<crate::module::Field>),
    Reporting { psk_reporter: bool, wsprnet: bool },
    Tx(TxStatus),
}

#[derive(Debug, Clone, Serialize, Deserialize, TS, thiserror::Error)]
#[ts(export)]
#[error("{message}")]
pub struct StationError {
    pub code: String,
    pub message: String,
}

impl StationError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct CallInfo {
    pub call: String,
    pub entity: Option<String>,
    pub continent: Option<String>,
    pub cq_zone: Option<u8>,
    pub itu_zone: Option<u8>,
    /// From the station's grid to the middle of their entity.
    pub distance_km: Option<f64>,
    pub bearing_deg: Option<f64>,
    pub worked_before: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct ClusterSpot {
    pub spotter: String,
    pub call: String,
    #[ts(type = "number")]
    pub frequency_hz: u64,
    pub comment: String,
    pub time_utc: String,
}

#[derive(Clone, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(tag = "service", rename_all = "snake_case")]
pub enum UploadAccount {
    Eqsl { user: String, password: String },
    Qrz { key: String },
    Clublog { email: String, password: String, api_key: String },
}

/// Never prints a password or key.
impl std::fmt::Debug for UploadAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("UploadAccount(hidden)")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct SdrStatus {
    pub name: String,
    pub sample_rate: u32,
    /// Unknown for some recordings; for a server, the commanded value.
    pub center_hz: Option<f64>,
    pub offset_hz: f64,
    pub demod: String,
    pub level_dbfs: Option<f32>,
    /// Latest wideband spectrum, dBFS, lowest frequency first.
    pub row: Vec<f32>,
    pub receivers: Vec<crate::records::SdrReceiverInfo>,
    /// The receiver feeding the decoder and headset; the fields above are its.
    pub selected: u32,
    /// Processing time of all receivers as a fraction of real time.
    pub load: Option<f32>,
}
