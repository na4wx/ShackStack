//! FSQ directed commands. The command set and header are fldigi's (fsq/fsq.cxx,
//! crc8.h; GPL-3.0-or-later, see VENDORED.md), read here from the received
//! stream. The answering rules are the station's own, as strict as JS8's:
//! nothing without the operator's switch, nothing to `allcall`, a limited rate,
//! never to a blocked station. Text only; the engine decides whether anything
//! may be transmitted.
//!
//! fldigi's file commands (`+`), speed changes (`<`, `>`) and delayed repeat
//! (`~`) are not answered.

use shackstack_domain::operating::{Action, Assistant, Incoming, StationFacts};
use std::collections::VecDeque;

/// Characters that end an addressee and begin a command.
const TRIGGERS: &str = " !#$%&'()*+,-.;<=>?@[\\]^_{|}~";
const GAP_S: f64 = 30.0;
const PER_STATION_HOUR: usize = 10;
const ALL_STATIONS_HOUR: usize = 30;
const HEARD_S: f64 = 3600.0;
const HEARD_LISTED: usize = 8;
const MAX_RELAYED: usize = 200;

/// The check fldigi sends after the callsign.
fn crc8(text: &str) -> String {
    let crc = text.bytes().fold(0u8, |crc, byte| {
        (0..8).fold(crc ^ byte, |c, _| (c << 1) ^ if c & 0x80 != 0 { 0x07 } else { 0 })
    });
    format!("{crc:02x}")
}

fn callsign(text: &str) -> bool {
    (3..=12).contains(&text.len())
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'/')
        && text.bytes().any(|b| b.is_ascii_digit())
        && text.bytes().any(|b| b.is_ascii_alphabetic())
}

/// A complete directed transmission: who sent it, to whom, and what follows.
#[derive(Debug, PartialEq)]
pub(crate) struct Directed {
    pub from: String,
    /// A callsign, `@ALLCALL` or `@CQ`.
    pub to: String,
    /// The command and its text; plain text has no leading space.
    pub body: String,
}

/// Picks the directed transmissions out of the stream fldigi displays.
#[derive(Default)]
pub(crate) struct Parser {
    stream: String,
}

/// How the end of a directed transmission is displayed.
const END: &str = "  <BS>";

impl Parser {
    pub fn push(&mut self, text: &str) -> Vec<Directed> {
        self.stream.push_str(text);
        let mut found = Vec::new();
        while let Some(at) = self.stream.find(END) {
            let line = self.stream[..at].replace("<LF>\n", "\n");
            found.extend(directed(&line));
            self.stream.drain(..at + END.len());
        }
        if self.stream.len() > 4096 {
            let mut cut = self.stream.len() - 2048;
            while !self.stream.is_char_boundary(cut) {
                cut += 1;
            }
            self.stream.drain(..cut);
        }
        found
    }
}

/// `line` ends with `call:crc` and the message. The check says where the
/// callsign begins.
fn directed(line: &str) -> Option<Directed> {
    for (colon, _) in line.match_indices(':') {
        let Some(check) = line.get(colon + 1..colon + 3) else { continue };
        let before = &line[..colon];
        let from = (3..=before.len().min(12))
            .filter_map(|n| before.get(before.len() - n..))
            .find(|call| callsign(call) && crc8(call) == check);
        let Some(from) = from else { continue };
        let rest = line[colon + 3..].trim_start_matches(' ');
        let end = rest.find(|c| TRIGGERS.contains(c)).unwrap_or(rest.len());
        let (to, body) = rest.split_at(end);
        let to = match to {
            "allcall" => "@ALLCALL".into(),
            "cqcqcq" => "@CQ".into(),
            call if callsign(call) => call.to_ascii_uppercase(),
            _ => return None,
        };
        let body = body.trim().to_string();
        return Some(Directed { from: from.to_ascii_uppercase(), to, body });
    }
    None
}

struct Sent {
    to: String,
    at: f64,
}

#[derive(Default)]
pub(crate) struct Station {
    /// Newest last.
    heard: VecDeque<(String, f64)>,
    sent: VecDeque<Sent>,
}

fn listed(list: &[String], call: &str) -> bool {
    list.iter().any(|entry| entry.trim().eq_ignore_ascii_case(call))
}

