//! MIDI controller input. The screen forwards each message; STOP is carried out
//! here, everything else is returned for the screen to do through the same
//! commands as its own buttons.

use crate::Station;
use shackstack_domain::protocol::{Command, MidiBinding, MidiResult, Reply, StationError};
use shackstack_services::midi::{map, parse, Action, Binding, Control};

const KEY: &str = "station.midi";

fn fail(message: impl Into<String>) -> StationError {
    StationError::new("midi", message)
}

fn name(channel: u8, control: Control) -> String {
    match control {
        Control::Note(n) => format!("{channel}/note/{n}"),
        Control::Controller(n) => format!("{channel}/cc/{n}"),
        Control::PitchBend => format!("{channel}/bend/0"),
    }
}

fn action_of(text: &str) -> Option<Action> {
    Some(match text {
        "stop_tx" => Action::StopTransmit,
        "tune" => Action::Tune,
        "volume" => Action::ReceiveVolume,
        "waterfall" => Action::WaterfallLevel,
        "next_mode" => Action::NextMode,
        "previous_mode" => Action::PreviousMode,
        "mute" => Action::ToggleMute,
        "talk" => Action::HoldToTalk,
        _ => {
            let n = text.strip_prefix("macro_")?.parse().ok()?;
            Action::SelectMacro(Some(n).filter(|n| (1..=9).contains(n))?)
        }
    })
}

fn binding(b: &MidiBinding) -> Option<Binding> {
    let mut parts = b.control.split('/');
    let channel = parts.next()?.parse().ok().filter(|&c| c < 16)?;
    let kind = parts.next()?;
    let number = parts.next()?.parse().ok().filter(|&n| n < 128)?;
    let control = match kind {
        "note" => Control::Note(number),
        "cc" => Control::Controller(number),
        "bend" => Control::PitchBend,
        _ => return None,
    };
    Some(Binding { channel, control, action: action_of(&b.action)? })
}

impl Station {
    pub(crate) fn midi_bindings(&self) -> Result<Vec<MidiBinding>, StationError> {
        let stored = self.kv().load_draft(KEY)?.and_then(|t| serde_json::from_str(&t).ok());
        Ok(stored.unwrap_or_default())
    }

    pub(crate) fn save_midi_bindings(&mut self, list: Vec<MidiBinding>) -> Result<Reply, StationError> {
        if list.len() > 64 || list.iter().any(|b| binding(b).is_none()) {
            return Err(fail("Up to 64 bindings of a known control to a known action."));
        }
        let text = serde_json::to_string(&list).map_err(|e| fail(e.to_string()))?;
        self.kv().save_draft(KEY, &text)?;
        Ok(Reply::MidiBindings(list))
    }

    pub(crate) fn midi_event(&mut self, data: &[u8]) -> Result<Reply, StationError> {
        let Some(message) = parse(data) else { return Ok(Reply::Midi(MidiResult::default())) };
        let stored = self.midi_bindings()?;
        let bindings: Vec<Binding> = stored.iter().filter_map(binding).collect();
        let control = name(message.channel, message.control);
        let hit = map(&bindings, message);
        if hit.is_some_and(|t| t.action == Action::StopTransmit) {
            self.handle(Command::StopTx)?;
        }
        let action = hit.and_then(|_| stored.iter().find(|b| b.control == control));
        Ok(Reply::Midi(MidiResult {
            action: action.map(|b| b.action.clone()),
            amount: hit.map_or(0, |t| t.amount),
            control: Some(control),
        }))
    }
}
