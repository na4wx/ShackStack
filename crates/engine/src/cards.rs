//! QSL cards from logged contacts: one as SVG, or a page of them to print.

use crate::Station;
use shackstack_domain::protocol::{Contact, Reply, StationError};
use shackstack_services::qsl;

/// Enough for a sheet run without building an unbounded page.
const MAX_CARDS: usize = 200;

fn fail(e: impl ToString) -> StationError {
    StationError::new("qsl", e.to_string())
}

impl Station {
    pub(crate) fn qsl_card(&self, c: &Contact, message: &str) -> qsl::Card {
        let reference = c.extra.get("MY_SOTA_REF").or_else(|| c.extra.get("MY_SIG_INFO"));
        qsl::Card {
            my_call: self.profile.callsign.clone(),
            my_grid: self.profile.grid.clone(),
            their_call: c.contact.call.clone(),
            date: c.contact.start_utc.get(..10).unwrap_or_default().into(),
            time_utc: c.contact.start_utc.get(11..16).unwrap_or_default().into(),
            band: c.contact.band.clone(),
            mode: c.contact.mode.clone(),
            report_sent: c.contact.rst_sent.clone(),
            activation: reference.map_or_else(String::new, |r| format!("From {r}")),
            message: message.chars().take(80).collect(),
            ..Default::default()
        }
    }

    /// An HTML page of 140 x 90 mm cards, two to an A4 or Letter sheet.
    pub(crate) fn export_qsl_cards(
        &self,
        ids: &[i64],
        message: &str,
        practice: bool,
    ) -> Result<Reply, StationError> {
        if self.profile.callsign.is_empty() {
            return Err(fail("Set your callsign before making cards."));
        }
        if ids.is_empty() || ids.len() > MAX_CARDS {
            return Err(fail("Choose between 1 and 200 contacts."));
        }
        let all = self.contacts(practice)?;
        let mut page = String::from(
            "<!doctype html>\n<html><head><meta charset=\"utf-8\"><title>QSL cards</title>\
             <style>@page{margin:10mm}body{margin:0}svg{display:block;margin:0 auto 8mm;break-inside:avoid}</style>\
             </head><body>\n",
        );
        for id in ids {
            let c = all.iter().find(|c| c.id == *id).ok_or_else(|| fail("A contact is no longer logged."))?;
            page.push_str(&qsl::svg(&self.qsl_card(c, message)));
        }
        page.push_str("</body></html>\n");
        let name = if practice { "qsl-cards-practice.html" } else { "qsl-cards.html" };
        self.write_export(name, page)
    }
}
