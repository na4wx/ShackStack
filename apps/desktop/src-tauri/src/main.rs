#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Desktop shell: the same engine as the headless service, over local IPC.
//! No network port is opened.

#[cfg(target_os = "macos")]
mod midi;

use shackstack_domain::module::ModeProvider;
use shackstack_domain::protocol::{Command, Reply, StationError};
use shackstack_engine::{carry_over, Registry, Station, StopHandle};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{ipc::Response, path::BaseDirectory, Manager, State};

/// The station, and STOP's way round its lock.
struct App(Arc<Mutex<Station>>, StopHandle);

fn lock(s: &Mutex<Station>) -> MutexGuard<'_, Station> {
    s.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Runs on the main thread and takes no lock the engine holds. The other
/// commands run off it, so it is never stuck behind them.
#[tauri::command]
fn stop_now(app: State<'_, App>) {
    app.1.stop();
}

#[tauri::command(async)]
fn command(app: State<'_, App>, command: Command) -> Result<Reply, StationError> {
    lock(&app.0).handle(command)
}

#[tauri::command(async)]
fn spectrum(app: State<'_, App>, from: u32) -> Result<Response, StationError> {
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
            app.manage(App(station, stop));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![command, spectrum, stop_now, midi_listen])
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
