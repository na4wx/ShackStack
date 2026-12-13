//! The station's automatic answers, after JS8Call's directed commands and its
//! restraint: replies only to what asks for one, at a limited rate, almost
//! never to `@ALLCALL`, and never to a blocked station. Text only; the engine
//! decides whether anything may be transmitted.
//!
//! Relaying (`>`) and `HEARTBEAT SNR` follow JS8Call's main window. Passing a
//! message on needs the operator's relay switch; heartbeats are acknowledged
//! only while the operator is sending heartbeats too, as JS8Call requires its
//! heartbeat mode.

use shackstack_domain::operating::{Action, Assistant, Incoming, StationFacts};
use std::collections::VecDeque;

/// Least time between two replies to one station.
const DIRECTED_GAP_S: f64 = 30.0;
/// Least time between two replies to one station's calls to everyone.
const ALLCALL_GAP_S: f64 = 600.0;
/// Least time between two replies to anyone's calls to everyone.
const ALLCALL_ANY_GAP_S: f64 = 60.0;
const PER_STATION_HOUR: usize = 10;
const ALL_STATIONS_HOUR: usize = 30;
/// How long a station counts as heard.
const HEARD_S: f64 = 3600.0;
const HEARING_LISTED: usize = 4;
const MAX_HELD_BODY: usize = 200;
/// A message already passed on this many times is not passed on again.
const MAX_HOPS: usize = 3;

struct Sent {
    to: String,
    at: f64,
    to_all: bool,
    line: String,
}

#[derive(Default)]
pub struct Station {
    /// Newest last.
    heard: VecDeque<(String, f64)>,
    sent: VecDeque<Sent>,
}

fn base(call: &str) -> &str {
    call.split('/').max_by_key(|part| part.len()).unwrap_or(call)
}

fn same(a: &str, b: &str) -> bool {
    base(a).eq_ignore_ascii_case(base(b))
}

fn listed(list: &[String], call: &str) -> bool {
    list.iter().any(|entry| same(entry.trim(), call))
}

/// Block wins; an allow list, when given, admits only its entries.
fn permitted(facts: &StationFacts, call: &str) -> bool {
    !listed(&facts.settings.block, call)
        && (facts.settings.allow.is_empty() || listed(&facts.settings.allow, call))
}

fn grid4(grid: &str) -> Option<String> {
    grid.get(..4).map(str::to_ascii_uppercase)
}

impl Station {
    fn throttled(&self, to: &str, to_all: bool, now: f64) -> bool {
        let hour = self.sent.iter().filter(|s| now - s.at < 3600.0);
        if hour.clone().count() >= ALL_STATIONS_HOUR
            || hour.clone().filter(|s| same(&s.to, to)).count() >= PER_STATION_HOUR
        {
            return true;
        }
        if to_all {
            self.sent.iter().any(|s| {
                (same(&s.to, to) && now - s.at < ALLCALL_GAP_S)
                    || (s.to_all && now - s.at < ALLCALL_ANY_GAP_S)
            })
        } else {
            self.sent.iter().any(|s| same(&s.to, to) && now - s.at < DIRECTED_GAP_S)
        }
    }

    fn heard_recently(&self, call: &str, now: f64) -> bool {
        self.heard.iter().any(|h| same(&h.0, call) && now - h.1 < HEARD_S)
    }

    /// A heartbeat's acknowledgement, naming a message held for the sender.
    fn acknowledge(&self, m: &Incoming, facts: &StationFacts) -> Option<String> {
        let snr = m.snr_db?.round().clamp(-30.0, 31.0) as i32;
        let held = facts.held.iter().find(|h| same(&h.to, m.from));
        let held = held.filter(|_| facts.settings.store_forward);
        let note = held.map_or(String::new(), |h| format!(" MSG ID {}", h.id));
        Some(format!("{} HEARTBEAT SNR {snr:+03}{note}", m.from))
    }

