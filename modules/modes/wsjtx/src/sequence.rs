//! WSJT-X's two-way exchange for the modes here: its message forms
//! (`genStdMsgs`) and auto-sequence (`processMessage`), without the contest
//! settings. Pure protocol state: it proposes messages and never keys anything.
//! GPL-3.0-or-later, after the WSJT-X authors.

use shackstack_domain::module::{Exchange, ExchangeSummary};

/// Unanswered transmissions of the same message before giving up.
const RETRY_LIMIT: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    /// Calling CQ; no partner yet.
    Cq,
    /// Sent our grid to a station's CQ.
    Grid,
    /// Sent a report to a station that answered us.
    Report,
    /// Sent R+report.
    RogerReport,
    /// Sent RRR; repeated until the partner signs off.
    Roger,
    /// Send one 73, then done.
    Final,
    Done,
    GaveUp,
}

pub struct Sequence {
    /// The 77-bit messages of Q65, FST4 and MSK144, which carry whole calls;
    /// otherwise the 72-bit messages of JT65, JT9 and JT4.
    long_form: bool,
    my_call: String,
    my_grid: String,
    partner: Option<String>,
    partner_grid: Option<String>,
    step: Step,
    sent_report: Option<i32>,
    received_report: Option<i32>,
    sends: u32,
    complete: bool,
}

fn report_text(db: i32) -> String {
    format!("{:+03}", db.clamp(-50, 49))
}

fn parse_report(word: &str) -> Option<i32> {
    let body = word.strip_prefix('R').unwrap_or(word);
    (body.len() == 3 && body.starts_with(['+', '-'])).then(|| body.parse().ok())?
}

fn is_grid(word: &str) -> bool {
    let b = word.as_bytes();
    word != "RR73"
        && b.len() == 4
        && b[..2].iter().all(|c| (b'A'..=b'R').contains(c))
        && b[2..].iter().all(u8::is_ascii_digit)
}

/// Hashed calls print in angle brackets.
fn bare(call: &str) -> &str {
    call.trim_start_matches('<').trim_end_matches('>')
}

/// A call the messages carry without hashing: prefix, digit, up to three
/// letters, and perhaps /R or /P.
fn is_standard(call: &str) -> bool {
    let call = call.strip_suffix("/R").or_else(|| call.strip_suffix("/P")).unwrap_or(call);
    let b = call.as_bytes();
    let letters = |s: &[u8]| s.iter().all(u8::is_ascii_uppercase);
    (0..=b.len().min(2)).any(|n| {
        let (prefix, rest) = b.split_at(n);
        let prefix_ok = letters(prefix)
            || (n == 2
                && prefix.iter().all(u8::is_ascii_alphanumeric)
                && prefix.iter().any(u8::is_ascii_uppercase));
        prefix_ok && rest.first().is_some_and(u8::is_ascii_digit) && rest.len() <= 4 && letters(&rest[1..])
    })
}

/// The call without a portable prefix or suffix.
fn base(call: &str) -> &str {
    call.split('/').max_by_key(|part| (is_standard(part), part.len())).unwrap_or(call)
}

fn same_station(a: &str, b: &str) -> bool {
    base(a) == base(b)
}

impl Sequence {
    /// `partner` is the station whose CQ is being answered; `None` calls CQ.
    pub fn new(long_form: bool, my_call: &str, my_grid: &str, partner: Option<&str>) -> Option<Self> {
        let my_call = my_call.trim().to_ascii_uppercase();
        if my_call.is_empty() {
            return None;
        }
        Some(Self {
            long_form,
            my_call,
            my_grid: my_grid.trim().to_ascii_uppercase().chars().take(4).collect(),
            step: if partner.is_some() { Step::Grid } else { Step::Cq },
            partner: partner.map(|p| bare(p.trim()).to_ascii_uppercase()),
            partner_grid: None,
            sent_report: None,
            received_report: None,
            sends: 0,
            complete: false,
        })
    }

    fn advance(&mut self, step: Step) {
        self.step = step;
        self.sends = 0;
    }

