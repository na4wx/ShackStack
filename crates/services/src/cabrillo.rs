//! Cabrillo 3.0 logs with per-contest checks. Scoring is not computed; the
//! sponsor's rules of the current year are the authority.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};

use crate::{Error, Result};

/// One exchange field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Rst,
    /// CQ zone 1-40.
    CqZone,
    /// ITU zone 1-90, or a headquarters abbreviation.
    ItuZoneOrHq,
    Serial,
    /// State, province, section or `DX`.
    Qth,
    /// State/province, or serial, or power: whatever that station sends.
    Any,
    Name,
    Precedence,
    Check,
    Section,
    FieldDayClass,
    Grid4,
}

impl Field {
    fn accepts(self, v: &str) -> bool {
        let number = |low: u32, high: u32| v.parse::<u32>().is_ok_and(|n| (low..=high).contains(&n));
        let letters = |low: usize, high: usize| {
            (low..=high).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_alphabetic())
        };
        match self {
            Field::Rst => (2..=3).contains(&v.len()) && number(11, 599),
            Field::CqZone => number(1, 40),
            Field::ItuZoneOrHq => number(1, 90) || letters(1, 8),
            Field::Serial => number(1, 999_999),
            Field::Qth | Field::Section => letters(2, 4),
            Field::Any | Field::Name => !v.is_empty() && v.len() <= 10,
            Field::Precedence => matches!(v, "Q" | "A" | "B" | "U" | "M" | "S"),
            Field::Check => v.len() == 2 && number(0, 99),
            Field::FieldDayClass => {
                let split = v.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(v.len());
                v[..split].parse::<u32>().is_ok_and(|n| n > 0) && letters_of(&v[split..])
            }
            Field::Grid4 => {
                let b = v.as_bytes();
                b.len() == 4
                    && (b'A'..=b'R').contains(&b[0])
                    && (b'A'..=b'R').contains(&b[1])
                    && b[2].is_ascii_digit()
                    && b[3].is_ascii_digit()
            }
        }
    }
}

fn letters_of(v: &str) -> bool {
    (1..=2).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_uppercase())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bands {
    /// 160-10 m without the WARC bands.
    Hf,
    TenMetres,
    TopBand,
    /// 50 MHz and up.
    Vhf,
    /// Field Day: everything but the WARC bands and 60 m.
    NonWarc,
}

pub struct Contest {
    /// The `CONTEST:` value.
    pub id: &'static str,
    pub sent: &'static [Field],
    pub received: &'static [Field],
    /// Allowed Cabrillo mode codes.
    pub modes: &'static [&'static str],
    pub bands: Bands,
}

use Field::*;

const fn contest(
    id: &'static str,
    exchange: &'static [Field],
    modes: &'static [&'static str],
    bands: Bands,
) -> Contest {
    Contest { id, sent: exchange, received: exchange, modes, bands }
}

