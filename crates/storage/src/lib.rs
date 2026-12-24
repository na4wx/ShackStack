//! SQLite logbook. Practice data lives in its own database file, so it cannot
//! reach live logs, awards or uploads by a forgotten WHERE clause.

pub mod adif;
mod awards;
pub mod confirm;

use adif::Record;
use chrono::NaiveDateTime;
use rusqlite::{params, Connection, OptionalExtension};
use shackstack_domain::bands::BANDS;
use shackstack_domain::net::NetMessage;
use shackstack_domain::protocol::{Award, Contact, ImportReport, NewContact, StationError};
use std::collections::BTreeMap;
use std::path::Path;

const MIGRATIONS: &[&str] = &[
    "
CREATE TABLE contacts (
  id INTEGER PRIMARY KEY,
  call TEXT NOT NULL,
  start_utc TEXT NOT NULL,
  band TEXT NOT NULL,
  freq_hz INTEGER NOT NULL,
  mode TEXT NOT NULL,
  rst_sent TEXT NOT NULL,
  rst_rcvd TEXT NOT NULL,
  grid TEXT NOT NULL DEFAULT '',
  notes TEXT NOT NULL DEFAULT '',
  created_utc TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);
CREATE INDEX contacts_call ON contacts(call);
CREATE UNIQUE INDEX contacts_dedupe ON contacts(call, start_utc, band, mode);
CREATE TABLE drafts (key TEXT PRIMARY KEY, value TEXT NOT NULL);
",
    "
ALTER TABLE contacts ADD COLUMN extra TEXT NOT NULL DEFAULT '{}';
ALTER TABLE contacts ADD COLUMN batch INTEGER;
CREATE TABLE history (id INTEGER PRIMARY KEY, contact_id INTEGER NOT NULL, at_utc TEXT NOT NULL
  DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now')), action TEXT NOT NULL, before TEXT NOT NULL);
",
    // The app was called Relay: module ids are part of some saved keys and values.
    "
UPDATE drafts SET key = replace(key, 'relay.mode.', 'shackstack.mode.'),
  value = replace(value, 'relay.mode.', 'shackstack.mode.');
",
    // The chat and file network: the message as JSON, and its content.
    "
CREATE TABLE net_messages (id INTEGER PRIMARY KEY, message TEXT NOT NULL, data BLOB NOT NULL);
",
];

/// Accepted entry modes and their ADIF (MODE, SUBMODE).
const MODES: &[(&str, &str, &str)] = &[
    ("CW", "CW", ""),
    ("USB", "SSB", "USB"),
    ("LSB", "SSB", "LSB"),
    ("AM", "AM", ""),
    ("FM", "FM", ""),
    ("FT8", "FT8", ""),
    ("FT4", "MFSK", "FT4"),
    ("JS8", "MFSK", "JS8"),
    ("RTTY", "RTTY", ""),
    ("PSK31", "PSK", "PSK31"),
    ("PSK63", "PSK", "PSK63"),
    ("PSK125", "PSK", "PSK125"),
    ("PSK250", "PSK", "PSK250"),
    ("PSK500", "PSK", "PSK500"),
    ("QPSK31", "PSK", "QPSK31"),
    ("QPSK63", "PSK", "QPSK63"),
    ("QPSK125", "PSK", "QPSK125"),
    ("QPSK250", "PSK", "QPSK250"),
    ("QPSK500", "PSK", "QPSK500"),
    ("PSK", "PSK", ""),
    ("JT65", "JT65", ""),
    ("JT9", "JT9", ""),
    ("Q65", "MFSK", "Q65"),
    ("FST4", "MFSK", "FST4"),
    ("FST4W", "MFSK", "FST4W"),
    ("MSK144", "MSK144", ""),
    ("WSPR", "WSPR", ""),
    ("PKT", "PKT", ""),
    ("MFSK4", "MFSK", "MFSK4"),
    ("MFSK8", "MFSK", "MFSK8"),
    ("MFSK11", "MFSK", "MFSK11"),
    ("MFSK16", "MFSK", "MFSK16"),
    ("MFSK22", "MFSK", "MFSK22"),
    ("MFSK31", "MFSK", "MFSK31"),
    ("MFSK32", "MFSK", "MFSK32"),
    ("MFSK64", "MFSK", "MFSK64"),
    ("MFSK128", "MFSK", "MFSK128"),
    ("MFSK64L", "MFSK", "MFSK64L"),
    ("MFSK128L", "MFSK", "MFSK128L"),
    ("OLIVIA", "OLIVIA", ""),
    ("CONTESTIA", "CONTESTI", ""),
    ("DOMINOEX", "DOMINO", ""),
    ("THOR", "THOR", ""),
    ("MT63", "MT63", ""),
    ("THROB", "THRB", ""),
    // ADIF has no name for ADRL; this is its mode for ones that adapt their speed.
    ("ADRL", "DYNAMIC", ""),
];

fn db_error(e: rusqlite::Error) -> StationError {
    StationError::new("storage", e.to_string())
}

fn invalid(message: impl Into<String>) -> StationError {
    StationError::new("invalid_contact", message)
}

/// Trims, upper-cases and validates an operator entry.
pub fn validate(c: &NewContact) -> Result<NewContact, StationError> {
    let mut c = c.clone();
    c.call = c.call.trim().to_ascii_uppercase();
    c.grid = c.grid.trim().to_string();
    c.mode = c.mode.trim().to_ascii_uppercase();
    c.rst_sent = c.rst_sent.trim().to_string();
    c.rst_rcvd = c.rst_rcvd.trim().to_string();
    let call_ok = (3..=16).contains(&c.call.len())
        && c.call.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'/')
        && c.call.bytes().any(|b| b.is_ascii_digit())
        && c.call.bytes().any(|b| b.is_ascii_alphabetic());
    if !call_ok {
        return Err(invalid("Callsign needs 3-16 letters, digits or '/', with at least one of each."));
    }
    let raw = c.start_utc.trim().trim_end_matches('Z');
    let time = NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M"))
        .map_err(|_| invalid("Time must be UTC as YYYY-MM-DDTHH:MM."))?;
    c.start_utc = time.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let (_, lo, hi) = BANDS.iter().find(|b| b.0 == c.band).ok_or_else(|| invalid("Unknown band."))?;
    if !(*lo..=*hi).contains(&c.freq_hz) {
        return Err(invalid(format!("Frequency is outside the {} band.", c.band)));
    }
    if !MODES.iter().any(|m| m.0 == c.mode) {
        return Err(invalid("Unsupported mode."));
    }
    for r in [&c.rst_sent, &c.rst_rcvd] {
        let ok = (1..=4).contains(&r.len())
            && r.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'-');
        if !ok {
            return Err(invalid("Reports must be 1-4 characters, e.g. 599, 59 or -12."));
        }
    }
    let g = c.grid.as_bytes();
    let grid_ok = g.is_empty()
        || ((g.len() == 4 || g.len() == 6)
            && g[..2].iter().all(|b| (b'A'..=b'R').contains(&b.to_ascii_uppercase()))
            && g[2..4].iter().all(u8::is_ascii_digit)
            && g[4..].iter().all(|b| (b'A'..=b'X').contains(&b.to_ascii_uppercase())));
    if !grid_ok {
        return Err(invalid("Grid must be empty or a 4/6 character Maidenhead locator."));
    }
    Ok(c)
}

