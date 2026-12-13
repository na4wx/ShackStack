//! QSL confirmations: fetched from LoTW, eQSL or QRZ when the operator asks, or
//! loaded from a saved report, previewed, then applied to the log.

use crate::online::{unix, Curl, Done};
use crate::Station;
use shackstack_domain::protocol::{Reply, StationError};
use shackstack_domain::records::{ConfirmAccount, ConfirmationPreview};
use shackstack_services::http::{Secret, Transport};
use shackstack_services::logs;

fn fail(e: impl ToString) -> StationError {
    StationError::new("confirmations", e.to_string())
}

/// What is loaded and waiting for the operator.
#[derive(Default)]
pub(crate) struct Pending {
    source: &'static str,
    text: String,
    downloading: bool,
    error: Option<String>,
}

fn source_name(name: &str) -> Option<&'static str> {
    ["lotw", "eqsl", "qrz"].into_iter().find(|s| *s == name)
}

/// The service's report as ADIF. Passwords go only into the request.
fn fetch(account: ConfirmAccount, since: i64, transport: &dyn Transport) -> Result<String, String> {
    let send = |r| transport.send(&r).map_err(|e| e.to_string());
    let text = |e: shackstack_services::Error| e.to_string();
    match account {
        ConfirmAccount::Lotw { user, password } => {
            let reply = send(logs::lotw_download(&user, &Secret(password), since))?;
            logs::lotw_adif(&reply).map_err(text)
        }
        ConfirmAccount::Eqsl { user, password } => {
            let page = send(logs::eqsl_inbox(&user, &Secret(password), since))?;
            let file = send(logs::eqsl_link(&page).map_err(text)?)?;
            if file.status != 200 {
                return Err("eQSL did not give the file.".into());
            }
            Ok(file.body)
        }
        ConfirmAccount::Qrz { key } => {
            let reply = send(logs::qrz_download(&Secret(key)))?;
            logs::qrz_adif(&reply).map_err(text)
        }
    }
}

impl Station {
    pub(crate) fn download_confirmations(
        &mut self,
        account: ConfirmAccount,
        since: &str,
    ) -> Result<(), StationError> {
        if self.confirmations.downloading {
            return Err(fail("A download is already running."));
        }
        let source = match account {
            ConfirmAccount::Lotw { .. } => "lotw",
            ConfirmAccount::Eqsl { .. } => "eqsl",
            ConfirmAccount::Qrz { .. } => "qrz",
        };
        let since = unix(since);
        self.confirmations = Pending { source, downloading: true, ..Pending::default() };
        self.background(move || {
            Done::Confirmations(fetch(account, since, &Curl::default()).map(|text| (source, text)))
        });
        Ok(())
    }

