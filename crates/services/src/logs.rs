//! Log services: eQSL, QRZ Logbook, Club Log and LoTW.
//!
//! These build requests and read replies; the service addresses are HTTPS, so
//! the application sends them with its own [`Transport`]. Send through
//! [`upload`] so the opt-in, duplicate, rate and backoff rules apply. The reply
//! formats follow each service's published interface and have not been checked
//! against the live services.

use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::{DateTime, Utc};

use crate::http::{Request, Response, Secret, Transport};
use crate::queue::{Outcome, Provider, UploadQueue};
use crate::{Error, Result};

pub const EQSL_UPLOAD: &str = "https://www.eqsl.cc/qslcard/ImportADIF.cfm";
pub const EQSL_INBOX: &str = "https://www.eqsl.cc/qslcard/DownloadInBox.cfm";
pub const QRZ_API: &str = "https://logbook.qrz.com/api";
pub const CLUBLOG_REALTIME: &str = "https://clublog.org/realtime.php";
pub const LOTW_REPORT: &str = "https://lotw.arrl.org/lotwuser/lotwreport.adi";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Account {
    Eqsl {
        user: String,
        password: Secret,
    },
    Qrz {
        key: Secret,
    },
    /// `api_key` is issued by Club Log to the application.
    ClubLog {
        email: String,
        password: Secret,
        call: String,
        api_key: Secret,
    },
}

impl Account {
    pub fn provider(&self) -> Provider {
        match self {
            Account::Eqsl { .. } => Provider::Eqsl,
            Account::Qrz { .. } => Provider::QrzLogbook,
            Account::ClubLog { .. } => Provider::ClubLog,
        }
    }

    /// The request that adds one ADIF record.
    pub fn upload_request(&self, adif: &str) -> Request {
        match self {
            Account::Eqsl { user, password } => Request::post_form(
                EQSL_UPLOAD,
                &[("EQSL_USER", user), ("EQSL_PSWD", &password.0), ("ADIFData", adif)],
            ),
            Account::Qrz { key } => {
                Request::post_form(QRZ_API, &[("KEY", &key.0), ("ACTION", "INSERT"), ("ADIF", adif)])
            }
            Account::ClubLog { email, password, call, api_key } => Request::post_form(
                CLUBLOG_REALTIME,
                &[
                    ("email", email),
                    ("password", &password.0),
                    ("callsign", call),
                    ("adif", adif),
                    ("api", &api_key.0),
                ],
            ),
        }
    }

    pub fn outcome(&self, response: &Response) -> Outcome {
        let body = response.body.as_str();
        let refused = || {
            let text: String = body.chars().filter(|c| !c.is_control()).take(200).collect();
            Outcome::Refused(format!("{} {text}", response.status))
        };
        if response.status >= 500 || response.status == 429 {
            return Outcome::Retry;
        }
        // Club Log blocks clients that repeat a rejected login: never retry 4xx.
        if response.status != 200 {
            return refused();
        }
        match self {
            Account::Eqsl { .. } => {
                let lower = body.to_ascii_lowercase();
                if lower.contains("error:") {
                    refused()
                } else if lower.contains("records added") || lower.contains("duplicate") {
                    Outcome::Done
                } else {
                    refused()
                }
            }
            Account::Qrz { .. } => {
                let fields = qrz_fields(body);
                let result = fields.iter().find(|f| f.0 == "RESULT").map(|f| f.1.as_str());
                let duplicate =
                    fields.iter().any(|f| f.0 == "REASON" && f.1.to_ascii_lowercase().contains("duplicate"));
                match result {
                    Some("OK" | "REPLACE") => Outcome::Done,
                    Some("FAIL") if duplicate => Outcome::Done,
                    _ => refused(),
                }
            }
            Account::ClubLog { .. } => Outcome::Done,
        }
    }
}

/// `NAME=value&...`; the ADIF value holds entity-encoded `<` and `>`.
fn qrz_fields(body: &str) -> Vec<(String, String)> {
    let body = body.replace("&lt;", "<").replace("&gt;", ">");
    let mut fields: Vec<(String, String)> = Vec::new();
    for part in body.trim().split('&') {
        match part.split_once('=') {
            Some((k, v)) if !k.is_empty() && k.bytes().all(|b| b.is_ascii_uppercase()) => {
                fields.push((k.to_string(), v.to_string()));
            }
            _ => {
                if let Some(last) = fields.last_mut() {
                    last.1.push('&');
                    last.1.push_str(part);
                }
            }
        }
    }
    fields
}

/// A stable key for one contact, so it is only ever uploaded once.
pub fn contact_key(station_call: &str, call: &str, start_utc: i64, band: &str, mode: &str) -> String {
    [station_call, call, &start_utc.to_string(), band, mode].join("|").to_ascii_uppercase()
}