/// Imported records may hold values manual entry would refuse; those stay
/// editable as long as they are not the thing being changed.
fn validate_edit(before: &NewContact, entry: &NewContact) -> Result<NewContact, StationError> {
    let mut probe = entry.clone();
    let same_freq = entry.freq_hz == before.freq_hz && entry.band == before.band;
    if same_freq {
        (probe.band, probe.freq_hz) = ("20m".into(), 14_000_000);
    }
    let same = (
        entry.mode == before.mode,
        entry.rst_sent == before.rst_sent,
        entry.rst_rcvd == before.rst_rcvd,
        entry.grid == before.grid,
    );
    if same.0 {
        probe.mode = "CW".into();
    }
    if same.1 {
        probe.rst_sent = "599".into();
    }
    if same.2 {
        probe.rst_rcvd = "599".into();
    }
    if same.3 {
        probe.grid.clear();
    }
    let mut out = validate(&probe)?;
    if same_freq {
        (out.band, out.freq_hz) = (before.band.clone(), before.freq_hz);
    }
    if same.0 {
        out.mode = before.mode.clone();
    }
    if same.1 {
        out.rst_sent = before.rst_sent.clone();
    }
    if same.2 {
        out.rst_rcvd = before.rst_rcvd.clone();
    }
    if same.3 {
        out.grid = before.grid.clone();
    }
    Ok(out)
}