pub const CONTESTS: &[Contest] = &[
    contest("CQ-WW-CW", &[Rst, CqZone], &["CW"], Bands::Hf),
    contest("CQ-WW-SSB", &[Rst, CqZone], &["PH"], Bands::Hf),
    contest("CQ-WW-RTTY", &[Rst, CqZone, Qth], &["RY"], Bands::Hf),
    contest("CQ-WPX-CW", &[Rst, Serial], &["CW"], Bands::Hf),
    contest("CQ-WPX-SSB", &[Rst, Serial], &["PH"], Bands::Hf),
    contest("CQ-WPX-RTTY", &[Rst, Serial], &["RY"], Bands::Hf),
    contest("ARRL-DX-CW", &[Rst, Any], &["CW"], Bands::Hf),
    contest("ARRL-DX-SSB", &[Rst, Any], &["PH"], Bands::Hf),
    contest("ARRL-SS-CW", &[Serial, Precedence, Check, Section], &["CW"], Bands::Hf),
    contest("ARRL-SS-SSB", &[Serial, Precedence, Check, Section], &["PH"], Bands::Hf),
    contest("ARRL-10", &[Rst, Any], &["CW", "PH"], Bands::TenMetres),
    contest("ARRL-160", &[Rst, Any], &["CW"], Bands::TopBand),
    contest("IARU-HF", &[Rst, ItuZoneOrHq], &["CW", "PH"], Bands::Hf),
    contest("NAQP-CW", &[Name, Qth], &["CW"], Bands::Hf),
    contest("NAQP-SSB", &[Name, Qth], &["PH"], Bands::Hf),
    contest("NAQP-RTTY", &[Name, Qth], &["RY"], Bands::Hf),
    contest("ARRL-FIELD-DAY", &[FieldDayClass, Section], &["CW", "PH", "DG", "RY", "FM"], Bands::NonWarc),
    contest("ARRL-VHF-JAN", &[Grid4], &["CW", "PH", "FM", "DG", "RY"], Bands::Vhf),
    contest("ARRL-VHF-JUN", &[Grid4], &["CW", "PH", "FM", "DG", "RY"], Bands::Vhf),
    contest("ARRL-VHF-SEP", &[Grid4], &["CW", "PH", "FM", "DG", "RY"], Bands::Vhf),
];

pub fn find(id: &str) -> Option<&'static Contest> {
    CONTESTS.iter().find(|c| c.id.eq_ignore_ascii_case(id))
}

#[derive(Debug, Clone)]
pub struct Qso {
    pub frequency_hz: u64,
    /// `CW`, `PH`, `FM`, `RY` or `DG`.
    pub mode: String,
    /// Unix seconds, UTC.
    pub at: i64,
    pub sent: Vec<String>,
    pub call: String,
    pub received: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Header {
    pub callsign: String,
    /// Extra tags in order, such as `("CATEGORY-OPERATOR", "SINGLE-OP")`.
    pub tags: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Index into the contact list; `None` for the header.
    pub qso: Option<usize>,
    /// A warning does not stop the export.
    pub warning: bool,
    pub message: String,
}

/// The band token and Cabrillo frequency field for a frequency.
fn band(hz: u64) -> Option<(&'static str, String, Option<Bands>)> {
    let khz = (hz + 500) / 1000;
    let hf = |name, set| Some((name, khz.to_string(), set));
    let vhf = |name: &'static str| Some((name, name.to_string(), Some(Bands::Vhf)));
    match hz / 1000 {
        1_800..=2_000 => hf("160M", Some(Bands::TopBand)),
        3_500..=4_000 => hf("80M", Some(Bands::Hf)),
        7_000..=7_300 => hf("40M", Some(Bands::Hf)),
        14_000..=14_350 => hf("20M", Some(Bands::Hf)),
        21_000..=21_450 => hf("15M", Some(Bands::Hf)),
        28_000..=29_700 => hf("10M", Some(Bands::TenMetres)),
        50_000..=54_000 => vhf("50"),
        144_000..=148_000 => vhf("144"),
        222_000..=225_000 => vhf("222"),
        420_000..=450_000 => vhf("432"),
        902_000..=928_000 => vhf("902"),
        1_240_000..=1_300_000 => vhf("1.2G"),
        2_300_000..=2_450_000 => vhf("2.3G"),
        3_300_000..=3_500_000 => vhf("3.4G"),
        5_650_000..=5_925_000 => vhf("5.7G"),
        10_000_000..=10_500_000 => vhf("10G"),
        _ => None,
    }
}

fn allowed(bands: Bands, set: Bands) -> bool {
    match bands {
        Bands::Hf => matches!(set, Bands::Hf | Bands::TenMetres | Bands::TopBand),
        Bands::NonWarc => true,
        only => only == set,
    }
}

fn call_ok(call: &str) -> bool {
    (3..=15).contains(&call.len())
        && call.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'/')
        && call.bytes().any(|b| b.is_ascii_digit())
        && call.bytes().any(|b| b.is_ascii_alphabetic())
}

