//! Headless station service.
//!
//! shackstack-stationd [--listen ADDR:PORT] [--web DIR]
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
use shackstack_engine::{Registry, Station, StopHandle};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DEFAULT_LISTEN: &str = "127.0.0.1:14747";

pub(crate) struct App {
    station: Mutex<Station>,
    /// STOP's way round the station lock.
    stop: StopHandle,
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
    station.set_audio(Box::new(shackstack_audio::CpalBackend));
    let app = Arc::new(App {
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
        std::fs::remove_dir_all(dir).unwrap();
    }
}