pub struct Logbook {
    db: Connection,
    practice: bool,
}

const COLUMNS: &str = "id,call,start_utc,band,freq_hz,mode,rst_sent,rst_rcvd,grid,notes,extra";

/// Converts an ADIF record to an entry plus the fields to keep verbatim.
fn from_record(r: &Record) -> Result<(NewContact, Record), String> {
    let get = |k: &str| r.get(k).map(|v| v.trim().to_string()).unwrap_or_default();
    let call = get("CALL").to_ascii_uppercase();
    if call.is_empty() || call.len() > 20 || !call.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'/') {
        return Err(format!("bad or missing CALL {call:?}"));
    }
    let (date, time) = (get("QSO_DATE"), get("TIME_ON"));
    let time = if time.len() == 4 { format!("{time}00") } else { time };
    let start = NaiveDateTime::parse_from_str(&format!("{date}{time}"), "%Y%m%d%H%M%S")
        .map_err(|_| format!("{call}: bad QSO_DATE/TIME_ON"))?;
    let freq_hz = get("FREQ").parse::<f64>().map_or(0, |mhz| (mhz * 1e6).round() as u64);
    let mut band = get("BAND").to_ascii_lowercase();
    if band.is_empty() {
        band = shackstack_domain::bands::band_of(freq_hz).unwrap_or_default().to_string();
    }
    if band.is_empty() {
        return Err(format!("{call}: no BAND or usable FREQ"));
    }
    let (mode, submode) = (get("MODE").to_ascii_uppercase(), get("SUBMODE").to_ascii_uppercase());
    if mode.is_empty() {
        return Err(format!("{call}: no MODE"));
    }
    let known = MODES.iter().find(|m| m.1 == mode && m.2 == submode);
    let name = known.map(|m| m.0.to_string()).unwrap_or_else(|| {
        if submode.is_empty() {
            mode.clone()
        } else {
            submode.clone()
        }
    });
    let entry = NewContact {
        call,
        start_utc: start.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        band,
        freq_hz,
        mode: name,
        rst_sent: get("RST_SENT"),
        rst_rcvd: get("RST_RCVD"),
        grid: get("GRIDSQUARE"),
        notes: get("COMMENT"),
    };
    const MAPPED: &[&str] = &[
        "CALL",
        "QSO_DATE",
        "TIME_ON",
        "FREQ",
        "BAND",
        "MODE",
        "SUBMODE",
        "RST_SENT",
        "RST_RCVD",
        "GRIDSQUARE",
        "COMMENT",
        "APP_SHACKSTACK_PRACTICE",
    ];
    let mut extra: Record = r
        .iter()
        .filter(|(k, _)| !MAPPED.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    // Keep the original mode pair if our name would not write it back the same way.
    if known.is_none() {
        extra.insert("MODE".into(), mode);
        if !submode.is_empty() {
            extra.insert("SUBMODE".into(), submode);
        }
    }
    Ok((entry, extra))
}

fn is_duplicate(e: &rusqlite::Error) -> bool {
    matches!(e, rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation)
}

impl Logbook {
    pub fn open_practice(dir: &Path) -> Result<Self, StationError> {
        Self::open(&dir.join("practice.sqlite"), true)
    }

    pub fn open_live(dir: &Path) -> Result<Self, StationError> {
        Self::open(&dir.join("live.sqlite"), false)
    }