fn token_ok(v: &str) -> bool {
    !v.is_empty() && v.bytes().all(|b| b.is_ascii_graphic())
}

pub fn check(contest: &Contest, header: &Header, qsos: &[Qso]) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut add = |qso, warning, message: String| problems.push(Problem { qso, warning, message });
    if !call_ok(&header.callsign.to_ascii_uppercase()) {
        add(None, false, "The station callsign is missing or malformed.".into());
    }
    for (tag, value) in &header.tags {
        let tag_ok = token_ok(tag) && tag.bytes().all(|b| b.is_ascii_uppercase() || b == b'-');
        if !tag_ok || value.contains(['\r', '\n']) {
            add(None, false, format!("Header {tag:?} is malformed."));
        }
    }
    for required in ["CATEGORY-OPERATOR", "CATEGORY-BAND", "CATEGORY-POWER"] {
        if !header.tags.iter().any(|(t, _)| t == required) {
            add(None, true, format!("{required} is not set; most sponsors require it."));
        }
    }
    if qsos.is_empty() {
        add(None, false, "There are no contacts.".into());
    }
    let mut seen = BTreeSet::new();
    for (i, q) in qsos.iter().enumerate() {
        let call = q.call.to_ascii_uppercase();
        if !call_ok(&call) {
            add(Some(i), false, format!("Bad callsign {:?}.", q.call));
        }
        let mode = q.mode.to_ascii_uppercase();
        if !contest.modes.contains(&mode.as_str()) {
            add(Some(i), false, format!("Mode {mode} is not part of {}.", contest.id));
        }
        match band(q.frequency_hz) {
            Some((name, _, Some(set))) if allowed(contest.bands, set) => {
                // VHF contests allow one contact per band and grid; rovers may repeat.
                let grid = if contest.bands == Bands::Vhf { q.received.first().cloned() } else { None };
                let dupe_mode = if contest.bands == Bands::NonWarc
                    || contest.id == "IARU-HF"
                    || contest.id == "ARRL-10"
                {
                    mode.clone()
                } else {
                    String::new()
                };
                let dupe_band = if contest.id.starts_with("ARRL-SS") { "" } else { name };
                if !seen.insert((call.clone(), dupe_band, dupe_mode, grid)) {
                    add(Some(i), true, format!("Duplicate contact with {call}; leave it in the log."));
                }
            }
            _ => add(Some(i), false, format!("{} Hz is outside the {} bands.", q.frequency_hz, contest.id)),
        }
        if DateTime::<Utc>::from_timestamp(q.at, 0).is_none() || q.at <= 0 {
            add(Some(i), false, "The date and time are missing.".into());
        }
        for (side, fields, values) in
            [("sent", contest.sent, &q.sent), ("received", contest.received, &q.received)]
        {
            // CQ WW RTTY: the QTH is sent only by some stations ("DX" elsewhere).
            if fields.len() != values.len() {
                add(Some(i), false, format!("The {side} exchange needs {} fields.", fields.len()));
                continue;
            }
            for (field, value) in fields.iter().zip(values) {
                let value = value.to_ascii_uppercase();
                if !token_ok(&value) || !field.accepts(&value) {
                    add(Some(i), false, format!("Bad {side} {field:?}: {value:?}."));
                }
            }
        }
    }
    problems
}

