#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Desktop shell: the same engine as the headless service, over local IPC.
//! No network port is opened. It can instead run another computer's station
//! (`remote_connect`): commands and the waterfall then go to that station's
//! service, and this machine's engine stays idle.

mod here;
#[cfg(target_os = "macos")]
mod midi;

use shackstack_domain::module::ModeProvider;
use shackstack_domain::protocol::{Command, Reply, StationError};
use shackstack_engine::remote_audio::REMOTE_HEADSET;
use shackstack_engine::{carry_over, Registry, Station, StopHandle};
use shackstack_remote::{Remote, Saved};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{ipc::Response, path::BaseDirectory, Manager, State};

/// The station, STOP's way round its lock, and the remote station being run instead, if any.
struct App(Arc<Mutex<Station>>, StopHandle, Mutex<Option<Remote>>, Mutex<here::Here>);

fn remote(app: &App) -> Option<Remote> {
    app.2.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

fn lock(s: &Mutex<Station>) -> MutexGuard<'_, Station> {
    s.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Runs on the main thread and takes no lock the engine holds. The other
/// commands run off it, so it is never stuck behind them.
#[tauri::command]
fn stop_now(app: State<'_, App>) {
    app.1.stop();
    // Off this thread: a station that does not answer must not hold up the window.
    if let Some(remote) = remote(&app) {
        std::thread::spawn(move || {
            let _ = remote.command(&Command::StopTx);
        });
    }
}

fn saved(app: &tauri::AppHandle) -> Result<Saved, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    Ok(Saved::new(dir.join("stations.json")))
}

/// Addresses of the stations connected to before, most recently used first.
#[tauri::command(async)]
fn saved_stations(handle: tauri::AppHandle) -> Result<Vec<String>, String> {
    Ok(saved(&handle)?.addresses())
}

#[tauri::command(async)]
fn forget_station(handle: tauri::AppHandle, address: String) -> Result<(), String> {
    saved(&handle)?.forget(&address).map_err(|e| format!("Could not forget {address}: {e}"))
}

/// Runs another computer's station from this window. Reaches it and has the token accepted first,
/// then remembers both. With no token given, the one saved for that address is used.
#[tauri::command(async)]
fn remote_connect(
    handle: tauri::AppHandle,
    app: State<'_, App>,
    url: String,
    token: String,
) -> Result<String, String> {
    let saved = saved(&handle)?;
    let mut token = token.trim().to_string();
    if token.is_empty() {
        token = saved.token(Remote::new(&url, "")?.address()).unwrap_or_default();
    }
    let remote = Remote::new(&url, &token)?;
    remote.verify()?;
    let address = remote.address().to_string();
    // A list that cannot be written must not keep the operator from a station that answered.
    if let Err(e) = saved.remember(&address, &token) {
        eprintln!("station not saved: {e}");
    }
    // Nothing this machine's own engine was doing carries over.
    let mut station = lock(&app.0);
    let _ = station.handle(Command::StopTx);
    let _ = station.handle(Command::CloseSource);
    let _ = station.handle(Command::DisconnectRig);
    drop(station);
    let mut here = here::Here::default();
    here.receiving = Some(here::receive(remote.clone(), app.0.clone(), here.shared.clone()));
    *workers(&app) = here;
    *app.2.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(remote);
    Ok(address)
}

#[tauri::command]
fn remote_disconnect(app: State<'_, App>) {
    *workers(&app) = here::Here::default();
    *app.2.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}

/// Takes or gives up transmit control of the remote station.
#[tauri::command(async)]
fn remote_lease(app: State<'_, App>, take: bool) -> Result<Option<String>, StationError> {
    let remote = remote(&app)
        .ok_or_else(|| StationError::new("remote", "This computer's own station has no lease."))?;
    remote.lease(take)
}

/// This computer's sound devices, for a station that is elsewhere.
#[tauri::command(async)]
fn here_devices() -> Result<here::Devices, String> {
    here::devices()
}

fn workers(app: &App) -> MutexGuard<'_, here::Here> {
    app.3.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Plays the remote station's received audio on `device` here, or stops.
#[tauri::command(async)]
fn here_listen(app: State<'_, App>, device: Option<String>) -> Result<(), String> {
    if device.is_some() && remote(&app).is_none() {
        return Err("Not connected to another computer's station.".into());
    }
    let shared = workers(&app).shared.clone();
    shared.play_on(device.as_deref())
}

/// Sends this computer's microphone `device` to the remote station, or stops.
#[tauri::command(async)]
fn here_mic(app: State<'_, App>, device: Option<String>) -> Result<(), String> {
    let mut here = workers(&app);
    here.talking = None;
    if let Some(device) = device {
        let remote = remote(&app).ok_or("Not connected to another computer's station.")?;
        let meter = here.meter.clone();
        here.talking = Some(here::talk(remote, &device, meter)?);
    }
    Ok(())
}