    fn open(path: &Path, practice: bool) -> Result<Self, StationError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| StationError::new("storage", e.to_string()))?;
        }
        Self::init(Connection::open(path).map_err(db_error)?, practice)
    }

    fn init(db: Connection, practice: bool) -> Result<Self, StationError> {
        let version: usize = db.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(db_error)?;
        if version > MIGRATIONS.len() {
            return Err(StationError::new("storage", "Database was written by a newer version."));
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
            db.execute_batch(&format!("BEGIN;{sql}PRAGMA user_version={};COMMIT;", i + 1))
                .map_err(db_error)?;
        }
        Ok(Self { db, practice })
    }

    fn insert(&self, c: &NewContact, extra: &Record, batch: Option<i64>) -> Result<Contact, StationError> {
        let json = serde_json::to_string(extra).map_err(|e| StationError::new("storage", e.to_string()))?;
        let result = self.db.execute(
            "INSERT INTO contacts (call,start_utc,band,freq_hz,mode,rst_sent,rst_rcvd,grid,notes,extra,batch)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                c.call,
                c.start_utc,
                c.band,
                c.freq_hz as i64,
                c.mode,
                c.rst_sent,
                c.rst_rcvd,
                c.grid,
                c.notes,
                json,
                batch
            ],
        );
        match result {
            Ok(_) => Ok(Contact {
                id: self.db.last_insert_rowid(),
                contact: c.clone(),
                practice: self.practice,
                extra: extra.clone(),
            }),
            Err(e) if is_duplicate(&e) => Err(StationError::new(
                "duplicate",
                "A contact with this call, time, band and mode already exists.",
            )),
            Err(e) => Err(db_error(e)),
        }
    }

    /// Saves with extra ADIF fields, such as the park being activated.
    pub fn save_with(
        &self,
        entry: &NewContact,
        fields: &[(String, String)],
    ) -> Result<Contact, StationError> {
        let extra: Record = fields.iter().cloned().collect();
        self.insert(&validate(entry)?, &extra, None)
    }

    /// As [`Self::save_with`], but a contact whose exchange had no signal
    /// reports keeps them blank rather than made up.
    pub fn save_without_reports(
        &self,
        entry: &NewContact,
        fields: &[(String, String)],
    ) -> Result<Contact, StationError> {
        let blank = |r: &str| r.trim().is_empty();
        let mut probe = entry.clone();
        for report in [&mut probe.rst_sent, &mut probe.rst_rcvd] {
            if blank(report) {
                *report = "59".into();
            }
        }
        let mut checked = validate(&probe)?;
        if blank(&entry.rst_sent) {
            checked.rst_sent = String::new();
        }
        if blank(&entry.rst_rcvd) {
            checked.rst_rcvd = String::new();
        }
        let extra: Record = fields.iter().cloned().collect();
        self.insert(&checked, &extra, None)
    }

    pub fn save(&self, entry: &NewContact) -> Result<Contact, StationError> {
        self.insert(&validate(entry)?, &Record::new(), None)
    }

    fn get(&self, id: i64) -> Result<Contact, StationError> {
        self.query("WHERE id = ?1", [id])?
            .pop()
            .ok_or_else(|| StationError::new("not_found", "No such contact."))
    }

    fn remember(&self, action: &str, contact: &Contact) -> Result<(), StationError> {
        let json = serde_json::to_string(contact).map_err(|e| StationError::new("storage", e.to_string()))?;
        self.db
            .execute(
                "INSERT INTO history (contact_id, action, before) VALUES (?1,?2,?3)",
                params![contact.id, action, json],
            )
            .map_err(db_error)?;
        Ok(())
    }

    /// The previous version is kept in the history table.
    pub fn update(&self, id: i64, entry: &NewContact) -> Result<Contact, StationError> {
        let before = self.get(id)?;
        let c = validate_edit(&before.contact, entry)?;
        let tx = self.db.unchecked_transaction().map_err(db_error)?;
        self.remember("update", &before)?;
        let changed = self.db.execute(
            "UPDATE contacts SET call=?2,start_utc=?3,band=?4,freq_hz=?5,mode=?6,rst_sent=?7,rst_rcvd=?8,
             grid=?9,notes=?10 WHERE id=?1",
            params![
                id,
                c.call,
                c.start_utc,
                c.band,
                c.freq_hz as i64,
                c.mode,
                c.rst_sent,
                c.rst_rcvd,
                c.grid,
                c.notes
            ],
        );
        match changed {
            Ok(_) => tx.commit().map_err(db_error)?,
            Err(e) if is_duplicate(&e) => {
                return Err(StationError::new("duplicate", "That would duplicate another contact."))
            }
            Err(e) => return Err(db_error(e)),
        }
        self.get(id)
    }

    pub fn delete(&self, id: i64) -> Result<(), StationError> {
        let before = self.get(id)?;
        let tx = self.db.unchecked_transaction().map_err(db_error)?;
        self.remember("delete", &before)?;
        self.db.execute("DELETE FROM contacts WHERE id=?1", [id]).map_err(db_error)?;
        tx.commit().map_err(db_error)
    }

    fn query<P: rusqlite::Params>(&self, clause: &str, args: P) -> Result<Vec<Contact>, StationError> {
        let mut stmt =
            self.db.prepare(&format!("SELECT {COLUMNS} FROM contacts {clause}")).map_err(db_error)?;
        let rows = stmt
            .query_map(args, |r| {
                let extra: String = r.get(10)?;
                Ok(Contact {
                    id: r.get(0)?,
                    practice: self.practice,
                    contact: NewContact {
                        call: r.get(1)?,
                        start_utc: r.get(2)?,
                        band: r.get(3)?,
                        freq_hz: r.get::<_, i64>(4)? as u64,
                        mode: r.get(5)?,
                        rst_sent: r.get(6)?,
                        rst_rcvd: r.get(7)?,
                        grid: r.get(8)?,
                        notes: r.get(9)?,
                    },
                    extra: serde_json::from_str::<BTreeMap<String, String>>(&extra).unwrap_or_default(),
                })
            })
            .map_err(db_error)?;
        rows.collect::<Result<_, _>>().map_err(db_error)
    }

    pub fn list(&self, query: &str) -> Result<Vec<Contact>, StationError> {
        self.query(
            "WHERE instr(call, upper(?1)) > 0 OR ?1 = '' ORDER BY start_utc DESC, id DESC",
            [query.trim()],
        )
    }

    /// Imports in one transaction; a preview rolls it back.
    pub fn import(&self, text: &str, commit: bool) -> Result<ImportReport, StationError> {
        let records = adif::parse(text).map_err(|e| StationError::new("adif", e))?;
        let tx = self.db.unchecked_transaction().map_err(db_error)?;
        let batch: i64 = self
            .db
            .query_row("SELECT coalesce(max(batch), 0) + 1 FROM contacts", [], |r| r.get(0))
            .map_err(db_error)?;
        let mut report = ImportReport::default();
        for (i, record) in records.iter().enumerate() {
            if !self.practice && record.get("APP_SHACKSTACK_PRACTICE").is_some_and(|v| v == "Y") {
                report
                    .errors
                    .push(format!("record {}: practice contact, not imported into the live log", i + 1));
                continue;
            }
            match from_record(record) {
                Ok((entry, extra)) => match self.insert(&entry, &extra, Some(batch)) {
                    Ok(_) => report.new += 1,
                    Err(e) if e.code == "duplicate" => report.duplicates += 1,
                    Err(e) => return Err(e),
                },
                Err(e) => report.errors.push(format!("record {}: {e}", i + 1)),
            }
        }
        if commit {
            tx.commit().map_err(db_error)?;
            report.batch = (report.new > 0).then_some(batch);
        }
        Ok(report)
    }

    /// Removes the contacts one import added; each goes to history first.
    pub fn rollback_import(&self, batch: i64) -> Result<u32, StationError> {
        let added = self.query("WHERE batch = ?1", [batch])?;
        let tx = self.db.unchecked_transaction().map_err(db_error)?;
        for c in &added {
            self.remember("rollback", c)?;
        }
        self.db.execute("DELETE FROM contacts WHERE batch = ?1", [batch]).map_err(db_error)?;
        tx.commit().map_err(db_error)?;
        Ok(added.len() as u32)
    }

    pub fn export_adif(&self) -> Result<String, StationError> {
        Ok(write_adif(&self.list("")?))
    }

    pub fn awards(&self) -> Result<Vec<Award>, StationError> {
        Ok(awards::estimate(&self.list("")?))
    }

    /// A consistent copy of the database, safe while it is open.
    pub fn backup_to(&self, path: &Path) -> Result<(), StationError> {
        self.db.execute("VACUUM INTO ?1", [path.to_string_lossy()]).map_err(db_error)?;
        Ok(())
    }

    /// Adds contacts from a backup that are not already here.
    pub fn restore_from(&self, path: &Path) -> Result<ImportReport, StationError> {
        let other = Self::init(Connection::open(path).map_err(db_error)?, self.practice)?;
        let tx = self.db.unchecked_transaction().map_err(db_error)?;
        let mut report = ImportReport::default();
        for c in other.list("")? {
            match self.insert(&c.contact, &c.extra, None) {
                Ok(_) => report.new += 1,
                Err(e) if e.code == "duplicate" => report.duplicates += 1,
                Err(e) => return Err(e),
            }
        }
        tx.commit().map_err(db_error)?;
        Ok(report)
    }

    pub fn save_draft(&self, key: &str, value: &str) -> Result<(), StationError> {
        if key.len() > 100 || value.len() > 20_000 {
            return Err(StationError::new("too_large", "Draft is too large."));
        }
        self.db
            .execute(
                "INSERT INTO drafts VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=?2",
                [key, value],
            )
            .map_err(db_error)?;
        Ok(())
    }

    pub fn load_draft(&self, key: &str) -> Result<Option<String>, StationError> {
        self.db
            .query_row("SELECT value FROM drafts WHERE key=?1", [key], |r| r.get(0))
            .optional()
            .map_err(db_error)
    }
}