/// The log file text, or every problem when any of them is not a warning.
pub fn export(contest: &Contest, header: &Header, qsos: &[Qso]) -> Result<String> {
    let problems = check(contest, header, qsos);
    let errors: Vec<String> = problems
        .iter()
        .filter(|p| !p.warning)
        .map(|p| match p.qso {
            Some(i) => format!("Contact {}: {}", i + 1, p.message),
            None => p.message.clone(),
        })
        .collect();
    if !errors.is_empty() {
        return Err(Error::Invalid(errors.join("\n")));
    }
    let mine = header.callsign.to_ascii_uppercase();
    let mut out = format!("START-OF-LOG: 3.0\r\nCONTEST: {}\r\nCALLSIGN: {mine}\r\n", contest.id);
    out.push_str("CREATED-BY: ShackStack\r\n");
    for (tag, value) in &header.tags {
        if !matches!(
            tag.as_str(),
            "CONTEST" | "CALLSIGN" | "CREATED-BY" | "START-OF-LOG" | "END-OF-LOG" | "QSO"
        ) {
            out.push_str(&format!("{tag}: {value}\r\n"));
        }
    }
    let mut ordered: Vec<&Qso> = qsos.iter().collect();
    ordered.sort_by_key(|q| q.at);
    for q in ordered {
        let (Some((_, frequency, _)), Some(at)) =
            (band(q.frequency_hz), DateTime::<Utc>::from_timestamp(q.at, 0))
        else {
            continue;
        };
        let exchange = |v: &[String]| {
            v.iter().map(|f| format!("{:<6}", f.to_ascii_uppercase())).collect::<Vec<_>>().join(" ")
        };
        out.push_str(&format!(
            "QSO: {frequency:>5} {} {} {mine:<13} {} {:<13} {}",
            q.mode.to_ascii_uppercase(),
            at.format("%Y-%m-%d %H%M"),
            exchange(&q.sent),
            q.call.to_ascii_uppercase(),
            exchange(&q.received),
        ));
        out.truncate(out.trim_end().len());
        out.push_str("\r\n");
    }
    out.push_str("END-OF-LOG:\r\n");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_string).collect()
    }

    fn qso(hz: u64, sent: &str, received: &str) -> Qso {
        Qso {
            frequency_hz: hz,
            mode: "CW".into(),
            at: 1_795_880_520,
            sent: words(sent),
            call: "N0CALL/1".into(),
            received: words(received),
        }
    }

    #[test]
    fn exports_and_validates() {
        let ww = find("cq-ww-cw").unwrap();
        let header =
            Header { callsign: "N0CALL".into(), tags: vec![("CATEGORY-POWER".into(), "LOW".into())] };
        let text = export(ww, &header, &[qso(14_025_300, "599 4", "599 25")]).unwrap();
        assert!(text.starts_with("START-OF-LOG: 3.0\r\nCONTEST: CQ-WW-CW\r\n"));
        assert!(text.contains("\r\nQSO: 14025 CW 2026-11-28 "), "{text}");
        assert!(text.ends_with("END-OF-LOG:\r\n"));
        let line = text.lines().find(|l| l.starts_with("QSO:")).unwrap();
        assert_eq!(words(line)[5..], words("N0CALL 599 4 N0CALL/1 599 25"));

        let bad = [qso(10_110_000, "599 4", "599 41"), qso(14_025_000, "599", "599 4")];
        let Err(Error::Invalid(why)) = export(ww, &header, &bad) else { panic!() };
        assert!(why.contains("outside") && why.contains("CqZone") && why.contains("needs 2 fields"), "{why}");

        let ss = find("ARRL-SS-CW").unwrap();
        let two = [qso(7_030_000, "1 A 99 MO", "22 B 74 STX"), qso(14_030_000, "2 A 99 MO", "30 B 74 STX")];
        let problems = check(ss, &header, &two);
        assert!(problems.iter().all(|p| p.warning));
        assert!(problems.iter().any(|p| p.message.starts_with("Duplicate")));

        let vhf = find("ARRL-VHF-JUN").unwrap();
        let text = export(vhf, &header, &[qso(144_200_000, "EM48", "FN31")]).unwrap();
        assert!(text.contains("QSO:   144 CW"));
        assert!(Field::FieldDayClass.accepts("3A") && !Field::FieldDayClass.accepts("A"));
        let injected =
            Header { callsign: "N0CALL".into(), tags: vec![("SOAPBOX".into(), "a\nQSO: x".into())] };
        assert!(export(vhf, &injected, &[qso(144_200_000, "EM48", "FN31")]).is_err());
    }
}