impl Station {
    fn throttled(&self, to: &str, now: f64) -> bool {
        let hour = self.sent.iter().filter(|s| now - s.at < 3600.0);
        hour.clone().count() >= ALL_STATIONS_HOUR
            || hour.clone().filter(|s| s.to == to).count() >= PER_STATION_HOUR
            || self.sent.iter().any(|s| s.to == to && now - s.at < GAP_S)
    }

    /// What to send after our callsign, for a command addressed to us.
    fn answer(&self, m: &Incoming, facts: &StationFacts) -> Option<String> {
        let settings = facts.settings;
        let from = m.from.to_ascii_lowercase();
        // `[call]` marks a command another station passed on for `call`.
        let (origin, body) = match m.body.strip_prefix('[').and_then(|b| b.split_once(']')) {
            Some((origin, body)) if callsign(origin) => (Some(origin), body.trim()),
            _ => (None, m.body),
        };
        let back = match origin {
            Some(origin) => format!("{from};{}", origin.to_ascii_lowercase()),
            None => from.clone(),
        };
        let reply = |what: &str| (!what.trim().is_empty()).then(|| format!("{back} {}", what.trim()));
        let command = body.chars().next()?;
        let rest = &body[command.len_utf8()..];
        match command {
            '?' => reply(&format!("snr={:.0} db", m.snr_db?)),
            '$' => {
                let calls: Vec<String> = self
                    .heard
                    .iter()
                    .rev()
                    .filter(|h| facts.now - h.1 < HEARD_S && !h.0.eq_ignore_ascii_case(m.from))
                    .take(HEARD_LISTED)
                    .map(|h| h.0.to_ascii_lowercase())
                    .collect();
                if calls.is_empty() {
                    return None;
                }
                Some(format!("{back} Heard:\n{}", calls.join("\n")))
            }
            '@' => reply(facts.grid),
            '&' => reply(&settings.info.to_ascii_lowercase()),
            '^' => reply(concat!("ShackStack ", env!("CARGO_PKG_VERSION"))),
            '*' | '|' | '#' => reply("ack"),
            // Say it again, or pass it on: only for the operator's relay switch,
            // and only straight from the sender.
            '!' if settings.relay && origin.is_none() => {
                let text = rest.trim();
                (!text.is_empty() && text.len() <= MAX_RELAYED).then(|| format!(" {text}"))
            }
            ';' if settings.relay && origin.is_none() => {
                let rest = rest.trim();
                let end = rest.find(|c| TRIGGERS.contains(c))?;
                let (target, what) = rest.split_at(end);
                let ok = callsign(target)
                    && !target.eq_ignore_ascii_case(facts.my_call)
                    && !target.eq_ignore_ascii_case(m.from)
                    && !what.trim().is_empty()
                    && what.len() <= MAX_RELAYED;
                ok.then(|| format!("{}[{from}]{what}", target.to_ascii_lowercase()))
            }
            _ => None,
        }
    }
}

impl Assistant for Station {
    fn noted(&mut self, call: &str, now: f64) {
        if !callsign(call) {
            return;
        }
        self.heard.retain(|h| h.0 != call && now - h.1 < HEARD_S);
        self.heard.push_back((call.to_string(), now));
        if self.heard.len() > 100 {
            self.heard.pop_front();
        }
    }

    fn heard(&mut self, m: &Incoming, facts: &StationFacts) -> Vec<Action> {
        self.noted(m.from, facts.now);
        let permitted = !listed(&facts.settings.block, m.from)
            && (facts.settings.allow.is_empty() || listed(&facts.settings.allow, m.from));
        if !facts.settings.auto_reply
            || facts.my_call.is_empty()
            || !m.to.eq_ignore_ascii_case(facts.my_call)
            || m.from.eq_ignore_ascii_case(facts.my_call)
            || !permitted
            || self.throttled(m.from, facts.now)
        {
            return Vec::new();
        }
        let Some(text) = self.answer(m, facts) else { return Vec::new() };
        self.sent.push_back(Sent { to: m.from.to_string(), at: facts.now });
        if self.sent.len() > ALL_STATIONS_HOUR * 2 {
            self.sent.pop_front();
        }
        vec![Action::Reply { line: format!("{}: {text}", facts.my_call), delivers: None }]
    }

