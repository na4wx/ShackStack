//! POTA and SOTA references and the rules for a valid activation.
//!
//! Format checks only: whether a park or summit exists needs the programme's
//! own list. Progress is a local estimate, never an official credit.

use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Programme {
    Pota,
    Sota,
}

fn all(s: &str, f: fn(&u8) -> bool) -> bool {
    s.bytes().all(|b| f(&b))
}

/// The canonical form of a reference, or `None` if it is not shaped like one.
/// POTA: `US-0001`. SOTA: `W7W/LC-001`.
pub fn reference(programme: Programme, text: &str) -> Option<String> {
    let text = text.trim().to_ascii_uppercase();
    let (head, number) = text.rsplit_once('-')?;
    let ok = match programme {
        Programme::Pota => {
            (1..=4).contains(&head.len())
                && all(head, u8::is_ascii_alphanumeric)
                && (4..=5).contains(&number.len())
                && all(number, u8::is_ascii_digit)
        }
        Programme::Sota => head.split_once('/').is_some_and(|(association, region)| {
            (1..=4).contains(&association.len())
                && all(association, u8::is_ascii_alphanumeric)
                && region.len() == 2
                && all(region, u8::is_ascii_alphanumeric)
                && number.len() == 3
                && all(number, u8::is_ascii_digit)
                && number != "000"
        }),
    };
    ok.then_some(text)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub call: String,
    pub band: String,
    pub mode: String,
    /// Unix seconds, UTC.
    pub at: i64,
    pub via_repeater: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// Contacts that count towards the target.
    pub counted: u32,
    pub needed: u32,
    pub duplicates: u32,
    /// The activation itself is valid.
    pub activated: bool,
    /// SOTA only: enough contacts for the summit's points.
    pub points_qualified: bool,
    pub summary: String,
}

/// Progress for the UTC day containing `day` (Unix seconds).
///
/// POTA needs 10 contacts in one UTC day; the same station counts once per band
/// and mode. SOTA needs one contact to activate and four different stations to
/// earn points. Repeater contacts count for neither.
pub fn progress(programme: Programme, contacts: &[Contact], day: i64) -> Progress {
    let day = day.div_euclid(86_400);
    let mut seen = BTreeSet::new();
    let mut duplicates = 0;
    for c in contacts.iter().filter(|c| c.at.div_euclid(86_400) == day && !c.via_repeater) {
        let call = c.call.trim().to_ascii_uppercase();
        let key = match programme {
            Programme::Pota => (call, c.band.to_ascii_uppercase(), c.mode.to_ascii_uppercase()),
            Programme::Sota => (call, String::new(), String::new()),
        };
        if !seen.insert(key) {
            duplicates += 1;
        }
    }
    let counted = seen.len() as u32;
    let (needed, activated, points_qualified) = match programme {
        Programme::Pota => (10, counted >= 10, false),
        Programme::Sota => (4, counted >= 1, counted >= 4),
    };
    let summary = match programme {
        Programme::Pota if activated => format!("Valid activation: {counted} contacts this UTC day."),
        Programme::Pota => format!("{counted} of 10 contacts this UTC day."),
        Programme::Sota if points_qualified => {
            format!("Activated and qualified for points: {counted} stations.")
        }
        Programme::Sota if activated => format!("Activated; {counted} of 4 stations needed for points."),
        Programme::Sota => "No contacts yet.".into(),
    };
    Progress { counted, needed, duplicates, activated, points_qualified, summary }
}

/// The UTC day, earlier in `day`'s calendar year, on which this summit already
/// qualified for points. SOTA awards a summit's points once per year.
pub fn sota_points_already(contacts: &[Contact], day: i64) -> Option<i64> {
    let year = |at: i64| chrono::DateTime::from_timestamp(at, 0).map(|t| chrono::Datelike::year(&t));
    let today = day.div_euclid(86_400);
    let mut days: BTreeSet<i64> = contacts.iter().map(|c| c.at.div_euclid(86_400)).collect();
    days.retain(|d| *d < today && year(d * 86_400) == year(day));
    days.into_iter().find(|d| progress(Programme::Sota, contacts, d * 86_400).points_qualified)
}

/// ADIF fields to add to a contact made while activating `my_reference`.
pub fn adif_fields(programme: Programme, my_reference: &str) -> Vec<(&'static str, String)> {
    let Some(r) = reference(programme, my_reference) else { return Vec::new() };
    match programme {
        Programme::Pota => vec![("MY_SIG", "POTA".into()), ("MY_SIG_INFO", r.clone()), ("MY_POTA_REF", r)],
        Programme::Sota => vec![("MY_SOTA_REF", r)],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_and_rules() {
        assert_eq!(reference(Programme::Pota, " us-0001 ").as_deref(), Some("US-0001"));
        assert!(reference(Programme::Pota, "US-1").is_none());
        assert_eq!(reference(Programme::Sota, "w7w/lc-001").as_deref(), Some("W7W/LC-001"));
        assert!(reference(Programme::Sota, "W7W-001").is_none());
        let qso = |call: &str, band: &str, at| Contact {
            call: call.into(),
            band: band.into(),
            mode: "SSB".into(),
            at,
            via_repeater: false,
        };
        let mut log: Vec<_> = (0..9).map(|i| qso(&format!("N0CALL/{i}"), "20m", 1000 + i)).collect();
        log.push(qso("N0CALL/0", "20m", 2000));
        log.push(qso("N0CALL/9", "20m", 86_400));
        let p = progress(Programme::Pota, &log, 0);
        assert_eq!((p.counted, p.duplicates, p.activated), (9, 1, false));
        log.push(qso("N0CALL/0", "40m", 3000));
        assert!(progress(Programme::Pota, &log, 0).activated);
        let s = progress(Programme::Sota, &log[..3], 0);
        assert!(s.activated && !s.points_qualified);
        assert!(progress(Programme::Sota, &log, 0).points_qualified);
        // 2026-06-01: qualified that day, so a later day that year earns nothing new.
        let june = 1_780_272_000;
        let summit: Vec<_> = (0..4).map(|i| qso(&format!("N0CALL/{i}"), "20m", june + i)).collect();
        assert_eq!(sota_points_already(&summit, june + 86_400), Some(june / 86_400));
        assert_eq!(sota_points_already(&summit, june), None);
        assert_eq!(sota_points_already(&summit, june + 365 * 86_400), None);
        assert_eq!(adif_fields(Programme::Sota, "g/ld-001"), [("MY_SOTA_REF", "G/LD-001".to_string())]);
    }
}