    fn message(&self) -> Option<String> {
        let me = self.my_call.as_str();
        let grid = self.my_grid.as_str();
        if self.step == Step::Cq {
            // Only a plain call leaves room for the grid; the 72-bit messages
            // cannot carry it beside a prefix or suffix at all.
            let plain = is_standard(me) && (self.long_form || !me.contains('/'));
            let grid = if plain { grid } else { "" };
            return Some(format!("CQ {me} {grid}"));
        }
        let dx = self.partner.as_deref()?;
        let tail = match self.step {
            Step::Grid => grid.to_string(),
            Step::Report => report_text(self.sent_report?),
            Step::RogerReport => format!("R{}", report_text(self.sent_report?)),
            Step::Roger => "RRR".into(),
            Step::Final => "73".into(),
            Step::Cq | Step::Done | Step::GaveUp => return None,
        };
        if !self.long_form {
            // A compound call is named in full after "DE" where the message allows.
            if me.contains('/') && matches!(self.step, Step::RogerReport | Step::Final) {
                return Some(format!("DE {me} {tail}"));
            }
            return Some(format!("{} {} {tail}", base(dx), base(me)));
        }
        let (mine, theirs) = (is_standard(me), is_standard(dx));
        Some(match (mine, theirs, self.step) {
            (true, true, _) => format!("{dx} {me} {tail}"),
            // One call of the two is sent as a hash, shown in angle brackets.
            (false, _, Step::Grid) => format!("<{dx}> {me}"),
            (true, false, Step::Grid | Step::Report | Step::RogerReport) => format!("<{dx}> {me} {tail}"),
            (false, _, Step::Report | Step::RogerReport) => format!("{dx} <{me}> {tail}"),
            (false, _, _) => format!("<{dx}> {me} {tail}"),
            (true, false, _) => format!("{dx} <{me}> {tail}"),
        })
    }
}

impl Exchange for Sequence {
    fn next_message(&self) -> Option<String> {
        self.message().map(|m| m.trim().to_string())
    }

    fn sent(&mut self) {
        self.sends += 1;
        match self.step {
            Step::Final => {
                self.complete = true;
                self.step = Step::Done;
            }
            // As in WSJT-X, the contact counts once our RRR has gone out.
            Step::Roger => {
                self.complete = true;
                if self.sends >= RETRY_LIMIT {
                    self.step = Step::Done;
                }
            }
            _ if self.sends >= RETRY_LIMIT => self.step = Step::GaveUp,
            _ => {}
        }
    }

    fn heard(&mut self, message: &str, snr_db: Option<f32>) -> bool {
        let words: Vec<&str> = message.split_whitespace().collect();
        let [to, from, rest @ ..] = words.as_slice() else { return false };
        // "DE call ..." names only the sender.
        let (from, to_me) = if *to == "DE" {
            (bare(from), self.partner.is_some())
        } else {
            (bare(from), same_station(bare(to), &self.my_call))
        };
        let partner = self.partner.as_deref();
        // A compound station may sign off with our call and "73" alone.
        if from == "73" && rest.is_empty() && same_station(bare(to), &self.my_call) {
            return self.signed_off("73");
        }
        // Our partner calling someone else or CQ no longer expects our RRR.
        if !to_me {
            let theirs = |w: &&str| partner.is_some_and(|p| same_station(bare(w), p));
            if self.step == Step::Roger && *to == "CQ" && words[1..].iter().any(theirs) {
                self.advance(Step::Done);
                return true;
            }
            return false;
        }
        if partner.is_some_and(|p| !same_station(p, from)) {
            return false;
        }
        let word = rest.first().copied().unwrap_or("");
        // Without a measured SNR there is no honest report to send.
        let measured = snr_db.map(|s| s.round() as i32);
        let roger = word.starts_with('R') && parse_report(word).is_some();
        let plain = !word.starts_with('R') && parse_report(word).is_some();
        match self.step {
            // A compound caller may leave the grid out.
            Step::Cq if is_grid(word) || word.is_empty() => {
                let Some(snr) = measured else { return false };
                self.partner = Some(from.into());
                self.partner_grid = (!word.is_empty()).then(|| word.into());
                self.sent_report = Some(snr);
                self.advance(Step::Report);
            }
            // A caller may skip the grid and open with a report.
            Step::Cq | Step::Grid if plain => {
                let Some(snr) = measured else { return false };
                self.partner.get_or_insert_with(|| from.into());
                self.received_report = parse_report(word);
                self.sent_report = Some(snr);
                self.advance(Step::RogerReport);
            }
            Step::Grid | Step::Report if roger && self.sent_report.or(measured).is_some() => {
                self.sent_report = self.sent_report.or(measured);
                self.received_report = parse_report(word);
                self.advance(Step::Roger);
            }
            Step::RogerReport if matches!(word, "RRR" | "RR73" | "73") => self.advance(Step::Final),
            Step::Roger => return self.signed_off(word),
            _ => return false,
        }
        true
    }

    fn summary(&self) -> ExchangeSummary {
        ExchangeSummary {
            partner: self.partner.clone(),
            partner_grid: self.partner_grid.clone(),
            sent_report: self.sent_report.map(report_text),
            received_report: self.received_report.map(report_text),
            complete: self.complete,
            gave_up: self.step == Step::GaveUp,
        }
    }
}

