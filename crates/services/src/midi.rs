//! MIDI controller messages to application actions. Parsing only; no device is
//! opened here. No action arms the transmitter. The only one that keys is
//! hold-to-talk, which the engine refuses unless the operator has already armed;
//! stopping is allowed.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Control {
    Note(u8),
    Controller(u8),
    PitchBend,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Message {
    pub channel: u8,
    pub control: Control,
    /// Velocity or controller value (0-127), or 14-bit pitch bend. A released
    /// note has value 0.
    pub value: u16,
}

/// One complete channel message. Other messages give `None`.
pub fn parse(bytes: &[u8]) -> Option<Message> {
    let &[status, a, b] = bytes else { return None };
    if a > 127 || b > 127 {
        return None;
    }
    let channel = status & 0x0f;
    let (control, value) = match status & 0xf0 {
        0x80 => (Control::Note(a), 0),
        0x90 => (Control::Note(a), u16::from(b)),
        0xb0 => (Control::Controller(a), u16::from(b)),
        0xe0 => (Control::PitchBend, u16::from(a) | u16::from(b) << 7),
        _ => return None,
    };
    Some(Message { channel, control, value })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    StopTransmit,
    /// Turn-style control: the value is a step count.
    Tune,
    /// Fader-style control: the value is a level in percent.
    ReceiveVolume,
    WaterfallLevel,
    NextMode,
    PreviousMode,
    ToggleMute,
    /// Loads macro `n` for review; it does not send it.
    SelectMacro(u8),
    /// Down while the pad or pedal is held.
    HoldToTalk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    pub channel: u8,
    pub control: Control,
    pub action: Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Triggered {
    pub action: Action,
    /// Steps for `Tune`, percent for levels, 1 or 0 for `HoldToTalk`, otherwise 0.
    pub amount: i32,
}

pub fn map(bindings: &[Binding], message: Message) -> Option<Triggered> {
    let action =
        bindings.iter().find(|b| b.channel == message.channel && b.control == message.control)?.action;
    let full = if message.control == Control::PitchBend { 16_383 } else { 127 };
    let amount = match action {
        // Relative encoders send two's complement in seven bits.
        Action::Tune => match message.control {
            Control::Controller(_) if message.value >= 64 => i32::from(message.value) - 128,
            Control::Controller(_) => i32::from(message.value),
            _ => return None,
        },
        Action::ReceiveVolume | Action::WaterfallLevel => i32::from(message.value) * 100 / full,
        // Press and release both matter; a pedal sends a level.
        Action::HoldToTalk => match message.control {
            Control::Note(_) => i32::from(message.value > 0),
            Control::Controller(_) => i32::from(message.value >= 64),
            Control::PitchBend => return None,
        },
        // Buttons act on press only.
        _ if message.value == 0 => return None,
        _ => 0,
    };
    Some(Triggered { action, amount })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_maps() {
        let bindings = [
            Binding { channel: 0, control: Control::Controller(10), action: Action::Tune },
            Binding { channel: 0, control: Control::Controller(7), action: Action::ReceiveVolume },
            Binding { channel: 1, control: Control::Note(60), action: Action::StopTransmit },
        ];
        let act = |b: &[u8]| parse(b).and_then(|m| map(&bindings, m));
        assert_eq!(act(&[0xb0, 10, 127]).unwrap().amount, -1);
        assert_eq!(act(&[0xb0, 10, 3]).unwrap().amount, 3);
        assert_eq!(act(&[0xb0, 7, 127]).unwrap().amount, 100);
        assert_eq!(act(&[0x91, 60, 90]).unwrap().action, Action::StopTransmit);
        assert_eq!(act(&[0x91, 60, 0]), None);
        assert_eq!(act(&[0x81, 60, 40]), None);
        assert_eq!(act(&[0x90, 60, 90]), None, "other channel");
        let pedal = [
            Binding { channel: 0, control: Control::Note(1), action: Action::HoldToTalk },
            Binding { channel: 0, control: Control::Controller(64), action: Action::HoldToTalk },
        ];
        let held = |b: &[u8]| parse(b).and_then(|m| map(&pedal, m)).map(|t| t.amount);
        assert_eq!(held(&[0x90, 1, 100]), Some(1));
        assert_eq!(held(&[0x80, 1, 0]), Some(0), "releasing is reported");
        assert_eq!(held(&[0xb0, 64, 127]), Some(1));
        assert_eq!(held(&[0xb0, 64, 0]), Some(0));
        assert_eq!(parse(&[0xe2, 0x7f, 0x7f]).unwrap().value, 16_383);
        assert_eq!(parse(&[0xf8]), None);
    }
}
