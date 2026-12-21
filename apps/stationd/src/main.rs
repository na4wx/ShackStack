//! Headless station service.
//!
//! shackstack-stationd [--listen ADDR:PORT] [--web DIR] [--allow-radio-transmit]
//! shackstack-stationd add-token NAME viewer|operator|admin
//!
//! Without tokens it is a loopback-only development bridge. Traffic is plain
//! HTTP: for another machine, tunnel it (VPN or SSH); see docs/remote.md.

mod access;

use access::{Gate, Role};
use axum::{
    body::Bytes,
    extract::{Query, Request, State},
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use shackstack_domain::module::ModeProvider;
use shackstack_domain::protocol::{Command, Reply, StationError};
use shackstack_engine::remote_audio::{with_remote, RemoteAudio};
use shackstack_engine::{Registry, Station, StopHandle};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DEFAULT_LISTEN: &str = "127.0.0.1:14747";
/// Three seconds of 96 kHz audio.
const MAX_MIC_BYTES: usize = 3 * 96_000 * 2;

pub(crate) struct App {
    station: Mutex<Station>,
    /// STOP's way round the station lock.
    stop: StopHandle,
    /// The connecting computer's headset and microphone.
    audio: RemoteAudio,
    gate: Mutex<Gate>,
    /// Host header values accepted, to block DNS rebinding.
    hosts: Vec<String>,
    audit: PathBuf,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn now() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

fn failure(e: StationError) -> Response {
    let status = match e.code.as_str() {
        "unauthorized" => StatusCode::UNAUTHORIZED,
        "forbidden" => StatusCode::FORBIDDEN,
        "lease_held" | "lease_required" | "replayed" => StatusCode::CONFLICT,
        _ => StatusCode::UNPROCESSABLE_ENTITY,
    };
    (status, Json(e)).into_response()
}

/// Host check, plus a custom header that forces a CORS preflight (never granted).
async fn guard(State(app): State<Arc<App>>, req: Request, next: Next) -> Response {
    let host = req.headers().get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    if !app.hosts.iter().any(|h| h == host) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let api = req.uri().path().starts_with("/api/") && req.uri().path() != "/api/health";
    if api && !req.headers().contains_key("x-shackstack-client") {
        return StatusCode::FORBIDDEN.into_response();
    }
    next.run(req).await
}

fn caller(app: &App, headers: &HeaderMap) -> Result<(String, Role), StationError> {
    let bearer = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    let who = lock(&app.gate).identify(bearer)?;
    lock(&app.gate).heartbeat(&who.0, now());
    Ok(who)
}

async fn command(State(app): State<Arc<App>>, headers: HeaderMap, Json(cmd): Json<Command>) -> Response {
    let (who, role) = match caller(&app, &headers) {
        Ok(c) => c,
        Err(e) => return failure(e),
    };
    let id = headers.get("x-shackstack-request-id").and_then(|v| v.to_str().ok());
    if let Err(e) = lock(&app.gate).authorise(&who, role, &cmd, id, now()) {
        access::audit(&app.audit, &who, &cmd, &e.code, now());
        return failure(e);
    }
    let logged = cmd.clone();
    if matches!(logged, Command::StopTx) {
        app.stop.stop();
    }
    let result = engine(&app, cmd).await;
    let outcome = result.as_ref().map_or_else(|e| e.code.clone(), |_| "ok".into());
    access::audit(&app.audit, &who, &logged, &outcome, now());
    match result {
        Ok(reply) => Json(reply).into_response(),
        Err(e) => failure(e),
    }
}

/// Runs a command off the request workers, so that one waiting for the station
/// never delays a STOP behind it.
async fn engine(app: &Arc<App>, cmd: Command) -> Result<Reply, StationError> {
    let app = app.clone();
    tokio::task::spawn_blocking(move || lock(&app.station).handle(cmd))
        .await
        .unwrap_or_else(|_| Err(StationError::new("internal", "The command failed.")))
}

async fn spectrum(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, u32>>,
) -> Response {
    if let Err(e) = caller(&app, &headers) {
        return failure(e);
    }
    let from = q.get("from").copied().unwrap_or(0);
    let station = app.clone();
    let frame = tokio::task::spawn_blocking(move || lock(&station.station).spectrum_frame(from)).await;
    Bytes::from(frame.unwrap_or_default()).into_response()
}

/// Received audio for the connecting computer's headset: `from` is the number of the next
/// sample it wants. The reply is `rate: u32`, `count: u32`, `first: u64` (little endian)
/// and `count` samples as 16-bit integers.
async fn audio(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, u64>>,
) -> Response {
    if let Err(e) = caller(&app, &headers) {
        return failure(e);
    }
    let (rate, first, samples) = app.audio.heard(q.get("from").copied().unwrap_or(0));
    let mut body = Vec::with_capacity(16 + samples.len() * 2);
    body.extend(rate.to_le_bytes());
    body.extend((samples.len() as u32).to_le_bytes());
    body.extend(first.to_le_bytes());
    body.extend(samples.iter().flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
    Bytes::from(body).into_response()
}

/// Microphone audio from the connecting computer: 16-bit little-endian mono, at the
/// rate in `?rate=`. Only the holder of transmit control may send it, and it is
/// dropped unless a talk has the microphone open.
async fn mic(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, u32>>,
    body: Bytes,
) -> Response {
    let (who, role) = match caller(&app, &headers) {
        Ok(c) => c,
        Err(e) => return failure(e),
    };
    if role < Role::Admin || lock(&app.gate).lease_holder(now()) != Some(who.as_str()) {
        return failure(StationError::new("lease_required", "Take transmit control first."));
    }
    let rate = q.get("rate").copied().unwrap_or(0);
    if !(8000..=96_000).contains(&rate) || body.len() > MAX_MIC_BYTES {
        return failure(StationError::new("mic", "The microphone audio is not in the expected form."));
    }
    let samples: Vec<f32> =
        body.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect();
    Json(app.audio.push_mic(rate, &samples)).into_response()
}

async fn lease(State(app): State<Arc<App>>, headers: HeaderMap, Json(want): Json<bool>) -> Response {
    let (who, role) = match caller(&app, &headers) {
        Ok(c) => c,
        Err(e) => return failure(e),
    };
    // The gate is let go before the station is touched: STOP needs the gate.
    let (stop, holder) = {
        let mut gate = lock(&app.gate);
        let stop = if want {
            let previous = gate.lease_holder(now()).map(String::from);
            if let Err(e) = gate.acquire(&who, role, now()) {
                return failure(e);
            }
            // A takeover starts from disarmed.
            previous.is_some_and(|p| p != who)
        } else {
            gate.release(&who);
            true
        };
        (stop, gate.lease_holder(now()).map(String::from))
    };
    if stop {
        app.stop.stop();
        let _ = engine(&app, Command::StopTx).await;
    }
    Json(holder).into_response()
}

async fn health() -> &'static str {
    "ok"
}

fn router(app: Arc<App>, web: Option<PathBuf>) -> Router {
    let mut router = Router::new()
        .route("/api/health", get(health))
        .route("/api/command", post(command))
        .route("/api/spectrum", get(spectrum))
        .route("/api/audio", get(audio))
        .route("/api/mic", post(mic))
        .route("/api/lease", post(lease));
    if let Some(dir) = web {
        router = router.fallback_service(tower_http::services::ServeDir::new(dir));
    }
    router.layer(middleware::from_fn_with_state(app.clone(), guard)).with_state(app)
}

fn add_token(path: &std::path::Path, name: &str, role: &str) -> Result<(), String> {
    let role: Role = serde_json::from_value(role.into()).map_err(|_| "role is viewer, operator or admin")?;
    let mut tokens = access::load_tokens(path)?;
    tokens.retain(|t| t.name != name);
    let secret = access::new_secret()?;
    tokens.push(access::Token { name: name.into(), role, sha256: access::hash(&secret) });
    let text = serde_json::to_string_pretty(&tokens).map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, text).map_err(|e| e.to_string())?;
    println!("Token for {name} (shown once; remove it from {} to revoke):\n{secret}", path.display());
    Ok(())
}

/// Built-in modules plus any WebAssembly plugins in the data folder.
fn load_modules(data: &std::path::Path) -> Result<Registry, String> {
    let (plugins, broken) = shackstack_plugins::discover(&data.join("plugins"));
    let plugins = plugins.into_iter().map(|p| Box::new(p) as Box<dyn ModeProvider>).collect();
    let (registry, skipped) =
        Registry::with_extras(shackstack_builtins::providers, plugins).map_err(|e| format!("{e:?}"))?;
    for problem in broken.iter().chain(&skipped) {
        eprintln!("plugin not loaded: {problem}");
    }
    Ok(registry)
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let data =
        std::env::var_os("SHACKSTACK_DATA_DIR").map_or_else(|| root.join(".shackstack-data"), PathBuf::from);
    if std::env::var_os("SHACKSTACK_DATA_DIR").is_none() {
        // The app was called Relay.
        shackstack_engine::carry_over(&root.join(".relay-data"), &data)?;
    }
    let fixtures =
        std::env::var_os("SHACKSTACK_FIXTURES").map_or_else(|| root.join("fixtures"), PathBuf::from);
    let token_file = data.join("tokens.json");

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "add-token") {
        let [_, name, role] = args.as_slice() else { return Err("usage: add-token NAME ROLE".into()) };
        return Ok(add_token(&token_file, name, role)?);
    }
    let option = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let listen: SocketAddr = option("--listen").unwrap_or_else(|| DEFAULT_LISTEN.into()).parse()?;
    let gate = Gate::new(access::load_tokens(&token_file)?);
    if gate.open_access() && !listen.ip().is_loopback() {
        return Err("Refusing to listen beyond loopback without access tokens (see add-token).".into());
    }
    let mut hosts = vec![listen.to_string(), format!("localhost:{}", listen.port())];
    hosts.extend(option("--host"));

    let registry = load_modules(&data)?;
    let mut station = Station::new(registry, data.clone(), fixtures)?;
    let (backend, remote_audio) = with_remote(Box::new(shackstack_audio::CpalBackend));
    station.set_audio(backend);
    // The operator's switch, at the station: by default nothing here can key the radio.
    let radio = args.iter().any(|a| a == "--allow-radio-transmit");
    if radio {
        if gate.open_access() {
            return Err("--allow-radio-transmit needs access tokens (see add-token).".into());
        }
        station.allow_radio_transmit();
    }
    let app = Arc::new(App {
        audio: remote_audio,
        stop: station.stop_handle(),
        station: Mutex::new(station),
        gate: Mutex::new(gate),
        hosts,
        audit: data.join("audit.log"),
    });

    let clock = app.clone();
    std::thread::spawn(move || {
        let mut last = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(20));
            let current = Instant::now();
            // A controller that has gone silent loses control and the transmitter stops.
            let lapsed = lock(&clock.gate).lapsed(now());
            if lapsed {
                clock.stop.stop();
            }
            let mut station = lock(&clock.station);
            if lapsed {
                let _ = station.handle(Command::StopTx);
            }
            // Cap so a suspended machine does not fast-forward a recording.
            station.tick((current - last).as_secs_f64().min(0.25));
            last = current;
        }
    });

    let open = lock(&app.gate).open_access();
    let listener = tokio::net::TcpListener::bind(listen).await?;
    println!(
        "shackstack-stationd on {listen} ({})",
        if open { "development bridge, no sign-in" } else { "token sign-in required" }
    );
    if radio {
        println!("The radio may be keyed from here: an administrator holding transmit control can arm it.");
    }
    axum::serve(listener, router(app, option("--web").map(PathBuf::from)))
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use tower::ServiceExt;

    #[tokio::test]
    async fn requests_are_checked_end_to_end() {
        let dir = std::env::temp_dir().join(format!("shackstack-stationd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let registry = Registry::new(shackstack_builtins::providers()).unwrap();
        let token = access::Token { name: "v".into(), role: Role::Viewer, sha256: access::hash("secret") };
        let app = Arc::new(App {
            stop: StopHandle::default(),
            audio: RemoteAudio::default(),
            station: Mutex::new(Station::new(registry, dir.clone(), dir.join("none")).unwrap()),
            gate: Mutex::new(Gate::new(vec![token])),
            hosts: vec!["station.test".into()],
            audit: dir.join("audit.log"),
        });
        let send = |host: &str, auth: Option<&str>, client: bool, body: &str| {
            let mut r = axum::http::Request::post("/api/command")
                .header(header::HOST, host)
                .header(header::CONTENT_TYPE, "application/json");
            if let Some(a) = auth {
                r = r.header(header::AUTHORIZATION, format!("Bearer {a}"));
            }
            if client {
                r = r.header("x-shackstack-client", "t");
            }
            let request = r.body(Body::from(body.to_string())).unwrap();
            let router = router(app.clone(), None);
            async move { router.oneshot(request).await.unwrap().status().as_u16() }
        };
        let snapshot = r#"{"type":"snapshot","after":0}"#;
        assert_eq!(send("station.test", Some("secret"), true, snapshot).await, 200);
        assert_eq!(send("evil.example", Some("secret"), true, snapshot).await, 403);
        assert_eq!(send("station.test", Some("secret"), false, snapshot).await, 403);
        assert_eq!(send("station.test", None, true, snapshot).await, 401);
        assert_eq!(send("station.test", Some("secret"), true, r#"{"type":"play"}"#).await, 403);
        assert_eq!(send("station.test", Some("secret"), true, r#"{"type":"stop_tx"}"#).await, 200);
        // A STOP waiting for a busy station does not hold up other requests.
        let held = app.clone();
        let (locked, wait) = std::sync::mpsc::channel();
        let busy = std::thread::spawn(move || {
            let _station = lock(&held.station);
            locked.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(500));
        });
        wait.recv().unwrap();
        let stopping = tokio::spawn(send("station.test", Some("secret"), true, r#"{"type":"stop_tx"}"#));
        let health = axum::http::Request::get("/api/health")
            .header(header::HOST, "station.test")
            .body(Body::empty())
            .unwrap();
        let started = Instant::now();
        tokio::task::yield_now().await;
        assert_eq!(router(app.clone(), None).oneshot(health).await.unwrap().status(), 200);
        assert!(started.elapsed() < Duration::from_millis(400));
        assert_eq!(stopping.await.unwrap(), 200);
        busy.join().unwrap();
        let audit = std::fs::read_to_string(dir.join("audit.log")).unwrap();
        assert!(audit.contains("stop_tx") && audit.contains("forbidden"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn the_connecting_computers_audio_is_for_signed_in_users_and_its_microphone_for_the_lease_holder() {
        let dir = std::env::temp_dir().join(format!("shackstack-stationd-audio-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let registry = Registry::new(shackstack_builtins::providers()).unwrap();
        let token = |name: &str, role| access::Token { name: name.into(), role, sha256: access::hash(name) };
        let remote = RemoteAudio::default();
        let app = Arc::new(App {
            stop: StopHandle::default(),
            audio: remote.clone(),
            station: Mutex::new(Station::new(registry, dir.clone(), dir.join("none")).unwrap()),
            gate: Mutex::new(Gate::new(vec![
                token("viewer", Role::Viewer),
                token("op", Role::Operator),
                token("root", Role::Admin),
            ])),
            hosts: vec!["station.test".into()],
            audit: dir.join("audit.log"),
        });
        let get = |auth: Option<&str>, path: &str| {
            let mut r = axum::http::Request::get(path)
                .header(header::HOST, "station.test")
                .header("x-shackstack-client", "t");
            if let Some(a) = auth {
                r = r.header(header::AUTHORIZATION, format!("Bearer {a}"));
            }
            let router = router(app.clone(), None);
            let request = r.body(Body::empty()).unwrap();
            async move {
                let reply = router.oneshot(request).await.unwrap();
                (reply.status().as_u16(), axum::body::to_bytes(reply.into_body(), usize::MAX).await.unwrap())
            }
        };
        let post = |auth: &str, path: &str, body: Vec<u8>| {
            let request = axum::http::Request::post(path)
                .header(header::HOST, "station.test")
                .header("x-shackstack-client", "t")
                .header(header::AUTHORIZATION, format!("Bearer {auth}"))
                .body(Body::from(body))
                .unwrap();
            let router = router(app.clone(), None);
            async move {
                let reply = router.oneshot(request).await.unwrap();
                (reply.status().as_u16(), axum::body::to_bytes(reply.into_body(), usize::MAX).await.unwrap())
            }
        };

        // Listening needs a sign-in; nothing is there until a client has asked to listen.
        assert_eq!(get(None, "/api/audio?from=0").await.0, 401);
        let (status, body) = get(Some("viewer"), "/api/audio?from=0").await;
        assert_eq!((status, body.len()), (200, 16));

        // The microphone: administrator and lease holder only, and only while a talk wants it.
        let pcm: Vec<u8> = (0..480i16).flat_map(|i| (i * 20).to_le_bytes()).collect();
        assert_eq!(post("viewer", "/api/mic?rate=48000", pcm.clone()).await.0, 409);
        assert_eq!(post("op", "/api/mic?rate=48000", pcm.clone()).await.0, 409);
        assert_eq!(post("root", "/api/mic?rate=48000", pcm.clone()).await.0, 409, "no lease yet");
        lock(&app.gate).acquire("root", Role::Admin, now()).unwrap();
        let (status, body) = post("root", "/api/mic?rate=48000", pcm.clone()).await;
        assert_eq!((status, &body[..]), (200, &b"false"[..]), "nobody is talking");
        assert_eq!(post("root", "/api/mic?rate=100", pcm.clone()).await.0, 422, "an unusable rate");
        assert_eq!(post("root", "/api/mic?rate=48000", vec![0; MAX_MIC_BYTES + 2]).await.0, 422);
        std::fs::remove_dir_all(dir).ok();
    }
}