impl Sequence {
    fn signed_off(&mut self, word: &str) -> bool {
        if self.step != Step::Roger || !matches!(word, "73" | "RR73") {
            return false;
        }
        self.complete = true;
        self.advance(Step::Done);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(a: &mut Sequence, b: &mut Sequence, lose: &[u32]) -> Vec<String> {
        let mut sent = Vec::new();
        for turn in 0..30 {
            let (tx, rx) = if turn % 2 == 0 { (&mut *a, &mut *b) } else { (&mut *b, &mut *a) };
            if let Some(message) = tx.next_message() {
                tx.sent();
                if !lose.contains(&turn) {
                    rx.heard(&message, Some(-7.4));
                }
                sent.push(message);
            }
        }
        sent
    }

    fn pair(long_form: bool, caller: &str, answer: &str) -> (Sequence, Sequence) {
        (
            Sequence::new(long_form, caller, "AA00", None).unwrap(),
            Sequence::new(long_form, answer, "BB11", Some(caller)).unwrap(),
        )
    }

    #[test]
    fn standard_calls_are_recognised() {
        for call in ["K1ABC", "N0AAA", "W9XYZ/P", "2E0AAA", "G4ABC", "9A1A", "K1A"] {
            assert!(is_standard(call), "{call}");
        }
        for call in ["PJ4/K1ABC", "N0CALL", "YW18FIFA", "K1ABC/7", "ABC"] {
            assert!(!is_standard(call), "{call}");
        }
        assert_eq!(base("PJ4/K1ABC"), "K1ABC");
    }

    #[test]
    fn two_stations_complete_even_with_losses() {
        for long_form in [false, true] {
            for lose in [&[][..], &[1], &[2], &[3, 4], &[5]] {
                let (mut a, mut b) = pair(long_form, "N0AAA", "N1BBB");
                let sent = run(&mut a, &mut b, lose);
                let (a, b) = (a.summary(), b.summary());
                assert!(a.complete && b.complete, "{long_form} {lose:?} {a:?} {b:?} {sent:?}");
                assert_eq!(a.partner.as_deref(), Some("N1BBB"));
                assert_eq!(a.partner_grid.as_deref(), Some("BB11"));
                assert_eq!(
                    (a.sent_report.as_deref(), a.received_report.as_deref()),
                    (Some("-07"), Some("-07"))
                );
            }
        }
        let (mut a, mut b) = pair(true, "N0AAA", "N1BBB");
        assert_eq!(
            run(&mut a, &mut b, &[]),
            [
                "CQ N0AAA AA00",
                "N0AAA N1BBB BB11",
                "N1BBB N0AAA -07",
                "N0AAA N1BBB R-07",
                "N1BBB N0AAA RRR",
                "N0AAA N1BBB 73",
            ]
        );
    }

    /// Every message of an exchange must survive WSJT-X's own packing.
    #[test]
    fn wsjtx_encodes_every_message_as_written() {
        use crate::modes::Kind;
        let modes = [Kind::Jt65(0), Kind::Jt9, Kind::Jt4(0), Kind::Msk144, Kind::Fst4 { period: 60 }];
        let calls =
            [("K1ABC", "W9XYZ"), ("PJ4/K1ABC", "W9XYZ"), ("K1ABC", "PJ4/W9XYZ"), ("K1ABC/P", "W9XYZ")];
        let mut failed = Vec::new();
        for kind in modes {
            let long_form = matches!(kind, Kind::Msk144 | Kind::Fst4 { .. });
            for (caller, answer) in calls {
                let (mut a, mut b) = pair(long_form, caller, answer);
                let sent = run(&mut a, &mut b, &[]);
                if !(a.summary().complete && b.summary().complete) {
                    failed.push(format!("{kind:?} {caller} {answer} incomplete: {sent:?}"));
                }
                for message in sent {
                    if let Err(e) = crate::synth::prepare(kind, &message, 1500.0, 12_000) {
                        failed.push(format!("{kind:?} {message}: {e}"));
                    }
                }
            }
        }
        assert!(failed.is_empty(), "{failed:#?}");
    }

    #[test]
    fn ignores_others_and_gives_up() {
        let mut s = Sequence::new(true, "N0AAA", "AA00", Some("N1BBB")).unwrap();
        assert!(!s.heard("N0AAA N2CCC -10", Some(0.0)));
        assert!(!s.heard("N5DDD N1BBB -10", Some(0.0)));
        assert!(!s.heard("N0AAA N1BBB -10", None), "no report without a measurement");
        for _ in 0..RETRY_LIMIT {
            s.sent();
        }
        assert!(s.summary().gave_up && s.next_message().is_none() && !s.summary().complete);
    }
}
