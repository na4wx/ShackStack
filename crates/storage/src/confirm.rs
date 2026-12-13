//! Matching confirmations from LoTW, eQSL or QRZ (as ADIF) to logged contacts,
//! and marking those the operator accepts.

use crate::adif::{self, Record};
use crate::{adif_record, db_error, Logbook};
use chrono::NaiveDateTime;
use rusqlite::params;
use shackstack_domain::protocol::{Contact, StationError};
use shackstack_domain::records::ConfirmationMatch;

/// Services accept clocks that differ by this much.
const WINDOW_S: i64 = 30 * 60;
/// Facts about the other station, copied only where the log has none.
const DETAILS: &[&str] = &["DXCC", "STATE", "CQZ", "CONT", "GRIDSQUARE"];

pub struct Plan {
    pub matched: Vec<(ConfirmationMatch, Vec<(String, String)>)>,
    pub already: u32,
    pub unmatched: Vec<String>,
}

fn get<'a>(r: &'a Record, key: &str) -> &'a str {
    r.get(key).map_or("", |v| v.trim())
}

fn time(date: &str, time: &str) -> Option<i64> {
    let time = if time.len() == 4 { format!("{time}00") } else { time.to_string() };
    NaiveDateTime::parse_from_str(&format!("{date}{time}"), "%Y%m%d%H%M%S")
        .ok()
        .map(|t| t.and_utc().timestamp())
}

/// (mode, submode) with the voice sidebands folded into SSB.
fn mode_of(r: &Record) -> (String, String) {
    let mode = get(r, "MODE").to_ascii_uppercase();
    let sub = get(r, "SUBMODE").to_ascii_uppercase();
    match (mode.as_str(), sub.as_str()) {
        ("SSB" | "USB" | "LSB" | "PHONE", _) => ("SSB".into(), String::new()),
        _ => (mode, sub),
    }
}

fn same_mode(a: &(String, String), b: &(String, String)) -> bool {
    let effective = |m: &(String, String)| if m.1.is_empty() { m.0.clone() } else { m.1.clone() };
    // "PSK" confirms PSK31 and "MFSK" confirms FT4 when one side names no submode.
    effective(a) == effective(b) || (a.0 == b.0 && (a.1.is_empty() || b.1.is_empty()))
}

/// What a record from `source` says is confirmed, or `None` if it is not.
fn marks(source: &str, r: &Record) -> Option<Vec<(String, String)>> {
    let yes = |k: &str| get(r, k).eq_ignore_ascii_case("Y");
    let mut out: Vec<(String, String)> = Vec::new();
    let mut add = |k: &str, v: &str| out.push((k.to_string(), v.to_string()));
    match source {
        "lotw" => {
            if yes("QSL_RCVD") || yes("LOTW_QSL_RCVD") {
                add("LOTW_QSL_RCVD", "Y");
            }
        }
        // The eQSL InBox holds only cards received.
        "eqsl" => add("EQSL_QSL_RCVD", "Y"),
        "qrz" => {
            if get(r, "APP_QRZLOG_STATUS").eq_ignore_ascii_case("C") {
                add("APP_QRZLOG_STATUS", "C");
            }
            for key in ["LOTW_QSL_RCVD", "EQSL_QSL_RCVD"] {
                if yes(key) {
                    add(key, "Y");
                }
            }
        }
        _ => {}
    }
    (!out.is_empty()).then_some(out)
}

impl Logbook {
    /// What applying `text` would change. Nothing is written.
    pub fn plan_confirmations(&self, source: &str, text: &str) -> Result<Plan, StationError> {
        let records = adif::parse(text).map_err(|e| StationError::new("adif", e))?;
        let log: Vec<(Contact, Record, Option<i64>)> = self
            .list("")?
            .into_iter()
            .map(|c| {
                let record = adif::parse(&adif_record(&c)).ok().and_then(|mut v| v.pop()).unwrap_or_default();
                let at = time(get(&record, "QSO_DATE"), get(&record, "TIME_ON"));
                (c, record, at)
            })
            .collect();
        let mut used = std::collections::BTreeSet::new();
        let mut plan = Plan { matched: Vec::new(), already: 0, unmatched: Vec::new() };
        for r in &records {
            let Some(mut fields) = marks(source, r) else { continue };
            let call = get(r, "CALL").to_ascii_uppercase();
            let band = get(r, "BAND").to_ascii_lowercase();
            let mode = mode_of(r);
            let at = time(get(r, "QSO_DATE"), get(r, "TIME_ON"));
            let mine = get(r, "STATION_CALLSIGN");
            let found = log
                .iter()
                .filter(|(c, record, _)| {
                    let theirs = get(record, "STATION_CALLSIGN");
                    !used.contains(&c.id)
                        && c.contact.call == call
                        && c.contact.band == band
                        && same_mode(&mode_of(record), &mode)
                        && (mine.is_empty() || theirs.is_empty() || theirs.eq_ignore_ascii_case(mine))
                })
                .filter_map(|(c, record, logged)| Some(((logged.as_ref()? - at?).abs(), c, record)))
                .filter(|(apart, ..)| *apart <= WINDOW_S)
                .min_by_key(|(apart, ..)| *apart);
            let Some((_, contact, logged)) = found else {
                plan.unmatched.push(format!(
                    "{call} {band} {} {} {}",
                    if mode.1.is_empty() { &mode.0 } else { &mode.1 },
                    get(r, "QSO_DATE"),
                    get(r, "TIME_ON"),
                ));
                continue;
            };
            used.insert(contact.id);
            fields.retain(|(k, v)| !get(logged, k).eq_ignore_ascii_case(v));
            for key in DETAILS {
                let value = get(r, key);
                if !value.is_empty() && get(logged, key).is_empty() {
                    fields.push(((*key).to_string(), value.to_string()));
                }
            }
            if fields.is_empty() {
                plan.already += 1;
                continue;
            }
            let c = &contact.contact;
            plan.matched.push((
                ConfirmationMatch {
                    id: contact.id,
                    call: c.call.clone(),
                    start_utc: c.start_utc.clone(),
                    band: c.band.clone(),
                    mode: c.mode.clone(),
                    adds: fields.iter().map(|(k, _)| k.clone()).collect(),
                },
                fields,
            ));
        }
        Ok(plan)
    }

