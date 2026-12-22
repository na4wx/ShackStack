//! The standard FT8/FT4 exchange as a state machine. Pure protocol state: it
//! proposes messages and never keys anything.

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
    /// Sent RR73.
    Roger,
    /// Send one 73, then done.
    Final,
    Done,
    GaveUp,
}

pub struct Sequence {
    my_call: String,
    my_grid: String,
    partner: Option<String>,
    partner_grid: Option<String>,
    step: Step,
    sent_report: Option<i32>,
    received_report: Option<i32>,
    sends: u32,
    /// Grid-exchange contest: grids take the place of signal reports.
    contest: bool,
}

fn report_text(db: i32) -> String {
    format!("{:+03}", db.clamp(-24, 49))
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

impl Sequence {
    /// `partner` is the station whose CQ is being answered; `None` calls CQ.
    pub fn new(my_call: &str, my_grid: &str, partner: Option<&str>) -> Option<Self> {
        let my_call = my_call.trim().to_ascii_uppercase();
        if my_call.is_empty() {
            return None;
        }
        Some(Self {
            my_call,
            my_grid: my_grid.trim().to_ascii_uppercase().chars().take(4).collect(),
            step: if partner.is_some() { Step::Grid } else { Step::Cq },
            partner: partner.map(str::to_ascii_uppercase),
            partner_grid: None,
            sent_report: None,
            received_report: None,
            sends: 0,
            contest: false,
        })
    }

    /// The North American VHF contest form: `CQ TEST`, grid, `R` grid, `RR73`, `73`.
    pub fn contest(my_call: &str, my_grid: &str, partner: Option<&str>) -> Option<Self> {
        let mut sequence = Self::new(my_call, my_grid, partner)?;
        sequence.contest = true;
        Some(sequence)
    }

    fn advance(&mut self, step: Step) {
        self.step = step;
        self.sends = 0;
    }
}

impl Exchange for Sequence {
    fn next_message(&self) -> Option<String> {
        let me = &self.my_call;
        let dx = self.partner.as_deref().unwrap_or("");
        let report = || self.sent_report.map(report_text);
        match self.step {
            Step::Cq => {
                let test = if self.contest { "TEST " } else { "" };
                Some(format!("CQ {test}{me} {}", self.my_grid).trim().to_string())
            }
            Step::Grid => Some(format!("{dx} {me} {}", self.my_grid).trim().to_string()),
            Step::Report => Some(format!("{dx} {me} {}", report()?)),
            Step::RogerReport if self.contest => Some(format!("{dx} {me} R {}", self.my_grid)),
            Step::RogerReport => Some(format!("{dx} {me} R{}", report()?)),
            Step::Roger => Some(format!("{dx} {me} RR73")),
            Step::Final => Some(format!("{dx} {me} 73")),
            Step::Done | Step::GaveUp => None,
        }
    }

    fn sent(&mut self) {
        self.sends += 1;
        match self.step {
            Step::Final => self.step = Step::Done,
            // RR73 is repeated only if the partner repeats; one send completes it.
            Step::Roger => self.step = Step::Done,
            _ if self.sends >= RETRY_LIMIT => self.step = Step::GaveUp,
            _ => {}
        }
    }

    fn heard(&mut self, message: &str, snr_db: Option<f32>) -> bool {
        let words: Vec<&str> = message.split_whitespace().collect();
        let [to, from, rest @ ..] = words.as_slice() else { return false };
        if bare(to) != self.my_call {
            return false;
        }
        let from = bare(from);
        if self.partner.as_deref().is_some_and(|p| p != from) {
            return false;
        }
        let word = rest.first().copied().unwrap_or("");
        if self.contest {
            let roger_grid = (word == "R").then(|| rest.get(1).copied()).flatten();
            match (self.step, word, roger_grid) {
                (Step::Cq, w, _) if is_grid(w) => {
                    self.partner = Some(from.into());
                    self.partner_grid = Some(w.into());
                    self.advance(Step::RogerReport);
                }
                (Step::Grid, w, _) if is_grid(w) => {
                    self.partner_grid = Some(w.into());
                    self.advance(Step::RogerReport);
                }
                (Step::Grid, "R", Some(g)) if is_grid(g) => {
                    self.partner_grid = Some(g.into());
                    self.advance(Step::Roger);
                }
                (Step::RogerReport, "RR73" | "RRR" | "73", _) => self.advance(Step::Final),
                (Step::RogerReport, "R", Some(g)) if is_grid(g) => self.advance(Step::Roger),
                _ => return false,
            }
            return true;
        }
        // Without a measured SNR there is no honest report to send.
        let measured = snr_db.map(|s| s.round() as i32);
        match (self.step, word) {
            (Step::Cq, w) if is_grid(w) => {
                let Some(snr) = measured else { return false };
                self.partner = Some(from.into());
                self.partner_grid = Some(w.into());
                self.sent_report = Some(snr);
                self.advance(Step::Report);
            }
            // A caller may skip the grid and open with a report.
            (Step::Cq | Step::Grid, w) if !w.starts_with('R') && parse_report(w).is_some() => {
                let Some(snr) = measured else { return false };
                self.partner.get_or_insert_with(|| from.into());
                self.received_report = parse_report(w);
                self.sent_report = Some(snr);
                self.advance(Step::RogerReport);
            }
            (Step::Report, w) if w.starts_with('R') && parse_report(w).is_some() => {
                self.received_report = parse_report(w);
                self.advance(Step::Roger);
            }
            (Step::RogerReport, "RR73" | "RRR" | "73") => self.advance(Step::Final),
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
            complete: self.step == Step::Done,
            gave_up: self.step == Step::GaveUp,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(mut a: Sequence, mut b: Sequence, lose: &[u32]) -> (ExchangeSummary, ExchangeSummary) {
        for turn in 0..20 {
            let (tx, rx) = if turn % 2 == 0 { (&mut a, &mut b) } else { (&mut b, &mut a) };
            if let Some(message) = tx.next_message() {
                tx.sent();
                if !lose.contains(&turn) {
                    rx.heard(&message, Some(-7.4));
                }
            }
        }
        (a.summary(), b.summary())
    }

    /// DIG-03
    #[test]
    fn two_stations_complete_even_with_losses() {
        for lose in [&[][..], &[1], &[2], &[3, 4]] {
            let caller = Sequence::new("N0AAA", "AA00", None).unwrap();
            let answer = Sequence::new("N1BBB", "BB11", Some("N0AAA")).unwrap();
            let (a, b) = run(caller, answer, lose);
            assert!(a.complete && b.complete, "{lose:?} {a:?} {b:?}");
            assert_eq!(a.partner.as_deref(), Some("N1BBB"));
            assert_eq!((a.sent_report.as_deref(), a.received_report.as_deref()), (Some("-07"), Some("-07")));
            assert_eq!(a.partner_grid.as_deref(), Some("BB11"));
        }
    }

    #[test]
    fn ignores_others_and_gives_up() {
        let mut s = Sequence::new("N0AAA", "AA00", Some("N1BBB")).unwrap();
        assert!(!s.heard("N0AAA N2CCC -10", Some(0.0)));
        assert!(!s.heard("N5DDD N1BBB -10", Some(0.0)));
        assert!(!s.heard("N0AAA N1BBB -10", None), "no report without a measurement");
        for _ in 0..RETRY_LIMIT {
            s.sent();
        }
        assert!(s.summary().gave_up && s.next_message().is_none() && !s.summary().complete);
    }

    #[test]
    fn contest_exchanges_grids_instead_of_reports() {
        let caller = Sequence::contest("N0AAA", "AA00", None).unwrap();
        assert_eq!(caller.next_message().as_deref(), Some("CQ TEST N0AAA AA00"));
        for lose in [&[][..], &[1], &[2]] {
            let caller = Sequence::contest("N0AAA", "AA00", None).unwrap();
            let answer = Sequence::contest("N1BBB", "BB11", Some("N0AAA")).unwrap();
            let (a, b) = run(caller, answer, lose);
            assert!(a.complete && b.complete, "{lose:?} {a:?} {b:?}");
            assert_eq!(a.partner_grid.as_deref(), Some("BB11"));
            assert_eq!(b.partner_grid.as_deref(), Some("AA00"));
            assert_eq!(a.sent_report, None);
        }
    }
}