/// The microphone level and whether the station is taking the audio; nothing before the first talk.
#[tauri::command]
fn here_mic_level(app: State<'_, App>) -> Option<here::MicReading> {
    workers(&app).meter.lock().unwrap_or_else(std::sync::PoisonError::into_inner).read()
}

/// The address of the station being run, or nothing when it is this computer.
#[tauri::command]
fn remote_status(app: State<'_, App>) -> Option<String> {
    remote(&app).map(|r| r.address().to_string())
}

#[tauri::command(async)]
fn command(app: State<'_, App>, command: Command) -> Result<Reply, StationError> {
    if let Some(remote) = remote(&app) {
        return run_remote(&app, &remote, command);
    }
    lock(&app.0).handle(command)
}

/// A command while another computer's station is being run. Voice to text stays on this computer,
/// and so does the listening volume; everything else goes to the station.
fn run_remote(app: &App, remote: &Remote, command: Command) -> Result<Reply, StationError> {
    match command {
        Command::Transcription
        | Command::SetTranscription { .. }
        | Command::DownloadSpeechModel { .. }
        | Command::CancelSpeechDownload
        | Command::DeleteSpeechModel { .. } => lock(&app.0).handle(command),
        Command::SetMonitor { output_id: Some(id), volume } if id == REMOTE_HEADSET => {
            workers(app).shared.set_volume(volume);
            remote.command(&Command::SetMonitor { output_id: Some(id), volume: 1.0 })
        }
        command => {
            let reply = remote.command(&command);
            if let Ok(Reply::Snapshot(snap)) = &reply {
                workers(app).shared.saw(here::Seen::of(snap));
            }
            reply
        }
    }
}

#[tauri::command(async)]
fn spectrum(app: State<'_, App>, from: u32) -> Result<Response, StationError> {
    if let Some(remote) = remote(&app) {
        return remote.spectrum(from).map(Response::new);
    }
    Ok(Response::new(lock(&app.0).spectrum_frame(from)))
}

/// Listens to MIDI controllers, or stops. Not `async`: CoreMIDI is set up on the
/// main thread.
#[tauri::command]
fn midi_listen(window: tauri::Window, on: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return midi::listen(on, move |event| {
        use tauri::Emitter;
        let _ = match event {
            midi::Event::Message(data) => window.emit("midi", data),
            midi::Event::Unplugged => window.emit("midi-unplugged", ()),
        };
    });
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        if on {
            Err("MIDI input is built for macOS only; use Chrome or Edge.".into())
        } else {
            Ok(())
        }
    }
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

/// The app was called Relay: bring its data and interface settings along. Runs
/// before the window exists, so that the webview finds its settings.
fn carry_over_old_data(identifier: &str) {
    const OLD: &str = "com.shekinatech.relay";
    let var = |name: &str| std::env::var_os(name).map(std::path::PathBuf::from);
    let home = |below: &str| var("HOME").map(|h| h.join(below));
    let bases = if cfg!(target_os = "macos") {
        [home("Library/Application Support"), home("Library/WebKit")]
    } else if cfg!(windows) {
        [var("APPDATA"), var("LOCALAPPDATA")]
    } else {
        [var("XDG_DATA_HOME").or_else(|| home(".local/share")), None]
    };
    for base in bases.into_iter().flatten() {
        if let Err(e) = carry_over(&base.join(OLD), &base.join(identifier)) {
            eprintln!("could not copy saved data from {OLD}: {e}");
        }
    }
}

fn main() {
    let context = tauri::generate_context!();
    carry_over_old_data(&context.config().identifier);
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            let registry = load_modules(&data_dir)?;
            let fixtures = app.path().resolve("fixtures", BaseDirectory::Resource)?;
            let mut station = Station::new(registry, data_dir, fixtures)?;
            station.set_audio(Box::new(shackstack_audio::CpalBackend));
            // The operator is at this machine; the radio still needs its unlock file.
            station.allow_radio_transmit();
            let stop = station.stop_handle();
            let station = Arc::new(Mutex::new(station));
            let clock = station.clone();
            std::thread::spawn(move || {
                let mut last = Instant::now();
                loop {
                    std::thread::sleep(Duration::from_millis(20));
                    let now = Instant::now();
                    lock(&clock).tick((now - last).as_secs_f64().min(0.25));
                    last = now;
                }
            });
            app.manage(App(station, stop, Mutex::new(None), Mutex::new(here::Here::default())));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            command,
            spectrum,
            stop_now,
            midi_listen,
            saved_stations,
            forget_station,
            remote_connect,
            remote_disconnect,
            remote_status,
            remote_lease,
            here_devices,
            here_listen,
            here_mic,
            here_mic_level
        ])
        .build(context)
        .expect("failed to start the desktop shell")
        .run(|app, event| {
            // Quitting does not run destructors, so release the radio here.
            if let tauri::RunEvent::Exit = event {
                if let Some(app) = app.try_state::<App>() {
                    app.1.stop();
                    let _ = lock(&app.0).handle(Command::StopTx);
                }
            }
        });
}