/// Sends at most one due item for this account. Returns its key, or `None` if
/// nothing was due. Queue items with `queue.push(account.provider(), key, adif)`.
pub fn upload(
    queue: &mut UploadQueue,
    account: &Account,
    transport: &dyn Transport,
    now: u64,
) -> Option<String> {
    let provider = account.provider();
    let item = queue.take_due(provider, now)?;
    let outcome = match transport.send(&account.upload_request(&item.payload)) {
        Ok(response) => account.outcome(&response),
        Err(Error::Invalid(why)) => Outcome::Refused(why),
        Err(_) => Outcome::Retry,
    };
    queue.finish(provider, &item.key, outcome, now);
    Some(item.key)
}

/// QRZ: the whole logbook as ADIF.
pub fn qrz_download(key: &Secret) -> Request {
    Request::post_form(QRZ_API, &[("KEY", &key.0), ("ACTION", "FETCH"), ("OPTION", "ALL")])
}

pub fn qrz_adif(response: &Response) -> Result<String> {
    let fields = qrz_fields(&response.body);
    if response.status != 200 || !fields.iter().any(|f| f.0 == "RESULT" && f.1 == "OK") {
        return Err(Error::Rejected("QRZ did not return the logbook.".into()));
    }
    Ok(fields.into_iter().find(|f| f.0 == "ADIF").map(|f| f.1).unwrap_or_default())
}

fn date(at: i64, format: &str) -> String {
    DateTime::<Utc>::from_timestamp(at, 0).unwrap_or_default().format(format).to_string()
}

/// eQSL InBox: the reply is a page linking to an ADIF file; see [`eqsl_link`].
pub fn eqsl_inbox(user: &str, password: &Secret, since: i64) -> Request {
    Request::post_form(
        EQSL_INBOX,
        &[("UserName", user), ("Password", &password.0), ("RcvdSince", &date(since, "%Y%m%d%H%M"))],
    )
}

pub fn eqsl_link(response: &Response) -> Result<Request> {
    let link = response
        .body
        .split("HREF=\"")
        .flat_map(|s| s.split("href=\""))
        .filter_map(|s| s.split('"').next())
        .find(|l| l.to_ascii_lowercase().ends_with(".adi"))
        .ok_or_else(|| Error::Rejected("eQSL returned no ADIF file.".into()))?;
    let file = link.rsplit('/').next().unwrap_or(link);
    if !file.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) {
        return Err(Error::Protocol("Unexpected eQSL file name.".into()));
    }
    // Built from the file name only, so the reply cannot send us elsewhere.
    Ok(Request::get(&format!("https://www.eqsl.cc/downloadedfiles/{file}"), &[]))
}

/// LoTW confirmations since a date. LoTW takes the password in the query.
pub fn lotw_download(user: &str, password: &Secret, since: i64) -> Request {
    Request::get(
        LOTW_REPORT,
        &[
            ("login", user),
            ("password", &password.0),
            ("qso_query", "1"),
            ("qso_qsl", "yes"),
            // Adds the other station's entity, state, zones and grid.
            ("qso_qsldetail", "yes"),
            ("qso_qslsince", &date(since, "%Y-%m-%d")),
        ],
    )
}

pub fn lotw_adif(response: &Response) -> Result<String> {
    // A bad login returns a web page rather than ADIF.
    if response.status != 200 || !response.body.to_ascii_uppercase().contains("<EOH>") {
        return Err(Error::Rejected(
            "LoTW did not return a report; check the user name and password.".into(),
        ));
    }
    Ok(response.body.clone())
}

/// The user's own TQSL program, if present in one of `directories` (normally
/// the `PATH` entries) or a standard install location.
pub fn find_tqsl(directories: &[PathBuf]) -> Option<PathBuf> {
    let standard = [
        PathBuf::from("/Applications/TrustedQSL/tqsl.app/Contents/MacOS/tqsl"),
        PathBuf::from("/Applications/tqsl.app/Contents/MacOS/tqsl"),
        PathBuf::from("C:\\Program Files (x86)\\TrustedQSL\\tqsl.exe"),
    ];
    directories.iter().map(|d| d.join("tqsl")).chain(standard).find(|p| p.is_file())
}

/// Signs and uploads an ADIF file with TQSL, using one of its station
/// locations. Call only when the operator asked for it. Without TQSL, export
/// the ADIF and let the operator sign it.
pub fn tqsl_upload(tqsl: &Path, station_location: &str, adif: &Path) -> Result<String> {
    if station_location.is_empty() || station_location.starts_with('-') {
        return Err(Error::Invalid("Choose a TQSL station location.".into()));
    }
    let output = Command::new(tqsl)
        .args(["-d", "-u", "-a", "compliant", "-x", "-l", station_location])
        .arg(adif)
        .output()?;
    tqsl_result(output.status.code())
}