    /// The line, after our callsign, for a `>` message addressed to us: passed
    /// on when it names another station, otherwise answered back along the path.
    fn relayed(&self, m: &Incoming, facts: &StationFacts, text: &str) -> Option<String> {
        if text.len() > MAX_HELD_BODY {
            return None;
        }
        // The stations it has come through, the nearest first.
        let words: Vec<&str> = text.split_whitespace().collect();
        let origins: Vec<&str> =
            words.windows(2).filter(|w| w[0] == "*DE*" || w[0] == "VIA").map(|w| w[1]).collect();
        let next = text.split([' ', '>']).next().unwrap_or("");
        if crate::varicode::callsign(next).is_some() && !next.starts_with('@') {
            let rest = text[next.len()..].trim_start_matches([' ', '>']).trim();
            let loops = origins.iter().any(|c| same(c, facts.my_call));
            let ok = facts.settings.relay
                && !rest.is_empty()
                && !same(next, facts.my_call)
                && !same(next, m.from)
                && origins.len() < MAX_HOPS
                && !loops;
            return ok.then(|| format!("{next}>{rest} *DE* {}", m.from));
        }
        // An acknowledgement is never answered.
        if text.is_empty() || text.starts_with("ACK") {
            return None;
        }
        let path: Vec<&str> = std::iter::once(m.from).chain(origins.iter().rev().copied()).collect();
        if path.len() > MAX_HOPS + 1 || path.iter().any(|c| crate::varicode::callsign(c).is_none()) {
            return None;
        }
        let path = path.join(">");
        let asked = text.split(" *DE*").next().unwrap_or(text).split(" VIA ").next().unwrap_or(text);
        let asked = asked.trim();
        if ["SNR?", "GRID?", "INFO?", "STATUS?", "HEARING?"].contains(&asked) {
            let query = Incoming { from: m.from, to: m.to, body: asked, snr_db: m.snr_db };
            let (answer, _) = self.answer(&query, facts, false)?;
            return Some(format!("{path} {answer}"));
        }
        Some(format!("{path} ACK"))
    }

    /// The text of the answer, after the addressee, and the held message it delivers.
    fn answer(&self, m: &Incoming, facts: &StationFacts, to_all: bool) -> Option<(String, Option<u64>)> {
        let settings = facts.settings;
        let mine: Vec<_> = facts.held.iter().filter(|h| same(&h.to, m.from)).collect();
        let body = m.body.trim();
        if let Some(call) = body.strip_prefix("QUERY CALL ") {
            let call = call.trim_end_matches('?').trim();
            return self.heard_recently(call, facts.now).then(|| ("YES".into(), None));
        }
        if body == "QUERY MSGS" || body == "QUERY MSGS?" {
            return match mine.first() {
                Some(h) if settings.store_forward => Some((format!("YES MSG ID {}", h.id), None)),
                // Only a station asking us directly is told there is nothing.
                _ => (!to_all && settings.store_forward).then(|| ("NO".into(), None)),
            };
        }
        // Nothing else addressed to everyone is answered.
        if to_all {
            return None;
        }
        if let Some(number) = body.strip_prefix("QUERY MSG ") {
            let id: u64 = number.trim().parse().ok()?;
            let held = mine.iter().find(|h| h.id == id).filter(|_| settings.store_forward)?;
            return Some((format!("MSG {} FROM {}", held.body, held.from), Some(id)));
        }
        let text = |value: &str| (!value.trim().is_empty()).then(|| value.trim().to_string());
        let reply = match body {
            "SNR?" | "?" => {
                let snr = m.snr_db?.round().clamp(-30.0, 31.0) as i32;
                format!("SNR {snr:+03}")
            }
            "GRID?" => format!("GRID {}", grid4(facts.grid)?),
            "INFO?" => format!("INFO {}", text(&settings.info)?),
            "STATUS?" => format!("STATUS {}", text(&settings.status)?),
            "HEARING?" => {
                let calls: Vec<&str> = self
                    .heard
                    .iter()
                    .rev()
                    .filter(|h| facts.now - h.1 < HEARD_S && !same(&h.0, m.from))
                    .take(HEARING_LISTED)
                    .map(|h| h.0.as_str())
                    .collect();
                format!("HEARING {}", text(&calls.join(" "))?)
            }
            "AGN?" => {
                let last = self.sent.iter().rev().find(|s| same(&s.to, m.from))?;
                return Some((last.line.clone(), None));
            }
            _ if body.starts_with("MSG TO:") => {
                (settings.store_forward && third_party(body, facts).is_some()).then(|| "ACK".to_string())?
            }
            _ if body.starts_with("MSG ") => "ACK".to_string(),
            _ => return None,
        };
        Some((reply, None))
    }
}