    /// fldigi's sounder: the header with nothing after it.
    fn heartbeat(&self, facts: &StationFacts) -> Option<String> {
        (!facts.my_call.is_empty()).then(|| format!("{}:", facts.my_call))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shackstack_domain::operating::AssistantSettings;

    fn line(station: &mut Station, s: &AssistantSettings, now: f64, to: &str, body: &str) -> Option<String> {
        let facts = StationFacts { my_call: "N0CALL", grid: "AA00", settings: s, held: &[], now };
        let message = Incoming { from: "K1ABC", to, body, snr_db: Some(-7.4) };
        station.heard(&message, &facts).into_iter().find_map(|a| match a {
            Action::Reply { line, .. } => Some(line),
            Action::Store { .. } => None,
        })
    }

    fn on() -> AssistantSettings {
        AssistantSettings { auto_reply: true, info: "DIPOLE 20W".into(), ..Default::default() }
    }

    #[test]
    fn the_header_is_checked() {
        assert_eq!(crc8("n0call"), "69");
        let mut parser = Parser::default();
        assert!(parser.push("zz <LF>\nn0call:69k1abc?").is_empty());
        let got = parser.push("  <BS>  noise");
        assert_eq!(got, [Directed { from: "N0CALL".into(), to: "K1ABC".into(), body: "?".into() }]);
        let got = parser.push(" <LF>\nn0call:69allcall hello there  <BS>  ");
        assert_eq!(got[0].to, "@ALLCALL");
        assert_eq!(got[0].body, "hello there");
        // A wrong check, and text addressed to no one.
        assert!(parser.push("n0call:00k1abc?  <BS>  ").is_empty());
        assert!(parser.push("n0call:69hello all  <BS>  ").is_empty());
    }

    #[test]
    fn commands_are_answered_only_when_switched_on() {
        let s = on();
        let cases = [
            ("?", "N0CALL: k1abc snr=-7 db"),
            ("@", "N0CALL: k1abc AA00"),
            ("&", "N0CALL: k1abc dipole 20w"),
            ("*", "N0CALL: k1abc ack"),
            ("| come in", "N0CALL: k1abc ack"),
            ("[w1aw]?", "N0CALL: k1abc;w1aw snr=-7 db"),
        ];
        for (body, expected) in cases {
            let got = line(&mut Station::default(), &s, 100.0, "N0CALL", body);
            assert_eq!(got.as_deref(), Some(expected), "{body}");
            let off = AssistantSettings::default();
            assert_eq!(line(&mut Station::default(), &off, 100.0, "N0CALL", body), None);
            assert_eq!(line(&mut Station::default(), &s, 100.0, "@ALLCALL", body), None);
            assert_eq!(line(&mut Station::default(), &s, 100.0, "K2XYZ", body), None);
        }
        let mut station = Station::default();
        station.noted("W1AW", 90.0);
        let got = line(&mut station, &s, 100.0, "N0CALL", "$");
        assert_eq!(got.as_deref(), Some("N0CALL: k1abc Heard:\nw1aw"));
        assert_eq!(line(&mut station, &s, 110.0, "N0CALL", "?"), None, "too soon");
        assert!(line(&mut station, &s, 140.0, "N0CALL", "?").is_some());
        // Plain text is never answered, nor a blocked station.
        assert_eq!(line(&mut Station::default(), &s, 1.0, "N0CALL", "hello"), None);
        let blocked = AssistantSettings { block: vec!["k1abc".into()], ..on() };
        assert_eq!(line(&mut Station::default(), &blocked, 1.0, "N0CALL", "?"), None);
    }

    #[test]
    fn relaying_needs_its_own_switch() {
        let s = on();
        for body in [";w1aw hi", "! say this"] {
            assert_eq!(line(&mut Station::default(), &s, 1.0, "N0CALL", body), None, "{body}");
        }
        let s = AssistantSettings { relay: true, ..on() };
        let got = line(&mut Station::default(), &s, 1.0, "N0CALL", ";w1aw hi there");
        assert_eq!(got.as_deref(), Some("N0CALL: w1aw[k1abc] hi there"));
        let got = line(&mut Station::default(), &s, 1.0, "N0CALL", "! say this");
        assert_eq!(got.as_deref(), Some("N0CALL:  say this"));
        // What was relayed to us is not passed on again.
        assert_eq!(line(&mut Station::default(), &s, 1.0, "N0CALL", "[w1aw];k2xyz hi"), None);
        assert_eq!(line(&mut Station::default(), &s, 1.0, "N0CALL", ";n0call hi"), None);
    }
}