fn tqsl_result(code: Option<i32>) -> Result<String> {
    let why = match code {
        Some(0) => return Ok("Uploaded to LoTW.".into()),
        Some(8) => return Ok("Nothing new: all contacts were already uploaded or out of date range.".into()),
        Some(9) => return Ok("Uploaded; duplicates and out-of-range contacts were skipped.".into()),
        Some(1) => "cancelled",
        Some(2) => "rejected by LoTW",
        Some(11) => return Err(Error::Io("TQSL could not reach LoTW.".into())),
        _ => "TQSL reported an error",
    };
    Err(Error::Rejected(format!("TQSL: {why} (exit code {code:?}).")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::PlainHttp;
    use crate::testing::http_once;
    use std::cell::RefCell;

    /// Sends to a local fake server in place of the real address.
    struct Local(std::net::SocketAddr, RefCell<Vec<String>>);

    impl Transport for Local {
        fn send(&self, request: &Request) -> Result<Response> {
            self.1.borrow_mut().push(request.url.clone());
            let mut local = request.clone();
            local.url = format!("http://{}/", self.0);
            PlainHttp::default().send(&local)
        }
    }

    fn key(s: &str) -> Secret {
        Secret(s.into())
    }

    #[test]
    fn uploads_once_and_reads_each_reply() {
        let account = Account::Qrz { key: key("test-key") };
        let mut queue = UploadQueue::default();
        queue.set_enabled(Provider::QrzLogbook, true);
        let id = contact_key("n0call", "n0call/1", 5, "20m", "FT8");
        assert!(queue.push(account.provider(), &id, "<CALL:6>N0CALL<EOR>"));
        let (address, server) = http_once("200 OK", "RESULT=OK&LOGID=1&COUNT=1");
        let transport = Local(address, RefCell::default());
        assert_eq!(upload(&mut queue, &account, &transport, 10), Some(id.clone()));
        assert!(server.join().unwrap().contains("ACTION=INSERT&ADIF=%3CCALL"));
        assert_eq!(transport.1.borrow()[0], QRZ_API);
        assert_eq!(upload(&mut queue, &account, &transport, 1000), None);
        assert!(!queue.push(account.provider(), &id, "x"));

        let reply = |status, body: &str| Response { status, body: body.into() };
        let done = |a: &Account, r| matches!(a.outcome(&r), Outcome::Done);
        assert!(done(&account, reply(200, "RESULT=FAIL&REASON=Unable to add QSO: duplicate")));
        assert!(!done(&account, reply(200, "RESULT=AUTH")));
        let eqsl = Account::Eqsl { user: "N0CALL".into(), password: key("p") };
        assert!(done(&eqsl, reply(200, "Result: 1 out of 1 records added<BR>")));
        assert!(!done(&eqsl, reply(200, "Error: No match on eQSL_User")));
        let club = Account::ClubLog {
            email: "a@example.test".into(),
            password: key("p"),
            call: "N0CALL".into(),
            api_key: key("k"),
        };
        assert!(done(&club, reply(200, "QSO OK")));
        assert!(matches!(club.outcome(&reply(403, "Forbidden")), Outcome::Refused(_)));
        assert!(matches!(club.outcome(&reply(500, "")), Outcome::Retry));
        assert!(!format!("{club:?}").contains("\"p\""));
    }

    #[test]
    fn reads_downloads() {
        let r = |body: &str| Response { status: 200, body: body.into() };
        let adif = qrz_adif(&r("RESULT=OK&COUNT=1&ADIF=&lt;call:6&gt;N0CALL&lt;eor&gt;")).unwrap();
        assert_eq!(adif, "<call:6>N0CALL<eor>");
        let link = eqsl_link(&r("<A HREF=\"../downloadedfiles/abc123.adi\">.ADI file</A>")).unwrap();
        assert_eq!(link.url, "https://www.eqsl.cc/downloadedfiles/abc123.adi");
        assert!(eqsl_link(&r("Error: bad password")).is_err());
        assert!(lotw_download("N0CALL", &key("p"), 0).url.contains("qso_qslsince=1970-01-01"));
        assert!(lotw_adif(&r("<html>Username/password incorrect</html>")).is_err());
        assert!(lotw_adif(&r("x <EOH>")).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn runs_a_stand_in_tqsl() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("shackstack-tqsl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("tqsl");
        std::fs::write(&fake, "#!/bin/sh\n[ \"$7\" = Home ] && exit 9\nexit 2\n").unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_tqsl(std::slice::from_ref(&dir)), Some(fake.clone()));
        assert!(tqsl_upload(&fake, "Home", &dir.join("a.adi")).unwrap().contains("skipped"));
        assert!(tqsl_upload(&fake, "Other", &dir.join("a.adi")).is_err());
        assert!(tqsl_upload(&fake, "-q", &dir.join("a.adi")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