    /// Writes a plan in one transaction; each contact's old form goes to history.
    pub fn apply_confirmations(&self, plan: &Plan) -> Result<u32, StationError> {
        let tx = self.db.unchecked_transaction().map_err(db_error)?;
        for (found, fields) in &plan.matched {
            let before = self.get(found.id)?;
            self.remember("confirm", &before)?;
            let mut extra = before.extra.clone();
            for (key, value) in fields {
                // The grid has its own column; keep a single copy of it.
                if key == "GRIDSQUARE" {
                    self.db
                        .execute("UPDATE contacts SET grid=?2 WHERE id=?1", params![found.id, value])
                        .map_err(db_error)?;
                } else {
                    extra.insert(key.clone(), value.clone());
                }
            }
            let json =
                serde_json::to_string(&extra).map_err(|e| StationError::new("storage", e.to_string()))?;
            self.db
                .execute("UPDATE contacts SET extra=?2 WHERE id=?1", params![found.id, json])
                .map_err(db_error)?;
        }
        tx.commit().map_err(db_error)?;
        Ok(plan.matched.len() as u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shackstack_domain::protocol::NewContact;

    fn contact(call: &str, mode: &str, start: &str) -> NewContact {
        NewContact {
            call: call.into(),
            start_utc: start.into(),
            band: "20m".into(),
            freq_hz: 14_074_000,
            mode: mode.into(),
            rst_sent: "599".into(),
            rst_rcvd: "599".into(),
            grid: String::new(),
            notes: String::new(),
        }
    }

    fn record(fields: &[(&str, &str)]) -> String {
        let mut out = String::from("header <EOH>\n");
        for (k, v) in fields {
            adif::write_field(&mut out, k, v);
        }
        out + "<EOR>\n<APP_LoTW_EOF>\n"
    }

    #[test]
    fn matches_previews_and_marks() {
        let dir = std::env::temp_dir().join(format!("shackstack-confirm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = Logbook::open_live(&dir).unwrap();
        log.save(&contact("N0AAA", "FT4", "2026-01-01T12:00")).unwrap();
        log.save(&contact("N0BBB", "USB", "2026-01-01T13:00")).unwrap();
        let base = |call, mode, at| {
            [("CALL", call), ("BAND", "20M"), ("MODE", mode), ("QSO_DATE", "20260101"), ("TIME_ON", at)]
        };
        let mut lotw = base("N0AAA", "FT4", "1220").to_vec();
        lotw.extend([("QSL_RCVD", "Y"), ("DXCC", "291"), ("STATE", "CT"), ("GRIDSQUARE", "FN31")]);
        let text = record(&lotw);

        let plan = log.plan_confirmations("lotw", &text).unwrap();
        assert_eq!((plan.matched.len(), plan.already, plan.unmatched.len()), (1, 0, 0));
        assert_eq!(plan.matched[0].0.adds, ["LOTW_QSL_RCVD", "DXCC", "STATE", "GRIDSQUARE"]);
        assert!(log.awards().unwrap().iter().all(|a| a.confirmed == 0), "a preview wrote");
        assert_eq!(log.apply_confirmations(&plan).unwrap(), 1);
        let awards = log.awards().unwrap();
        let states = awards.iter().find(|a| a.name == "US states").unwrap();
        assert_eq!((states.worked, states.confirmed), (1, 1));
        assert_eq!(log.list("N0AAA").unwrap()[0].contact.grid, "FN31");
        assert_eq!(log.plan_confirmations("lotw", &text).unwrap().already, 1);

        // Sidebands confirm SSB; too late, or another band, matches nothing.
        let eqsl = |at| record(&base("N0BBB", "SSB", at));
        assert_eq!(log.plan_confirmations("eqsl", &eqsl("1300")).unwrap().matched.len(), 1);
        assert_eq!(log.plan_confirmations("eqsl", &eqsl("1400")).unwrap().unmatched.len(), 1);
        // A QRZ record that is not confirmed is ignored.
        let qrz = |status| {
            let mut r = base("N0BBB", "SSB", "1300").to_vec();
            r.push(("APP_QRZLOG_STATUS", status));
            record(&r)
        };
        assert!(log.plan_confirmations("qrz", &qrz("N")).unwrap().matched.is_empty());
        let plan = log.plan_confirmations("qrz", &qrz("C")).unwrap();
        log.apply_confirmations(&plan).unwrap();
        let grids = log.awards().unwrap();
        assert_eq!(grids.iter().find(|a| a.name.starts_with("Grid")).unwrap().confirmed, 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