/// The recipient and text of `MSG TO:CALL words`.
fn third_party(body: &str, facts: &StationFacts) -> Option<(String, String)> {
    let rest = body.strip_prefix("MSG TO:")?.trim_start();
    let (to, text) = rest.split_once(' ')?;
    let text = text.trim();
    let call = to.len() >= 3
        && to.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'/')
        && to.bytes().any(|b| b.is_ascii_digit());
    (call && !text.is_empty() && text.len() <= MAX_HELD_BODY && !same(to, facts.my_call))
        .then(|| (to.to_ascii_uppercase(), text.to_string()))
}

impl Assistant for Station {
    fn noted(&mut self, call: &str, now: f64) {
        if crate::varicode::callsign(call).is_none() || call.starts_with('@') {
            return;
        }
        self.heard.retain(|h| h.0 != call && now - h.1 < HEARD_S);
        self.heard.push_back((call.to_string(), now));
        if self.heard.len() > 100 {
            self.heard.pop_front();
        }
    }

    fn heard(&mut self, m: &Incoming, facts: &StationFacts) -> Vec<Action> {
        let mut out = Vec::new();
        self.noted(m.from, facts.now);
        let to_all = m.to.eq_ignore_ascii_case("@ALLCALL");
        let to_me = !m.to.starts_with('@') && same(m.to, facts.my_call);
        let beat = m.to.eq_ignore_ascii_case("@HB")
            && m.body.starts_with("HEARTBEAT")
            && !m.body.starts_with("HEARTBEAT SNR");
        if facts.my_call.is_empty()
            || same(m.from, facts.my_call)
            || crate::varicode::callsign(m.from).is_none()
            || !(to_me || to_all || beat)
            || !permitted(facts, m.from)
        {
            return out;
        }
        if to_me && facts.settings.store_forward {
            if let Some((to, body)) = third_party(m.body.trim(), facts) {
                out.push(Action::Store { from: m.from.to_string(), to, body });
            }
        }
        // Heartbeats and calls to everyone share the slower limit.
        let to_all = to_all || beat;
        if !facts.settings.auto_reply || self.throttled(m.from, to_all, facts.now) {
            return out;
        }
        let answer = if beat {
            let hb = facts.settings.heartbeat_minutes > 0;
            hb.then(|| self.acknowledge(m, facts)).flatten().map(|line| (line, None, String::new()))
        } else if let Some(text) = m.body.strip_prefix('>') {
            let line = to_me.then(|| self.relayed(m, facts, text.trim())).flatten();
            line.map(|line| (line, None, String::new()))
        } else {
            self.answer(m, facts, to_all)
                .map(|(text, delivers)| (format!("{} {text}", m.from), delivers, text))
        };
        if let Some((addressed, delivers, text)) = answer {
            let line = format!("{}: {addressed}", facts.my_call);
            // `AGN?` repeats what follows the addressee.
            let text = if text.is_empty() {
                addressed.split_once(' ').map_or(String::new(), |(_, t)| t.to_string())
            } else {
                text
            };
            self.sent.push_back(Sent { to: m.from.to_string(), at: facts.now, to_all, line: text });
            if self.sent.len() > ALL_STATIONS_HOUR * 2 {
                self.sent.pop_front();
            }
            out.push(Action::Reply { line, delivers });
        }
        out
    }

