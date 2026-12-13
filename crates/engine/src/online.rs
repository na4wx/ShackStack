//! Everything that reaches beyond this machine: callsign information, contest
//! and QSL files, the DX cluster, rotator, GPS, solar data, log uploads,
//! reception reporting and MQTT. Each is off until the operator asks for it.
//! Network work runs on its own thread and reports back through a channel, so
//! a slow server never holds up receive or STOP TX.

use crate::Station;
use shackstack_domain::geo;
use shackstack_domain::module::{Field, Output};
use shackstack_domain::protocol::{
    Award, CallInfo, ClusterSpot, Contact, Reply, StationError, UploadAccount,
};
use shackstack_services::http::{Request, Response, Secret, Transport};
use shackstack_services::queue::UploadQueue;
use shackstack_services::{
    activation, cabrillo, cluster, cty, gps, logs, mqtt, pskreporter, qsl, rotator, solar, wspr,
};
use std::collections::VecDeque;
use std::io::Write;
use std::net::{SocketAddr, ToSocketAddrs};
use std::process::{Command as Process, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

const MAX_SPOTS: usize = 200;
const REPORT_EVERY_S: f64 = 300.0;
const MQTT_EVERY_S: f64 = 5.0;
const ACTIVATION: &str = "station.activation";
const REPORTING: &str = "station.reporting";

/// HTTPS through the `curl` that ships with the operating system. The request
/// goes on its standard input, so passwords never appear in the process list.
pub(crate) struct Curl {
    pub protocols: &'static str,
}

impl Default for Curl {
    fn default() -> Self {
        Self { protocols: "=https" }
    }
}

fn quoted(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\r', "\\r")
}

impl Transport for Curl {
    fn send(&self, request: &Request) -> shackstack_services::Result<Response> {
        use shackstack_services::Error;
        let mut config = format!("url = \"{}\"\nrequest = \"{}\"\n", quoted(&request.url), request.method);
        for (name, value) in &request.headers {
            config.push_str(&format!("header = \"{}\"\n", quoted(&format!("{name}: {value}"))));
        }
        if !request.body.is_empty() {
            let body = String::from_utf8_lossy(&request.body);
            config.push_str(&format!("data-raw = \"{}\"\n", quoted(&body)));
        }
        let mut child = Process::new("curl")
            .args(["-q", "--silent", "--max-time", "45", "--max-filesize", "33554432"])
            .args(["--proto", self.protocols, "--write-out", "\n%{http_code}", "--config", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| Error::Io("The system's curl program could not be started.".into()))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(config.as_bytes())?;
        }
        let out = child.wait_with_output()?;
        if !out.status.success() {
            return Err(Error::Io("The server could not be reached.".into()));
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let (body, status) = text.rsplit_once('\n').ok_or_else(|| Error::Protocol("No reply.".into()))?;
        Ok(Response { status: status.trim().parse().unwrap_or(0), body: body.to_string() })
    }
}

pub(crate) enum Done {
    Notice(String),
    Solar(Vec<Field>),
    Grid(String),
    Spot(ClusterSpot),
    ClusterClosed(String),
    Queue(Box<UploadQueue>),
    Sdr(Result<crate::sdr::Handle, StationError>),
    Mail(crate::mail::MailResult),
    Confirmations(Result<(&'static str, String), String>),
}

pub(crate) struct Online {
    results: Receiver<Done>,
    report: Sender<Done>,
    pub spots: VecDeque<ClusterSpot>,
    /// Dropping the sender ends the cluster thread.
    cluster: Option<(Sender<()>, String)>,
    pub solar: Vec<Field>,
    psk_reporter: bool,
    wsprnet: bool,
    heard: Vec<pskreporter::Heard>,
    wspr_spots: Vec<Request>,
    last_report: f64,
    sequence: u32,
    mqtt: Option<Sender<Vec<(String, String)>>>,
    last_mqtt: f64,
    uploading: bool,
}

impl Default for Online {
    fn default() -> Self {
        let (report, results) = channel();
        Self {
            results,
            report,
            spots: VecDeque::new(),
            cluster: None,
            solar: Vec::new(),
            psk_reporter: false,
            wsprnet: false,
            heard: Vec::new(),
            wspr_spots: Vec::new(),
            last_report: 0.0,
            sequence: 0,
            mqtt: None,
            last_mqtt: 0.0,
            uploading: false,
        }
    }
}

fn fail(message: impl ToString) -> StationError {
    StationError::new("service", message.to_string())
}

fn resolve(address: &str) -> Result<SocketAddr, StationError> {
    address
        .trim()
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
        .ok_or_else(|| fail("Give the address as host:port."))
}

pub(crate) fn unix(start_utc: &str) -> i64 {
    let text = start_utc.trim_end_matches('Z');
    ["%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M"]
        .iter()
        .find_map(|f| chrono::NaiveDateTime::parse_from_str(text, f).ok())
        .map_or(0, |t| t.and_utc().timestamp())
}

fn cabrillo_mode(mode: &str) -> &'static str {
    match mode {
        "CW" => "CW",
        "USB" | "LSB" | "AM" => "PH",
        "FM" => "FM",
        "RTTY" => "RY",
        _ => "DG",
    }
}

/// A reference for the operator to file their own contacts under.
fn programme(name: &str) -> Option<activation::Programme> {
    match name {
        "pota" => Some(activation::Programme::Pota),
        "sota" => Some(activation::Programme::Sota),
        _ => None,
    }
}

impl Station {
    pub(crate) fn restore_online(&mut self) -> Result<(), StationError> {
        if let Some(text) = self.kv().load_draft(REPORTING)? {
            let on: (bool, bool) = serde_json::from_str(&text).unwrap_or_default();
            (self.online.psk_reporter, self.online.wsprnet) = on;
        }
        Ok(())
    }

    /// The log's own award estimates, plus entities worked out from callsigns.
    pub(crate) fn awards(&self, practice: bool) -> Result<Reply, StationError> {
        let mut awards = self.log(practice).awards()?;
        let file = cty::CountryFile::bundled();
        let entities: std::collections::BTreeSet<String> = self
            .contacts(practice)?
            .iter()
            .filter_map(|c| file.lookup(&c.contact.call, cty::List::Dxcc).map(|l| l.entity))
            .collect();
        awards.push(Award {
            name: "DXCC entities from callsigns".into(),
            worked: entities.len() as u32,
            confirmed: 0,
            target: 100,
            detail: "Estimated from callsign prefixes with the country file; portable and special calls can be wrong.".into(),
        });
        Ok(Reply::Awards(awards))
    }

    pub(crate) fn lookup(&self, call: &str, practice: bool) -> Result<Reply, StationError> {
        let call = call.trim().to_ascii_uppercase();
        let place = cty::CountryFile::bundled().lookup(&call, cty::List::Dxcc);
        let mine = geo::grid_center(&self.profile.grid);
        let route =
            mine.zip(place.as_ref()).map(|(from, p)| geo::distance_bearing(from, (p.latitude, p.longitude)));
        let worked = self.log(practice).list(&call)?.iter().filter(|c| c.contact.call == call).count();
        Ok(Reply::Lookup(CallInfo {
            entity: place.as_ref().map(|p| p.entity.clone()),
            continent: place.as_ref().map(|p| p.continent.clone()),
            cq_zone: place.as_ref().map(|p| p.cq_zone),
            itu_zone: place.as_ref().map(|p| p.itu_zone),
            distance_km: route.map(|r| r.0),
            bearing_deg: route.map(|r| r.1),
            worked_before: worked as u32,
            call,
        }))
    }

    pub(crate) fn contacts(&self, practice: bool) -> Result<Vec<Contact>, StationError> {
        let mut all = self.log(practice).list("")?;
        all.sort_by(|a, b| a.contact.start_utc.cmp(&b.contact.start_utc));
        Ok(all)
    }

    pub(crate) fn write_export(&self, name: &str, text: String) -> Result<Reply, StationError> {
        std::fs::create_dir_all(&self.export_dir).map_err(fail)?;
        let path = self.export_dir.join(name);
        std::fs::write(&path, &text).map_err(fail)?;
        Ok(Reply::Export { path: path.display().to_string(), text })
    }

    /// `my_exchange` is what was sent, fields separated by spaces; `#` is the
    /// serial number. What was received comes from each contact's imported
    /// `SRX_STRING`, or else from its notes.
    pub(crate) fn export_cabrillo(
        &self,
        contest: &str,
        since: &str,
        my_exchange: &str,
        tags: Vec<(String, String)>,
        practice: bool,
    ) -> Result<Reply, StationError> {
        let contest = cabrillo::find(contest).ok_or_else(|| fail("Unknown contest."))?;
        let with_rst = |fields: &[cabrillo::Field], rst: &str, rest: &str| {
            let mut out: Vec<String> = Vec::new();
            if fields.first() == Some(&cabrillo::Field::Rst) {
                out.push(rst.to_string());
            }
            out.extend(rest.split_whitespace().map(str::to_ascii_uppercase));
            out
        };
        let from = unix(since);
        let qsos: Vec<cabrillo::Qso> = self
            .contacts(practice)?
            .iter()
            .map(|c| (c, unix(&c.contact.start_utc)))
            .filter(|(_, at)| *at >= from)
            .enumerate()
            .map(|(i, (c, at))| {
                let received = c.extra.get("SRX_STRING").unwrap_or(&c.contact.notes);
                // A contact logged during a contest recorded what it was sent.
                let numbered = my_exchange.replace('#', &(i + 1).to_string());
                let sent = c.extra.get("STX_STRING").unwrap_or(&numbered);
                cabrillo::Qso {
                    frequency_hz: c.contact.freq_hz,
                    mode: cabrillo_mode(&c.contact.mode).into(),
                    at,
                    sent: with_rst(contest.sent, &c.contact.rst_sent, sent),
                    call: c.contact.call.clone(),
                    received: with_rst(contest.received, &c.contact.rst_rcvd, received),
                }
            })
            .collect();
        let header = cabrillo::Header { callsign: self.profile.callsign.clone(), tags };
        let text = cabrillo::export(contest, &header, &qsos).map_err(fail)?;
        self.write_export(&format!("{}-{}.log", self.profile.callsign.replace('/', "-"), contest.id), text)
    }

    pub(crate) fn export_qsl(&self, id: i64, message: &str, practice: bool) -> Result<Reply, StationError> {
        let all = self.contacts(practice)?;
        let c = all.iter().find(|c| c.id == id).ok_or_else(|| fail("That contact is no longer logged."))?;
        let card = self.qsl_card(c, message);
        let name = format!("qsl-{}-{id}.svg", c.contact.call.replace('/', "-"));
        self.write_export(&name, qsl::svg(&card))
    }

    /// The park or summit being activated; an empty programme ends it.
    pub(crate) fn set_activation(&mut self, name: &str, reference: &str) -> Result<(), StationError> {
        let value = match programme(name) {
            None => String::new(),
            Some(p) => {
                let reference = activation::reference(p, reference)
                    .ok_or_else(|| fail("That is not a valid reference."))?;
                format!("{name} {reference}")
            }
        };
        self.kv().save_draft(ACTIVATION, &value)
    }

    fn activation(&self) -> Result<Option<(activation::Programme, String)>, StationError> {
        let text = self.kv().load_draft(ACTIVATION)?.unwrap_or_default();
        Ok(text.split_once(' ').and_then(|(p, r)| Some((programme(p)?, r.to_string()))))
    }

    /// ADIF fields every contact logged during an activation carries.
    pub(crate) fn activation_fields(&self) -> Result<Vec<(String, String)>, StationError> {
        Ok(self.activation()?.map_or_else(Vec::new, |(p, r)| {
            activation::adif_fields(p, &r).into_iter().map(|(k, v)| (k.to_string(), v)).collect()
        }))
    }

    pub(crate) fn activation_status(&self, practice: bool) -> Result<Reply, StationError> {
        let Some((p, reference)) = self.activation()? else { return Ok(Reply::Text(String::new())) };
        let contacts: Vec<activation::Contact> = self
            .contacts(practice)?
            .iter()
            .filter(|c| {
                c.extra.get("MY_SIG_INFO").is_some_and(|v| *v == reference)
                    || c.extra.get("MY_SOTA_REF").is_some_and(|v| *v == reference)
            })
            .map(|c| activation::Contact {
                call: c.contact.call.clone(),
                band: c.contact.band.clone(),
                mode: c.contact.mode.clone(),
                at: unix(&c.contact.start_utc),
                via_repeater: false,
            })
            .collect();
        let now = self.utc() as i64;
        let mut summary = activation::progress(p, &contacts, now).summary;
        if p == activation::Programme::Sota && activation::sota_points_already(&contacts, now).is_some() {
            summary.push_str(" Points for this summit were already claimed this year.");
        }
        Ok(Reply::Text(format!("{reference}: {summary}")))
    }

    pub(crate) fn connect_cluster(&mut self, address: &str) -> Result<(), StationError> {
        self.online.cluster = None;
        let target = resolve(address)?;
        let mut client = cluster::Client::connect(target, &self.profile.callsign, Duration::from_millis(500))
            .map_err(fail)?;
        let (stop, stopped) = channel::<()>();
        let report = self.online.report.clone();
        std::thread::spawn(move || loop {
            if matches!(stopped.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected)) {
                return;
            }
            match client.next() {
                Ok(Some(cluster::Event::Spot(s))) => {
                    let spot = ClusterSpot {
                        spotter: s.spotter,
                        call: s.call,
                        frequency_hz: s.frequency_hz,
                        comment: s.comment,
                        time_utc: s.time_utc,
                    };
                    let _ = report.send(Done::Spot(spot));
                }
                Ok(_) => {}
                Err(e) => {
                    let _ = report.send(Done::ClusterClosed(e.to_string()));
                    return;
                }
            }
        });
        self.online.cluster = Some((stop, address.trim().to_string()));
        Ok(())
    }

    pub(crate) fn disconnect_cluster(&mut self) {
        self.online.cluster = None;
    }

    pub(crate) fn spots(&self) -> Reply {
        Reply::Spots {
            connected: self.online.cluster.as_ref().map(|c| c.1.clone()),
            spots: self.online.spots.iter().cloned().collect(),
        }
    }

    /// Runs `work` on its own thread and shows what it returns.
    pub(crate) fn background(&self, work: impl FnOnce() -> Done + Send + 'static) {
        let report = self.online.report.clone();
        std::thread::spawn(move || {
            let _ = report.send(work());
        });
    }

    pub(crate) fn background_sdr(
        &self,
        connect: impl FnOnce() -> Result<crate::sdr::Handle, StationError> + Send + 'static,
    ) {
        self.background(move || Done::Sdr(connect()));
    }

    pub(crate) fn background_mail(&self, session: impl FnOnce() -> crate::mail::MailResult + Send + 'static) {
        self.background(move || Done::Mail(session()));
    }

    /// Points or (with no bearing) stops the rotator behind the operator's own
    /// `rotctld`.
    pub(crate) fn rotator(&mut self, address: &str, bearing: Option<(f64, f64)>) -> Result<(), StationError> {
        let target = resolve(address)?;
        // A common 450-degree azimuth, 180-degree elevation rotator at most.
        let limits = rotator::Limits {
            azimuth_min: 0.0,
            azimuth_max: 450.0,
            elevation_min: 0.0,
            elevation_max: 180.0,
        };
        self.background(move || {
            let result = rotator::Rotator::connect(target, limits).and_then(|mut r| match bearing {
                Some((az, el)) => {
                    r.move_to(az, el).map(|(az, el)| format!("Rotator sent to {az:.0}°, {el:.0}°."))
                }
                None => r.stop().map(|()| "Rotator stopped.".to_string()),
            });
            Done::Notice(result.unwrap_or_else(|e| format!("Rotator: {e}")))
        });
        Ok(())
    }

    /// Takes the station's grid from the operator's `gpsd`.
    pub(crate) fn gps_grid(&mut self, address: &str) -> Result<(), StationError> {
        let target = resolve(address)?;
        self.background(move || {
            let found = gps::Gpsd::connect(target, Duration::from_millis(500)).and_then(|mut g| {
                for _ in 0..20 {
                    if let Some((lat, lon)) = g.next_fix()?.and_then(|f| f.position) {
                        return Ok(gps::grid(lat, lon));
                    }
                }
                Ok(None)
            });
            match found {
                Ok(Some(grid)) => Done::Grid(grid),
                Ok(None) => Done::Notice("GPS: no position fix yet.".into()),
                Err(e) => Done::Notice(format!("GPS: {e}")),
            }
        });
        Ok(())
    }

    pub(crate) fn fetch_solar(&mut self) {
        self.background(|| {
            let curl = Curl::default();
            let get = |url: &str| curl.send(&Request::get(url, &[])).ok().filter(|r| r.status == 200);
            let latest = |url: &str, parse: fn(&str) -> shackstack_services::Result<Vec<solar::Reading>>| {
                get(url).and_then(|r| parse(&r.body).ok()).and_then(|v| v.into_iter().max_by_key(|r| r.at))
            };
            let when = |at: i64| {
                chrono::DateTime::from_timestamp(at, 0)
                    .map_or_else(String::new, |t| t.format("%m-%d %H:%MZ").to_string())
            };
            let mut fields = Vec::new();
            let mut add = |label: &str, value: String| fields.push(Field { label: label.into(), value });
            if let Some(r) = latest(solar::KP_URL, solar::kp) {
                add("Planetary K index", format!("{:.1} at {}", r.value, when(r.at)));
            }
            if let Some(r) = latest(solar::FLUX_URL, solar::flux) {
                add("10.7 cm solar flux", format!("{:.0} at {}", r.value, when(r.at)));
            }
            if let Some(r) = latest(solar::XRAY_URL, solar::xray) {
                add("X-ray flux", format!("{} at {}", solar::flare_class(r.value), when(r.at)));
            }
            if fields.is_empty() {
                return Done::Notice("Solar data could not be fetched.".into());
            }
            fields.push(Field { label: "Source".into(), value: solar::ATTRIBUTION.into() });
            Done::Solar(fields)
        });
    }

    fn queue_path(&self) -> std::path::PathBuf {
        self.data_dir.join("upload-queue.json")
    }

    /// Sends live-log contacts from `since` that this service has not had yet.
    /// Credentials are used for this run only and never stored.
    pub(crate) fn upload_log(&mut self, account: UploadAccount, since: &str) -> Result<(), StationError> {
        if self.online.uploading {
            return Err(fail("An upload is already running."));
        }
        let account = match account {
            UploadAccount::Eqsl { user, password } => {
                logs::Account::Eqsl { user, password: Secret(password) }
            }
            UploadAccount::Qrz { key } => logs::Account::Qrz { key: Secret(key) },
            UploadAccount::Clublog { email, password, api_key } => logs::Account::ClubLog {
                email,
                password: Secret(password),
                call: self.profile.callsign.clone(),
                api_key: Secret(api_key),
            },
        };
        let provider = account.provider();
        let mut queue: UploadQueue = std::fs::read_to_string(self.queue_path())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        queue.recover();
        queue.set_enabled(provider, true);
        let from = unix(since);
        let mut keys = Vec::new();
        for c in self.contacts(false)?.iter().filter(|c| unix(&c.contact.start_utc) >= from) {
            let key = logs::contact_key(
                &self.profile.callsign,
                &c.contact.call,
                unix(&c.contact.start_utc),
                &c.contact.band,
                &c.contact.mode,
            );
            queue.push(provider, &key, &shackstack_storage::adif_record(c));
            queue.retry_held(provider, &key);
            keys.push(key);
        }
        self.online.uploading = true;
        let report = self.online.report.clone();
        let path = self.queue_path();
        std::thread::spawn(move || {
            use shackstack_services::queue::State;
            let curl = Curl::default();
            let mut failures = 0;
            loop {
                let now = chrono::Utc::now().timestamp() as u64;
                let pending = queue
                    .items()
                    .iter()
                    .any(|i| i.provider == provider && i.state == State::Pending && i.not_before <= now);
                if !pending || failures >= 3 {
                    break;
                }
                if let Some(key) = logs::upload(&mut queue, &account, &curl, now) {
                    let done = queue.items().iter().any(|i| i.key == key && i.state == State::Done);
                    failures = if done { 0 } else { failures + 1 };
                    let _ = std::fs::write(&path, serde_json::to_string(&queue).unwrap_or_default());
                }
                std::thread::sleep(Duration::from_secs(provider.min_interval_s()));
            }
            let count = |f: &dyn Fn(&State) -> bool| {
                queue
                    .items()
                    .iter()
                    .filter(|i| i.provider == provider && keys.contains(&i.key) && f(&i.state))
                    .count()
            };
            let (sent, held, left) = (
                count(&|s| *s == State::Done),
                count(&|s| matches!(s, State::Held(_))),
                count(&|s| *s == State::Pending),
            );
            let why = queue.items().iter().find_map(|i| match &i.state {
                State::Held(why) if i.provider == provider => Some(format!(" ({why})")),
                _ => None,
            });
            let _ = report.send(Done::Notice(format!(
                "Upload: {sent} of {} confirmed sent, {held} refused{}, {left} waiting.",
                keys.len(),
                why.unwrap_or_default(),
            )));
            let _ = report.send(Done::Queue(Box::new(queue)));
        });
        Ok(())
    }

    pub(crate) fn set_reporting(&mut self, psk_reporter: bool, wsprnet: bool) -> Result<(), StationError> {
        if (psk_reporter || wsprnet) && (self.profile.callsign.is_empty() || self.profile.grid.is_empty()) {
            return Err(fail("Reporting needs your callsign and grid."));
        }
        (self.online.psk_reporter, self.online.wsprnet) = (psk_reporter, wsprnet);
        if !psk_reporter {
            self.online.heard.clear();
        }
        if !wsprnet {
            self.online.wspr_spots.clear();
        }
        let text = serde_json::to_string(&(psk_reporter, wsprnet)).map_err(fail)?;
        self.kv().save_draft(REPORTING, &text)
    }

    pub(crate) fn reporting(&self) -> Reply {
        Reply::Reporting { psk_reporter: self.online.psk_reporter, wsprnet: self.online.wsprnet }
    }

    /// Queues a decode for reporting. Only what a live receiver heard counts.
    pub(crate) fn note_heard(&mut self, output: &Output) {
        let Output::Decode { message, caller, snr_db, freq_hz, dt_s, .. } = output else { return };
        let Some(source) = self.source.as_ref().filter(|s| s.info.live) else { return };
        let (Some(dial), Some(snr)) = (source.info.dial_hz, *snr_db) else { return };
        let mode = self.active.as_ref().map_or("", |a| a.id.rsplit('.').next().unwrap_or(""));
        let at = self.utc() as i64;
        let frequency_hz = dial + freq_hz.max(0.0) as u64;
        let grid_like = |w: &str| {
            w.len() == 4
                && w != "RR73"
                && w[..2].bytes().all(|b| (b'A'..=b'R').contains(&b))
                && w[2..].bytes().all(|b| b.is_ascii_digit())
        };
        if self.online.wsprnet && mode == "wspr" {
            // "CALL GRID POWER", possibly after the decoder's own columns.
            let words: Vec<&str> = message.split_whitespace().collect();
            let found = words.windows(3).find(|w| grid_like(w[1]) && w[2].parse::<i32>().is_ok());
            if let Some(w) = found {
                let station = wspr::Station {
                    call: self.profile.callsign.clone(),
                    grid: self.profile.grid.clone(),
                    dial_hz: dial,
                    power_dbm: 0,
                    tx_percent: 0,
                };
                let spot = wspr::Spot {
                    at,
                    snr_db: snr.round() as i32,
                    dt_s: *dt_s,
                    drift: 0,
                    frequency_hz,
                    call: w[0].into(),
                    grid: w[1].into(),
                    power_dbm: w[2].parse().unwrap_or(0),
                };
                if let Some(request) =
                    wspr::spot(&station, &spot).filter(|_| self.online.wspr_spots.len() < 200)
                {
                    self.online.wspr_spots.push(request);
                }
            }
        } else if self.online.psk_reporter && matches!(mode, "ft8" | "ft4") {
            let Some(call) = caller.clone() else { return };
            let grid = message.split_whitespace().last().filter(|w| grid_like(w)).unwrap_or("").to_string();
            if self.online.heard.len() < 200 && !self.online.heard.iter().any(|h| h.call == call) {
                self.online.heard.push(pskreporter::Heard {
                    call,
                    frequency_hz,
                    snr_db: snr.round().clamp(-128.0, 127.0) as i8,
                    mode: mode.to_ascii_uppercase(),
                    grid,
                    at: at as u32,
                });
            }
        }
    }

    fn send_reports(&mut self) {
        let now = (self.clock)();
        if now - self.online.last_report < REPORT_EVERY_S
            || (self.online.heard.is_empty() && self.online.wspr_spots.is_empty())
        {
            return;
        }
        self.online.last_report = now;
        let heard = std::mem::take(&mut self.online.heard);
        if !heard.is_empty() {
            let receiver = pskreporter::Receiver {
                call: self.profile.callsign.clone(),
                grid: self.profile.grid.clone(),
                software: concat!("ShackStack ", env!("CARGO_PKG_VERSION")).into(),
                antenna: String::new(),
                rig: self.profile.rig_model.clone(),
            };
            // A fixed random-looking session id for this run.
            let session = std::process::id().wrapping_mul(0x9E37_79B9);
            let built =
                pskreporter::datagrams(&receiver, &heard, now as u32, &mut self.online.sequence, session);
            self.background(move || {
                let sent = built.and_then(|datagrams| {
                    let address = (pskreporter::HOST, pskreporter::PORT)
                        .to_socket_addrs()?
                        .next()
                        .ok_or_else(|| shackstack_services::Error::Io("Unknown host.".into()))?;
                    datagrams.iter().try_for_each(|d| pskreporter::send(address, d))
                });
                Done::Notice(match sent {
                    Ok(()) => format!("Sent {} stations to PSK Reporter.", heard.len()),
                    Err(e) => format!("PSK Reporter: {e}"),
                })
            });
        }
        let spots = std::mem::take(&mut self.online.wspr_spots);
        if !spots.is_empty() {
            self.background(move || {
                let curl = Curl { protocols: "=http" };
                let total = spots.len();
                let sent =
                    spots.iter().filter(|r| curl.send(r).is_ok_and(|reply| reply.status == 200)).count();
                Done::Notice(format!("Sent {sent} of {total} spots to WSPRnet."))
            });
        }
    }

    /// Publishes station state to the operator's MQTT broker; `None` stops.
    pub(crate) fn set_mqtt(
        &mut self,
        address: Option<&str>,
        user: &str,
        password: &str,
    ) -> Result<(), StationError> {
        self.online.mqtt = None;
        let Some(address) = address.filter(|a| !a.trim().is_empty()) else { return Ok(()) };
        let target = resolve(address)?;
        let options = mqtt::Options {
            client_id: "shackstack".into(),
            user: (!user.is_empty()).then(|| (user.to_string(), Secret(password.to_string()))),
            keep_alive_s: 60,
            availability_topic: Some("shackstack/status".into()),
        };
        let mut publisher = mqtt::Publisher::connect(target, &options).map_err(fail)?;
        let (send, receive) = channel::<Vec<(String, String)>>();
        let report = self.online.report.clone();
        std::thread::spawn(move || {
            for values in receive {
                for (topic, value) in values {
                    if let Err(e) = publisher.publish(&topic, value.as_bytes(), true) {
                        let _ = report.send(Done::Notice(format!("MQTT: {e}")));
                        return;
                    }
                }
            }
            let _ = publisher.close();
        });
        self.online.mqtt = Some(send);
        Ok(())
    }

    fn publish_state(&mut self) {
        let now = (self.clock)();
        if self.online.mqtt.is_none() || now - self.online.last_mqtt < MQTT_EVERY_S {
            return;
        }
        self.online.last_mqtt = now;
        let dial = self.rig.as_ref().and_then(|r| r.status.dial_hz);
        let values = vec![
            ("shackstack/frequency_hz".to_string(), dial.map_or_else(|| "unknown".into(), |d| d.to_string())),
            ("shackstack/mode".to_string(), self.active.as_ref().map_or_else(String::new, |a| a.id.clone())),
            ("shackstack/tx".to_string(), format!("{:?}", self.tx.state()).to_lowercase()),
            ("shackstack/alert".to_string(), self.alerts.back().cloned().unwrap_or_default()),
        ];
        if self.online.mqtt.as_ref().is_some_and(|s| s.send(values).is_err()) {
            self.online.mqtt = None;
        }
    }

    pub(crate) fn poll_online(&mut self) {
        while let Ok(done) = self.online.results.try_recv() {
            match done {
                Done::Notice(text) => self.notice = Some(text),
                Done::Sdr(Ok(handle)) => {
                    if let Err(e) = self.attach_sdr(handle, false) {
                        self.notice = Some(e.message);
                    }
                }
                Done::Sdr(Err(e)) => self.notice = Some(format!("SDR: {}", e.message)),
                Done::Mail(result) => self.winlink_finished(result),
                Done::Solar(fields) => self.online.solar = fields,
                Done::Grid(grid) => {
                    self.notice = Some(format!("Grid set from GPS: {grid}."));
                    self.profile_mut().grid = grid;
                }
                Done::Confirmations(result) => self.confirmations_fetched(result),
                Done::Spot(spot) => {
                    self.note_spot(&spot);
                    self.online.spots.push_back(spot);
                    if self.online.spots.len() > MAX_SPOTS {
                        self.online.spots.pop_front();
                    }
                }
                Done::ClusterClosed(why) => {
                    self.online.cluster = None;
                    self.notice = Some(format!("DX cluster closed: {why}"));
                }
                Done::Queue(queue) => {
                    self.online.uploading = false;
                    let _ =
                        std::fs::write(self.queue_path(), serde_json::to_string(&queue).unwrap_or_default());
                }
            }
        }
        self.send_reports();
        self.publish_state();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn curl_sends_the_form_without_putting_it_on_the_command_line() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut seen = Vec::new();
            let mut chunk = [0; 1024];
            while !seen.windows(8).any(|w| w == b"p=a+b%22") {
                let n = stream.read(&mut chunk).unwrap();
                assert!(n > 0, "request ended early");
                seen.extend_from_slice(&chunk[..n]);
            }
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok").unwrap();
            String::from_utf8(seen).unwrap()
        });
        let request = Request::post_form(&format!("http://{address}/u"), &[("p", "a b\"")]);
        let reply = Curl { protocols: "=http" }.send(&request).unwrap();
        assert_eq!((reply.status, reply.body.as_str()), (200, "ok"));
        assert!(thread.join().unwrap().starts_with("POST /u HTTP/1.1\r\n"));
    }
}