/// Network messages kept; the oldest go first.
const NET_KEPT: u32 = 1000;

impl Logbook {
    pub fn save_net(&mut self, items: &[(NetMessage, Vec<u8>)]) -> Result<(), StationError> {
        let tx = self.db.transaction().map_err(db_error)?;
        for (message, data) in items {
            let json =
                serde_json::to_string(message).map_err(|e| StationError::new("storage", e.to_string()))?;
            tx.execute(
                "INSERT OR REPLACE INTO net_messages VALUES (?1,?2,?3)",
                params![message.id, json, data],
            )
            .map_err(db_error)?;
        }
        tx.execute(
            "DELETE FROM net_messages WHERE id <= (SELECT max(id) FROM net_messages) - ?1",
            [NET_KEPT],
        )
        .map_err(db_error)?;
        tx.commit().map_err(db_error)
    }

    /// The latest `count`, oldest first.
    pub fn net_messages(&self, count: usize) -> Result<Vec<(NetMessage, Vec<u8>)>, StationError> {
        let mut query = self
            .db
            .prepare("SELECT message, data FROM net_messages ORDER BY id DESC LIMIT ?1")
            .map_err(db_error)?;
        let rows =
            query.query_map([count as i64], |r| Ok((r.get::<_, String>(0)?, r.get(1)?))).map_err(db_error)?;
        let mut out = Vec::new();
        for row in rows {
            let (json, data) = row.map_err(db_error)?;
            // One that cannot be read is no reason to lose the rest.
            if let Ok(message) = serde_json::from_str(&json) {
                out.push((message, data));
            }
        }
        out.reverse();
        Ok(out)
    }