    pub(crate) fn confirmations_fetched(&mut self, result: Result<(&'static str, String), String>) {
        // Discarded while it was on the way.
        if !self.confirmations.downloading {
            return;
        }
        match result {
            Ok((source, text)) => self.confirmations = Pending { source, text, ..Pending::default() },
            Err(e) => {
                self.confirmations.downloading = false;
                self.confirmations.error = Some(e);
            }
        }
    }

    pub(crate) fn load_confirmations(&mut self, source: &str, text: String) -> Result<(), StationError> {
        let source = source_name(source).ok_or_else(|| fail("Choose LoTW, eQSL or QRZ."))?;
        // Refuse a file that is not ADIF before showing anything.
        shackstack_storage::adif::parse(&text).map_err(fail)?;
        self.confirmations = Pending { source, text, ..Pending::default() };
        Ok(())
    }

    pub(crate) fn discard_confirmations(&mut self) {
        self.confirmations = Pending::default();
    }

    pub(crate) fn confirmation_status(&self, practice: bool) -> Result<Reply, StationError> {
        let pending = &self.confirmations;
        let mut preview = ConfirmationPreview {
            source: pending.source.into(),
            downloading: pending.downloading,
            error: pending.error.clone(),
            ..ConfirmationPreview::default()
        };
        if !pending.text.is_empty() {
            match self.log(practice).plan_confirmations(pending.source, &pending.text) {
                Ok(plan) => {
                    preview.matched = plan.matched.into_iter().map(|m| m.0).collect();
                    preview.already = plan.already;
                    preview.unmatched = plan.unmatched;
                }
                Err(e) => preview.error = Some(e.message),
            }
        }
        Ok(Reply::Confirmations(preview))
    }

    pub(crate) fn apply_confirmations(&mut self, practice: bool) -> Result<Reply, StationError> {
        let pending = &self.confirmations;
        if pending.text.is_empty() {
            return Err(fail("Nothing is loaded to apply."));
        }
        let log = self.log(practice);
        let plan = log.plan_confirmations(pending.source, &pending.text)?;
        let done = log.apply_confirmations(&plan)?;
        self.discard_confirmations();
        Ok(Reply::Text(format!("Marked {done} contacts.")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use shackstack_services::http::{PlainHttp, Request, Response};
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener};

    /// Sends to a local fake in place of the real address.
    struct Local(SocketAddr);

    impl Transport for Local {
        fn send(&self, request: &Request) -> shackstack_services::Result<Response> {
            let mut local = request.clone();
            let path = request.url.splitn(4, '/').nth(3).unwrap_or_default();
            local.url = format!("http://{}/{path}", self.0);
            PlainHttp::default().send(&local)
        }
    }

    /// Answers one request per body, returning the request heads and bodies.
    fn fake(bodies: &'static [&'static str]) -> (Local, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let thread = std::thread::spawn(move || {
            bodies
                .iter()
                .map(|body| {
                    let (mut s, _) = listener.accept().unwrap();
                    let mut seen = Vec::new();
                    let mut chunk = [0; 1024];
                    loop {
                        let n = s.read(&mut chunk).unwrap();
                        seen.extend_from_slice(&chunk[..n]);
                        let text = String::from_utf8_lossy(&seen).into_owned();
                        let Some((head, rest)) = text.split_once("\r\n\r\n") else { continue };
                        let length = head
                            .lines()
                            .find_map(|l| l.strip_prefix("Content-Length: "))
                            .and_then(|v| v.parse::<usize>().ok())
                            .unwrap_or(0);
                        if rest.len() >= length {
                            break;
                        }
                    }
                    write!(s, "HTTP/1.0 200 OK\r\n\r\n{body}").unwrap();
                    String::from_utf8_lossy(&seen).into_owned()
                })
                .collect()
        });
        (Local(address), thread)
    }

    #[test]
    fn each_service_report_is_fetched() {
        let (transport, server) = fake(&["report <EOH> <CALL:5>N0AAA<EOR>"]);
        let lotw = ConfirmAccount::Lotw { user: "N0CALL".into(), password: "p".into() };
        assert!(fetch(lotw, 0, &transport).unwrap().contains("N0AAA"));
        let seen = server.join().unwrap();
        assert!(seen[0].starts_with("GET /lotwuser/lotwreport.adi?login=N0CALL"), "{}", seen[0]);
        assert!(seen[0].contains("qso_qsl=yes") && seen[0].contains("qso_qsldetail=yes"));

        let (transport, server) =
            fake(&["<A HREF=\"../downloadedfiles/a1.adi\">ADI</A>", "<EOH> <CALL:5>N0BBB<EOR>"]);
        let eqsl = ConfirmAccount::Eqsl { user: "N0CALL".into(), password: "p".into() };
        assert!(fetch(eqsl, 0, &transport).unwrap().contains("N0BBB"));
        assert!(server.join().unwrap()[1].starts_with("GET /downloadedfiles/a1.adi "));

        let (transport, server) = fake(&["RESULT=OK&COUNT=1&ADIF=&lt;call:5&gt;N0CCC&lt;eor&gt;"]);
        let qrz = ConfirmAccount::Qrz { key: "k".into() };
        assert_eq!(fetch(qrz, 0, &transport).unwrap(), "<call:5>N0CCC<eor>");
        assert!(server.join().unwrap()[0].contains("ACTION=FETCH"));

        let (transport, server) = fake(&["<html>Username/password incorrect</html>"]);
        let wrong = ConfirmAccount::Lotw { user: "N0CALL".into(), password: "hunter2".into() };
        assert!(!fetch(wrong, 0, &transport).unwrap_err().contains("hunter2"));
        server.join().unwrap();
    }
}