    fn heartbeat(&self, facts: &StationFacts) -> Option<String> {
        let grid = grid4(facts.grid).unwrap_or_default();
        (!facts.my_call.is_empty())
            .then(|| format!("{}: @HB HEARTBEAT {grid}", facts.my_call).trim_end().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shackstack_domain::operating::{AssistantSettings, Held};

    fn settings() -> AssistantSettings {
        AssistantSettings {
            auto_reply: true,
            store_forward: true,
            info: "DIPOLE 20W".into(),
            ..Default::default()
        }
    }

    fn hear(
        station: &mut Station,
        settings: &AssistantSettings,
        held: &[Held],
        now: f64,
        from: &str,
        to: &str,
        body: &str,
    ) -> Vec<Action> {
        let facts = StationFacts { my_call: "N0CALL", grid: "AA00bb", settings, held, now };
        station.heard(&Incoming { from, to, body, snr_db: Some(-7.4) }, &facts)
    }

    fn line(actions: &[Action]) -> Option<&str> {
        actions.iter().find_map(|a| match a {
            Action::Reply { line, .. } => Some(line.as_str()),
            Action::Store { .. } => None,
        })
    }

    #[test]
    fn answers_queries_in_words_that_can_be_sent() {
        let s = settings();
        let held =
            [Held { id: 4, from: "K2XYZ".into(), to: "K1ABC".into(), body: "SEE YOU AT 1800Z".into() }];
        let cases = [
            ("SNR?", "N0CALL: K1ABC SNR -07"),
            ("GRID?", "N0CALL: K1ABC GRID AA00"),
            ("INFO?", "N0CALL: K1ABC INFO DIPOLE 20W"),
            ("MSG HELLO", "N0CALL: K1ABC ACK"),
            ("MSG TO: K3DEF CALL HOME", "N0CALL: K1ABC ACK"),
            ("QUERY MSGS", "N0CALL: K1ABC YES MSG ID 4"),
            ("QUERY MSG 4", "N0CALL: K1ABC MSG SEE YOU AT 1800Z FROM K2XYZ"),
        ];
        for (asked, expected) in cases {
            let got = hear(&mut Station::default(), &s, &held, 1000.0, "K1ABC", "N0CALL", asked);
            assert_eq!(line(&got), Some(expected), "{asked}");
            // Each answer is a line this mode can actually send.
            crate::synth::frames(&crate::SUBMODES[0], expected).unwrap();
        }
        let mut station = Station::default();
        station.noted("W1AW", 900.0);
        let got = hear(&mut station, &s, &held, 1000.0, "K1ABC", "N0CALL", "HEARING?");
        assert_eq!(line(&got), Some("N0CALL: K1ABC HEARING W1AW"));
        let got = hear(&mut station, &s, &held, 1100.0, "K1ABC", "N0CALL", "AGN?");
        assert_eq!(line(&got), Some("N0CALL: K1ABC HEARING W1AW"));
        crate::synth::frames(
            &crate::SUBMODES[0],
            &Station::default()
                .heartbeat(&StationFacts {
                    my_call: "N0CALL",
                    grid: "AA00",
                    settings: &s,
                    held: &held,
                    now: 0.0,
                })
                .unwrap(),
        )
        .unwrap();
        let got = hear(&mut station, &s, &held, 1200.0, "K1ABC", "N0CALL", "MSG TO: K3DEF CALL HOME");
        assert!(got.contains(&Action::Store {
            from: "K1ABC".into(),
            to: "K3DEF".into(),
            body: "CALL HOME".into()
        }));
        // A message held for someone else is not handed out, and replies are not answered.
        for body in ["QUERY MSG 4", "ACK", "73", "SNR -05", "STATUS?"] {
            let got = hear(&mut Station::default(), &s, &held, 1000.0, "K9OTHER", "N0CALL", body);
            assert_eq!(line(&got), None, "{body}");
        }
    }

    /// Encodes `line` and reads it back as JS8 would.
    fn over_the_air(line: &str) -> crate::assembly::Message {
        let mode = &crate::SUBMODES[0];
        let mut a = crate::assembly::Assembler::new(15.0, 10.0);
        let mut got = None;
        for (i, f) in crate::synth::frames(mode, line).unwrap().iter().enumerate() {
            let content = crate::varicode::unpack(&f.text, f.bits).unwrap();
            got = a.frame(i as f64 * 15.0, 1500.0, f.bits, &content).or(got);
        }
        got.expect(line)
    }

    #[test]
    fn relays_only_when_told_to_and_answers_back_along_the_path() {
        let off = settings();
        let on = AssistantSettings { relay: true, ..settings() };
        let body = over_the_air("K1ABC: N0CALL>K2XYZ HELLO THERE").body;
        assert_eq!(body, "> K2XYZ HELLO THERE");
        assert!(line(&hear(&mut Station::default(), &off, &[], 1.0, "K1ABC", "N0CALL", &body)).is_none());
        let got = hear(&mut Station::default(), &on, &[], 1.0, "K1ABC", "N0CALL", &body);
        assert_eq!(line(&got), Some("N0CALL: K2XYZ>HELLO THERE *DE* K1ABC"));
        // It arrives, and the destination acknowledges back the same way.
        let arrived = over_the_air(line(&got).unwrap());
        assert_eq!((arrived.to.as_str(), arrived.body.as_str()), ("K2XYZ", "> HELLO THERE *DE* K1ABC"));
        let settings_there = settings();
        let facts =
            StationFacts { my_call: "K2XYZ", grid: "BB11", settings: &settings_there, held: &[], now: 1.0 };
        let back = |body: &str| {
            let m = Incoming { from: "N0CALL", to: "K2XYZ", body, snr_db: Some(-7.4) };
            Station::default().heard(&m, &facts)
        };
        let ack = back(&arrived.body);
        assert_eq!(line(&ack), Some("K2XYZ: N0CALL>K1ABC ACK"));
        over_the_air(line(&ack).unwrap());
        assert_eq!(line(&back("> SNR? *DE* K1ABC")), Some("K2XYZ: N0CALL>K1ABC SNR -07"));
        assert_eq!(line(&back("> HELLO")), Some("K2XYZ: N0CALL ACK"));
        // Acknowledgements end there, and long chains and loops are not extended.
        assert_eq!(line(&back("> ACK *DE* K1ABC")), None);
        for body in [
            "> K2XYZ HI *DE* A1AA *DE* B1BB *DE* C1CC",
            "> K2XYZ HI *DE* N0CALL",
            "> N0CALL HI",
            "> K1ABC HI",
        ] {
            let got = hear(&mut Station::default(), &on, &[], 1.0, "K1ABC", "N0CALL", body);
            assert_eq!(line(&got), None, "{body}");
        }
        // Not addressed to us, or with replies off: nothing.
        for to in ["@ALLCALL", "K9OTHER"] {
            assert!(line(&hear(&mut Station::default(), &on, &[], 1.0, "K1ABC", to, &body)).is_none());
        }
        let silent = AssistantSettings { auto_reply: false, ..on };
        assert!(line(&hear(&mut Station::default(), &silent, &[], 1.0, "K1ABC", "N0CALL", &body)).is_none());
    }

    #[test]
    fn heartbeats_are_acknowledged_only_while_heartbeating() {
        let held = [Held { id: 4, from: "K2XYZ".into(), to: "K1ABC".into(), body: "HI".into() }];
        let beating = AssistantSettings { heartbeat_minutes: 15, ..settings() };
        let beat = "HEARTBEAT AA00";
        assert!(line(&hear(&mut Station::default(), &settings(), &[], 1.0, "K1ABC", "@HB", beat)).is_none());
        let mut station = Station::default();
        let got = hear(&mut station, &beating, &[], 1000.0, "K1ABC", "@HB", beat);
        assert_eq!(line(&got), Some("N0CALL: K1ABC HEARTBEAT SNR -07"));
        assert_eq!(over_the_air(line(&got).unwrap()).body, "HEARTBEAT SNR -07");
        assert!(line(&hear(&mut station, &beating, &[], 1300.0, "K1ABC", "@HB", beat)).is_none());
        let got = hear(&mut Station::default(), &beating, &held, 1.0, "K1ABC", "@HB", beat);
        assert_eq!(line(&got), Some("N0CALL: K1ABC HEARTBEAT SNR -07 MSG ID 4"));
        assert!(over_the_air(line(&got).unwrap()).body.contains("MSG ID 4"));
    }

    #[test]
    fn holds_back() {
        let s = settings();
        let mut station = Station::default();
        assert!(line(&hear(&mut station, &s, &[], 1000.0, "K1ABC", "N0CALL", "SNR?")).is_some());
        assert!(line(&hear(&mut station, &s, &[], 1010.0, "K1ABC", "N0CALL", "SNR?")).is_none());
        assert!(line(&hear(&mut station, &s, &[], 1040.0, "K1ABC", "N0CALL", "SNR?")).is_some());
        let mut t = 2000.0;
        let answered = (0..20)
            .filter(|_| {
                t += 40.0;
                line(&hear(&mut station, &s, &[], t, "K1ABC", "N0CALL", "SNR?")).is_some()
            })
            .count();
        assert_eq!(answered, PER_STATION_HOUR - 2);

        // Calls to everyone: no signal reports, and only what we can help with.
        let mut station = Station::default();
        for body in ["SNR?", "GRID?", "QUERY MSGS", "QUERY CALL K2XYZ?"] {
            assert!(
                line(&hear(&mut station, &s, &[], 1000.0, "K1ABC", "@ALLCALL", body)).is_none(),
                "{body}"
            );
        }
        station.noted("K2XYZ", 1000.0);
        let got = hear(&mut station, &s, &[], 1001.0, "K1ABC", "@ALLCALL", "QUERY CALL K2XYZ?");
        assert_eq!(line(&got), Some("N0CALL: K1ABC YES"));
        let again = hear(&mut station, &s, &[], 1300.0, "K1ABC", "@ALLCALL", "QUERY CALL K2XYZ?");
        assert!(line(&again).is_none());

        // Block and allow lists, other stations' traffic and the switches.
        let blocked = AssistantSettings { block: vec!["k1abc".into()], ..settings() };
        assert!(hear(&mut Station::default(), &blocked, &[], 1.0, "K1ABC/P", "N0CALL", "MSG TO: K3DEF X")
            .is_empty());
        let only = AssistantSettings { allow: vec!["K5AAA".into()], ..settings() };
        assert!(hear(&mut Station::default(), &only, &[], 1.0, "K1ABC", "N0CALL", "SNR?").is_empty());
        assert!(line(&hear(&mut Station::default(), &only, &[], 1.0, "K5AAA", "N0CALL", "SNR?")).is_some());
        assert!(hear(&mut Station::default(), &s, &[], 1.0, "K1ABC", "K2XYZ", "SNR?").is_empty());
        assert!(hear(&mut Station::default(), &s, &[], 1.0, "K1ABC", "@GHOST", "SNR?").is_empty());
        let off = AssistantSettings::default();
        assert!(
            hear(&mut Station::default(), &off, &[], 1.0, "K1ABC", "N0CALL", "MSG TO: K3DEF X").is_empty()
        );
    }
}
