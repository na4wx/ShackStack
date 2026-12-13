//! Local progress estimates from logged fields. They use only what the log (or
//! an import) actually records; nothing is inferred from a callsign, and none
//! of this is official award credit.

use shackstack_domain::protocol::{Award, Contact};
use std::collections::{BTreeMap, BTreeSet};

fn confirmed(c: &Contact) -> bool {
    let is = |k: &str, v: &str| c.extra.get(k).is_some_and(|x| x.eq_ignore_ascii_case(v));
    ["QSL_RCVD", "LOTW_QSL_RCVD", "EQSL_QSL_RCVD"].iter().any(|k| is(k, "Y")) || is("APP_QRZLOG_STATUS", "C")
}

fn count(
    contacts: &[Contact],
    name: &str,
    target: u32,
    detail: &str,
    key: impl Fn(&Contact) -> Option<String>,
) -> Award {
    let mut worked = BTreeSet::new();
    let mut verified = BTreeSet::new();
    for c in contacts {
        if let Some(k) = key(c) {
            if confirmed(c) {
                verified.insert(k.clone());
            }
            worked.insert(k);
        }
    }
    Award {
        name: name.into(),
        worked: worked.len() as u32,
        confirmed: verified.len() as u32,
        target,
        detail: detail.into(),
    }
}

/// (programme, reference, day) or (call, band, mode).
type Triple = (String, String, String);

const STATES: &str =
    "AL AK AZ AR CA CO CT DE FL GA HI ID IL IN IA KS KY LA ME MD MA MI MN MS MO MT NE NV NH NJ \
NM NY NC ND OH OK OR PA RI SC SD TN TX UT VT VA WA WV WI WY";

pub fn estimate(contacts: &[Contact]) -> Vec<Award> {
    let field = |c: &Contact, k: &str| {
        c.extra.get(k).map(|v| v.trim().to_ascii_uppercase()).filter(|v| !v.is_empty())
    };
    let mut awards = vec![
        count(contacts, "Grid squares (4 character)", 100, "From GRIDSQUARE.", |c| {
            c.contact.grid.get(..4).map(str::to_ascii_uppercase)
        }),
        count(contacts, "DXCC entities", 100, "Only contacts whose log carries a DXCC number.", |c| {
            field(c, "DXCC")
        }),
        count(
            contacts,
            "US states",
            50,
            "Only contacts whose log carries STATE with DXCC 291, 110 or 6.",
            |c| {
                let us = matches!(field(c, "DXCC").as_deref(), Some("291" | "110" | "6"));
                field(c, "STATE").filter(|s| us && STATES.split_whitespace().any(|x| x == s))
            },
        ),
        count(contacts, "Continents", 6, "From CONT.", |c| {
            field(c, "CONT").filter(|v| ["NA", "SA", "EU", "AF", "AS", "OC"].contains(&v.as_str()))
        }),
        count(contacts, "CQ zones", 40, "From CQZ.", |c| field(c, "CQZ")),
    ];
    // Activations: unique contacts per reference and UTC day.
    let mut activations: BTreeMap<Triple, BTreeSet<Triple>> = BTreeMap::new();
    for c in contacts {
        let (Some(program), Some(reference)) = (field(c, "MY_SIG"), field(c, "MY_SIG_INFO")) else {
            continue;
        };
        if program == "POTA" {
            let day = c.contact.start_utc.get(..10).unwrap_or("").to_string();
            activations.entry((program, reference, day)).or_default().insert((
                c.contact.call.clone(),
                c.contact.band.clone(),
                c.contact.mode.clone(),
            ));
        }
    }
    // SOTA: four different stations from a summit in one UTC day earn its points.
    let mut summits: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    for c in contacts {
        if let Some(reference) = field(c, "MY_SOTA_REF") {
            let day = c.contact.start_utc.get(..10).unwrap_or("").to_string();
            summits.entry((reference, day)).or_default().insert(c.contact.call.clone());
        }
    }
    for ((reference, day), stations) in summits {
        awards.push(Award {
            name: format!("SOTA {reference} on {day}"),
            worked: stations.len() as u32,
            confirmed: 0,
            target: 4,
            detail: "Different stations that UTC day. One activates; four earn points, once per summit per calendar year.".into(),
        });
    }
    for ((program, reference, day), unique) in activations {
        awards.push(Award {
            name: format!("{program} {reference} on {day}"),
            worked: unique.len() as u32,
            confirmed: 0,
            target: 10,
            detail: "Unique call/band/mode that UTC day; check the program's current rules.".into(),
        });
    }
    awards
}

#[cfg(test)]
mod tests {
    use super::*;
    use shackstack_domain::protocol::NewContact;

    #[test]
    fn counts_only_recorded_data() {
        let contact = |call: &str, grid: &str, extra: &[(&str, &str)]| Contact {
            id: 0,
            practice: false,
            extra: extra.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            contact: NewContact {
                call: call.into(),
                start_utc: "2026-01-01T12:00:00Z".into(),
                band: "20m".into(),
                freq_hz: 0,
                mode: "CW".into(),
                rst_sent: String::new(),
                rst_rcvd: String::new(),
                grid: grid.into(),
                notes: String::new(),
            },
        };
        let park = [("MY_SIG", "POTA"), ("MY_SIG_INFO", "US-0000")];
        let list = [
            contact("N0A", "FN31aa", &[("DXCC", "291"), ("STATE", "CT"), ("QSL_RCVD", "Y")]),
            contact("N0B", "FN31bb", &[("STATE", "NY")]),
            contact("N0C", "", &park),
            contact("N0C", "", &park),
        ];
        let got = estimate(&list);
        let by = |n: &str| got.iter().find(|a| a.name.starts_with(n)).unwrap();
        assert_eq!((by("Grid").worked, by("Grid").confirmed), (1, 1));
        assert_eq!(by("US states").worked, 1, "STATE without a US DXCC does not count");
        assert_eq!(by("POTA").worked, 1, "duplicate counted once");
    }
}
