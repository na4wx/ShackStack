//! Who may do what over the network: hashed bearer tokens with roles, one
//! expiring transmit lease, replayed-request rejection and an audit trail.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use shackstack_domain::net::NetSettings;
use shackstack_domain::protocol::{Command, StationError};
use std::collections::VecDeque;
use std::path::Path;

/// A lease lapses unless its holder keeps talking.
pub const LEASE_S: f64 = 30.0;
const REMEMBERED: usize = 4096;

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Viewer,
    Operator,
    Admin,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Token {
    pub name: String,
    pub role: Role,
    pub sha256: String,
}

pub fn hash(secret: &str) -> String {
    Sha256::digest(secret.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// A new random secret; only its hash is stored.
pub fn new_secret() -> Result<String, String> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

pub fn load_tokens(path: &Path) -> Result<Vec<Token>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

/// The role a command needs. New commands default to administrator.
fn needs(command: &Command) -> Role {
    use shackstack_domain::accessory::AccessoryRequest;
    use shackstack_domain::assist::LocalAiRequest;
    use Command::*;
    match command {
        // Reading is for anyone signed in; switching hardware and pointing the
        // assistant at a server are the administrator's.
        Accessory { request: AccessoryRequest::Status | AccessoryRequest::ReadRadio }
        | LocalAi { request: LocalAiRequest::Status } => {
            Role::Viewer
        }
        Accessory { .. } => Role::Admin,
        LocalAi { request: LocalAiRequest::Configure { .. } } => Role::Admin,
        LocalAi { .. } => Role::Operator,
        Snapshot { .. }
        | ListContacts { .. }
        | ListProfiles
        | ListRadios
        | ListSerialPorts
        | ListAudioOutputs
        | ListClips
        | ListMacros
        | ListMessages
        | ListNetMessages { .. }
        | ListBackups
        | Awards { .. }
        | Map { .. }
        | Satellites { .. }
        | ListAudioInputs
        | LoadDraft { .. }
        | GetAlertRules
        | Lookup { .. }
        | ActivationStatus { .. }
        | ListSpots
        | Solar
        | Reporting
        | SdrStatus
        | ListFrequencies
        | Transcription
        | RecorderStatus
        | ConfirmationStatus { .. }
        | ListAttachments
        | BandMonitor
        | StopTx
        | LinkAbort
        | TalkStop
        // Returns what a control means; the only thing it does itself is STOP.
        | MidiEvent { .. }
        | GetMidiBindings => Role::Viewer,
        LoadRecording { .. }
        | Play
        | Pause
        | Seek { .. }
        | CloseSource
        | SelectAudioFrequency { .. }
        | SelectModule { .. }
        // Plays received audio to a headset; it cannot reach the radio.
        | SetMonitor { .. }
        | SetModuleSetting { .. }
        | SetFftSize { .. }
        | SaveContact { .. }
        | UpdateContact { .. }
        | ExportAdif { .. }
        | SaveDraft { .. }
        | ExportCabrillo { .. }
        | ExportQsl { .. }
        | SetActivation { .. }
        | FetchSolar
        | SaveFrequency { .. }
        | DeleteFrequency { .. }
        | SetTranscription { .. }
        | SetSdrReceiver { .. }
        | StartIqRecording { .. }
        | StopIqRecording
        | AddBookmark { .. }
        | DeleteBookmark { .. }
        | SeekBookmark { .. }
        | ReplayBuffer { .. }
        | ReturnToLive
        | AddSdrReceiver { .. }
        | RemoveSdrReceiver { .. }
        | SelectSdrReceiver { .. }
        | AttachFile { .. }
        | RemoveAttachment { .. }
        | ExportQslCards { .. }
        | TuneSdr { .. }
        | ExpandMacro { .. }
        | DraftMessage { .. }
        | DeleteMessage { .. }
        | SaveRecording { .. }
        | StartLive { .. }
        | CheckClock { .. }
        | SetAlertRules { .. }
        | ArmTestTransmit { .. }
        | TransmitMessage { .. }
        | TransmitPicture { .. }
        | StartExchange { .. }
        | RecordClip { .. }
        | RecordMemory { .. }
        | DeleteClip { .. }
        | StopExchange
        | SetRepeat { .. }
        | QueueCaller { .. }
        | RemoveCaller { .. }
        | WorkCaller { .. }
        | SetQueueAuto { .. }
        | SetContest { .. }
        | LogContestContact { .. }
        | SetAssistant { .. }
        | AcknowledgeMessage { .. }
        | LinkStart { .. }
        | LinkSend { .. }
        | LinkDisconnect
        | NetStart { .. }
        | NetStop
        | NetSend { .. }
        | NetPresent
        | NetFile { .. }
        | ClearNetMessages
        | SaveMidiBindings { .. }
        | RequestTransmit { .. } => Role::Operator,
        TuneAudio { .. } | HandKey { .. } => Role::Admin,
        _ => Role::Admin,
    }
}

/// Commands that need the transmit lease.
fn transmits(command: &Command) -> bool {
    use Command::*;
    matches!(
        command,
        ArmTestTransmit { .. }
            | TransmitMessage { .. }
            | TransmitPicture { .. }
            | StartExchange { .. }
            | WorkCaller { .. }
            | SetQueueAuto { on: true, .. }
            | SetRepeat { repeat: Some(_), .. }
            | SetAssistant { .. }
            | AcknowledgeMessage { .. }
            | LinkStart { .. }
            | LinkSend { .. }
            | LinkDisconnect
            | NetStart { settings: NetSettings { listen: false, .. }, .. }
            | NetSend { .. }
            | HandKey { .. }
            | RequestTransmit { .. }
            | ArmRadioTransmit { .. }
            | TalkStart { .. }
            | TalkHold
    )
}

#[derive(Default)]
pub struct Gate {
    tokens: Vec<Token>,
    lease: Option<(String, f64)>,
    seen: VecDeque<String>,
}

fn refuse(code: &str, message: impl Into<String>) -> StationError {
    StationError::new(code, message)
}

impl Gate {
    pub fn new(tokens: Vec<Token>) -> Self {
        Self { tokens, ..Self::default() }
    }

    /// With no tokens configured the service is a loopback development bridge.
    pub fn open_access(&self) -> bool {
        self.tokens.is_empty()
    }

    pub fn identify(&self, bearer: Option<&str>) -> Result<(String, Role), StationError> {
        if self.open_access() {
            return Ok(("local".into(), Role::Admin));
        }
        let given = hash(bearer.unwrap_or(""));
        self.tokens
            .iter()
            .find(|t| t.sha256 == given)
            .map(|t| (t.name.clone(), t.role))
            .ok_or_else(|| refuse("unauthorized", "A valid access token is required."))
    }

    pub fn lease_holder(&self, now: f64) -> Option<&str> {
        self.lease.as_ref().filter(|l| l.1 > now).map(|l| l.0.as_str())
    }

    /// Operators take a free lease; an administrator may take over.
    pub fn acquire(&mut self, who: &str, role: Role, now: f64) -> Result<(), StationError> {
        if role < Role::Operator {
            return Err(refuse("forbidden", "Viewers cannot control the transmitter."));
        }
        match self.lease_holder(now) {
            Some(holder) if holder != who && role < Role::Admin => {
                Err(refuse("lease_held", format!("{holder} holds transmit control.")))
            }
            _ => {
                self.lease = Some((who.into(), now + LEASE_S));
                Ok(())
            }
        }
    }

    pub fn release(&mut self, who: &str) {
        if self.lease.as_ref().is_some_and(|l| l.0 == who) {
            self.lease = None;
        }
    }

    /// Any request from the holder keeps the lease alive; an expired one stays expired.
    pub fn heartbeat(&mut self, who: &str, now: f64) {
        if self.lease_holder(now) == Some(who) {
            self.lease = Some((who.into(), now + LEASE_S));
        }
    }

    /// True once when a lease has just lapsed, so the caller can disarm.
    pub fn lapsed(&mut self, now: f64) -> bool {
        let lapsed = self.lease.as_ref().is_some_and(|l| l.1 <= now);
        if lapsed {
            self.lease = None;
        }
        lapsed
    }

    pub fn authorise(
        &mut self,
        who: &str,
        role: Role,
        command: &Command,
        request_id: Option<&str>,
        now: f64,
    ) -> Result<(), StationError> {
        if role < needs(command) {
            return Err(refuse("forbidden", "Your role does not allow that."));
        }
        if self.open_access() {
            return Ok(());
        }
        if needs(command) > Role::Viewer {
            // A repeated or re-sent request must never act twice.
            let id =
                request_id.ok_or_else(|| refuse("request_id", "x-shackstack-request-id is required."))?;
            let key = format!("{who}:{id}");
            if id.len() > 64 || self.seen.contains(&key) {
                return Err(refuse("replayed", "That request was already handled."));
            }
            self.seen.push_back(key);
            if self.seen.len() > REMEMBERED {
                self.seen.pop_front();
            }
        }
        if transmits(command) && self.lease_holder(now) != Some(who) {
            return Err(refuse("lease_required", "Take transmit control first."));
        }
        Ok(())
    }
}

/// Command names only; arguments (messages, paths, contacts) are not logged.
pub fn audit(path: &Path, who: &str, command: &Command, outcome: &str, now: f64) {
    if needs(command) == Role::Viewer && !matches!(command, Command::StopTx) {
        return;
    }
    let name = serde_json::to_value(command).ok().and_then(|v| v["type"].as_str().map(String::from));
    let line = serde_json::json!({"t": now, "who": who, "command": name, "outcome": outcome}).to_string();
    let file = std::fs::OpenOptions::new().create(true).append(true).open(path);
    if let Ok(mut file) = file {
        let _ = std::io::Write::write_all(&mut file, format!("{line}\n").as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate() -> Gate {
        let token = |name: &str, role| Token { name: name.into(), role, sha256: hash(name) };
        Gate::new(vec![
            token("v", Role::Viewer),
            token("a", Role::Operator),
            token("b", Role::Operator),
            token("root", Role::Admin),
        ])
    }

    fn arm() -> Command {
        Command::ArmTestTransmit { dial_hz: 14_074_000, minutes: 5 }
    }

    /// REM-01
    #[test]
    fn one_lease_no_replays_and_roles_enforced() {
        let mut g = gate();
        assert_eq!(g.identify(None).unwrap_err().code, "unauthorized");
        assert_eq!(g.identify(Some("wrong")).unwrap_err().code, "unauthorized");
        let (v, viewer) = g.identify(Some("v")).unwrap();
        assert_eq!(g.authorise(&v, viewer, &Command::Play, Some("1"), 0.0).unwrap_err().code, "forbidden");
        assert!(g.authorise(&v, viewer, &Command::StopTx, None, 0.0).is_ok(), "anyone may stop");
        assert_eq!(g.acquire(&v, viewer, 0.0).unwrap_err().code, "forbidden");

        assert_eq!(
            g.authorise("a", Role::Operator, &arm(), Some("1"), 0.0).unwrap_err().code,
            "lease_required"
        );
        g.acquire("a", Role::Operator, 0.0).unwrap();
        assert_eq!(g.acquire("b", Role::Operator, 1.0).unwrap_err().code, "lease_held");
        g.authorise("a", Role::Operator, &arm(), Some("2"), 1.0).unwrap();
        assert_eq!(g.authorise("a", Role::Operator, &arm(), Some("2"), 1.0).unwrap_err().code, "replayed");
        assert_eq!(g.authorise("a", Role::Operator, &arm(), None, 1.0).unwrap_err().code, "request_id");

        // Silence lapses the lease; a late heartbeat does not revive it.
        g.heartbeat("a", 20.0);
        assert!(!g.lapsed(45.0));
        g.heartbeat("a", 60.0);
        assert!(g.lapsed(60.0) && !g.lapsed(60.0));
        g.acquire("b", Role::Operator, 61.0).unwrap();
        g.acquire("root", Role::Admin, 62.0).unwrap();
        assert_eq!(g.lease_holder(63.0), Some("root"));

        let admin_only = Command::OpenFile { path: "/etc/passwd".into() };
        assert_eq!(
            g.authorise("a", Role::Operator, &admin_only, Some("9"), 62.0).unwrap_err().code,
            "forbidden"
        );
    }

    #[test]
    fn arming_the_radio_and_talking_need_the_lease_but_listening_does_not() {
        let mut g = gate();
        let arm = Command::ArmRadioTransmit { output_id: "card".into(), level: 0.1, minutes: 5 };
        let talk = Command::TalkStart { mic_id: "remote:mic".into() };
        let listen = Command::SetMonitor { output_id: Some("remote:headset".into()), volume: 0.5 };
        let (a, op) = g.identify(Some("a")).unwrap();
        let (root, admin) = g.identify(Some("root")).unwrap();
        // An operator may listen, but arming and talking are the administrator's.
        assert!(g.authorise(&a, op, &listen, Some("1"), 0.0).is_ok());
        assert_eq!(g.authorise(&a, op, &arm, Some("2"), 0.0).unwrap_err().code, "forbidden");
        assert_eq!(g.authorise(&a, op, &talk, Some("3"), 0.0).unwrap_err().code, "forbidden");
        // An administrator without control may not.
        for (n, c) in [&arm, &talk, &Command::TalkHold].into_iter().enumerate() {
            let id = format!("r{n}");
            assert_eq!(g.authorise(&root, admin, c, Some(&id), 0.0).unwrap_err().code, "lease_required");
        }
        g.acquire(&root, admin, 0.0).unwrap();
        for (n, c) in [&arm, &talk, &Command::TalkHold].into_iter().enumerate() {
            let id = format!("s{n}");
            assert!(g.authorise(&root, admin, c, Some(&id), 1.0).is_ok());
        }
    }
}