    pub fn net_file(&self, id: u32) -> Result<Option<(NetMessage, Vec<u8>)>, StationError> {
        let row: Option<(String, Vec<u8>)> = self
            .db
            .query_row("SELECT message, data FROM net_messages WHERE id=?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()
            .map_err(db_error)?;
        Ok(row.and_then(|(json, data)| Some((serde_json::from_str(&json).ok()?, data))))
    }

    pub fn clear_net(&self) -> Result<(), StationError> {
        self.db.execute("DELETE FROM net_messages", []).map(|_| ()).map_err(db_error)
    }
}

/// One contact as an ADIF file, for services that take them singly.
pub fn adif_record(contact: &Contact) -> String {
    write_adif(std::slice::from_ref(contact))
}

fn write_adif(contacts: &[Contact]) -> String {
    let mut out = String::from("ADIF export\n<ADIF_VER:5>3.1.4 <PROGRAMID:5>ShackStack <EOH>\n");
    for record in contacts {
        let c = &record.contact;
        let digits: String = c.start_utc.chars().filter(char::is_ascii_digit).collect();
        let known = MODES.iter().find(|m| m.0 == c.mode);
        let kept = |k: &str| record.extra.get(k).map(String::as_str);
        let mode = kept("MODE").or(known.map(|m| m.1)).unwrap_or(&c.mode);
        let submode = kept("SUBMODE").or(known.map(|m| m.2)).unwrap_or("");
        let field = adif::write_field;
        field(&mut out, "CALL", &c.call);
        field(&mut out, "QSO_DATE", digits.get(..8).unwrap_or(""));
        field(&mut out, "TIME_ON", digits.get(8..14).unwrap_or(""));
        field(&mut out, "BAND", &c.band);
        if c.freq_hz > 0 {
            field(&mut out, "FREQ", &format!("{}.{:06}", c.freq_hz / 1_000_000, c.freq_hz % 1_000_000));
        }
        field(&mut out, "MODE", mode);
        field(&mut out, "SUBMODE", submode);
        field(&mut out, "RST_SENT", &c.rst_sent);
        field(&mut out, "RST_RCVD", &c.rst_rcvd);
        field(&mut out, "GRIDSQUARE", &c.grid);
        field(&mut out, "COMMENT", &c.notes.replace(['\r', '\n'], " "));
        for (k, v) in record.extra.iter().filter(|(k, _)| *k != "MODE" && *k != "SUBMODE") {
            field(&mut out, k, v);
        }
        if record.practice {
            field(&mut out, "APP_SHACKSTACK_PRACTICE", "Y");
        }
        out.push_str("<EOR>\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> NewContact {
        NewContact {
            call: "n0call/p".into(),
            start_utc: "2026-01-01T12:00".into(),
            band: "20m".into(),
            freq_hz: 14_050_000,
            mode: "ft4".into(),
            rst_sent: "599".into(),
            rst_rcvd: "-12".into(),
            grid: "".into(),
            notes: "héllo".into(),
        }
    }

    #[test]
    fn saves_survives_reopen_and_exports() {
        let dir = std::env::temp_dir().join(format!("shackstack-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let saved = Logbook::open_practice(&dir).unwrap().save(&entry()).unwrap();
        assert!(saved.practice);
        let log = Logbook::open_practice(&dir).unwrap();
        assert_eq!(log.list("n0c").unwrap()[0].contact.call, "N0CALL/P");
        let text = log.export_adif().unwrap();
        for part in [
            "<CALL:8>N0CALL/P",
            "<MODE:4>MFSK",
            "<SUBMODE:3>FT4",
            "<FREQ:9>14.050000",
            "<COMMENT:6>héllo",
            "<APP_SHACKSTACK_PRACTICE:1>Y",
            "<QSO_DATE:8>20260101",
            "<TIME_ON:6>120000",
        ] {
            assert!(text.contains(part), "missing {part} in {text}");
        }
        assert_eq!(log.save(&entry()).unwrap_err().code, "duplicate");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rejects_bad_entries() {
        let bad = |f: fn(&mut NewContact)| {
            let mut c = entry();
            f(&mut c);
            assert!(validate(&c).is_err(), "{c:?}");
        };
        bad(|c| c.call = "HELLO".into());
        bad(|c| c.start_utc = "2026-13-01T00:00".into());
        bad(|c| c.freq_hz = 7_000_000);
        bad(|c| c.mode = "WARP".into());
        bad(|c| c.rst_sent = "".into());
        bad(|c| c.grid = "ZZ99".into());
    }

    /// LOG-01
    #[test]
    fn import_preview_commit_rollback_and_round_trip() {
        let dir = std::env::temp_dir().join(format!("shackstack-adif-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = Logbook::open_live(&dir).unwrap();
        let text = "<EOH><CALL:6>N0X/QR<QSO_DATE:8>20260101<TIME_ON:4>1200<BAND:3>20m<MODE:4>MFSK<SUBMODE:4>Q65X\
                    <MY_RIG:6>BrandX<QSL_RCVD:1>Y<EOR><CALL:5>N0XYZ<QSO_DATE:8>20261332<TIME_ON:4>1200<BAND:3>20m\
                    <MODE:2>CW<EOR><CALL:5>N0AAA<QSO_DATE:8>20260102<TIME_ON:6>010203<FREQ:6>7.0300<MODE:2>CW<EOR>";
        let preview = log.import(text, false).unwrap();
        assert_eq!((preview.new, preview.duplicates, preview.errors.len(), preview.batch), (2, 0, 1, None));
        assert!(log.list("").unwrap().is_empty(), "preview wrote data");
        let done = log.import(text, true).unwrap();
        assert_eq!(log.import(text, true).unwrap().duplicates, 2);

        let exported = log.export_adif().unwrap();
        for part in ["<MODE:4>MFSK", "<SUBMODE:4>Q65X", "<MY_RIG:6>BrandX", "<BAND:3>40m", "<CALL:6>N0X/QR"] {
            assert!(exported.contains(part), "{part}: {exported}");
        }
        let fresh = Logbook::open_live(&dir.join("fresh")).unwrap();
        assert_eq!(fresh.import(&exported, true).unwrap().new, 2);
        assert_eq!(fresh.export_adif().unwrap(), exported);

        let backup = dir.join("backup.sqlite");
        log.backup_to(&backup).unwrap();
        assert_eq!(log.rollback_import(done.batch.unwrap()).unwrap(), 2);
        assert!(log.list("").unwrap().is_empty());
        assert_eq!(log.restore_from(&backup).unwrap().new, 2);
        assert_eq!(log.restore_from(&backup).unwrap().duplicates, 2);

        let c = log.list("N0AAA").unwrap().remove(0);
        let mut edit = c.contact.clone();
        edit.rst_sent = "579".into();
        edit.rst_rcvd = "559".into();
        assert_eq!(log.update(c.id, &edit).unwrap().contact.rst_sent, "579");
        log.delete(c.id).unwrap();
        assert_eq!(log.delete(c.id).unwrap_err().code, "not_found");
        std::fs::remove_dir_all(dir).ok();
    }

    /// Every mode name the log form can fill in is accepted.
    #[test]
    fn operating_modes_can_be_logged() {
        for mode in [
            "PSK63",
            "PSK500",
            "QPSK31",
            "PSK",
            "PKT",
            "MFSK16",
            "OLIVIA",
            "CONTESTIA",
            "DOMINOEX",
            "THOR",
            "MT63",
            "THROB",
            "JT65",
            "JT9",
            "Q65",
            "FST4",
            "FST4W",
            "MSK144",
            "WSPR",
        ] {
            assert!(MODES.iter().any(|m| m.0 == mode), "{mode}");
        }
    }

    /// Settings saved under the former name follow their mode.
    #[test]
    fn module_ids_from_the_former_name_are_rewritten() {
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch(MIGRATIONS[0]).unwrap();
        db.execute("INSERT INTO drafts VALUES ('settings.relay.mode.cw', 'relay.mode.ft8')", []).unwrap();
        db.execute_batch(MIGRATIONS[2]).unwrap();
        let row: (String, String) =
            db.query_row("SELECT key, value FROM drafts", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(row, ("settings.shackstack.mode.cw".into(), "shackstack.mode.ft8".into()));
    }

    #[test]
    fn practice_records_stay_out_of_the_live_log() {
        let dir = std::env::temp_dir().join(format!("shackstack-split-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let practice = Logbook::open_practice(&dir).unwrap();
        practice.save(&entry()).unwrap();
        let live = Logbook::open_live(&dir).unwrap();
        let report = live.import(&practice.export_adif().unwrap(), true).unwrap();
        assert_eq!((report.new, report.errors.len()), (0, 1));
        std::fs::remove_dir_all(dir).ok();
    }
}
