// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ab;
mod commands;
mod diagnostics;
mod dto;
mod library;
mod logging;
mod output_policy;
mod presets;
mod session;
mod state;
mod stems;
mod venues;

use audio_output_wasapi::DeviceEvent;
use dto::{DevicesChangedEvent, StatusDto};
use output_policy::{Action, Policy};
use state::AppState;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

/// Report an endpoint change to the UI and decide whether the output should move (see
/// `output_policy`). Changes arrive in bursts, so actions are debounced: a newer event supersedes
/// a pending one.
fn on_device_event(handle: &AppHandle, ev: DeviceEvent) {
    let payload = match &ev {
        DeviceEvent::Added { id } => DevicesChangedEvent {
            kind: "added",
            id: Some(id.clone()),
            active: None,
        },
        DeviceEvent::Removed { id } => DevicesChangedEvent {
            kind: "removed",
            id: Some(id.clone()),
            active: None,
        },
        DeviceEvent::State { id, active } => DevicesChangedEvent {
            kind: "state",
            id: Some(id.clone()),
            active: Some(*active),
        },
        DeviceEvent::DefaultChanged { id } => DevicesChangedEvent {
            kind: "default",
            id: id.clone(),
            active: None,
        },
    };
    logging::log(&format!(
        "device event: {} (active: {:?})",
        payload.kind, payload.active
    ));
    let _ = handle.emit("devices-changed", payload);

    let state = handle.state::<AppState>();
    let policy = state
        .policy
        .lock()
        .map(|p| p.clone())
        .unwrap_or(Policy::Follow);
    let auto_switch = state.auto_switch.load(Ordering::Acquire);
    let current = state.current_output.lock().ok().and_then(|c| c.clone());
    let action = output_policy::decide(&policy, auto_switch, current.as_deref(), &ev);
    if action == Action::Ignore {
        return; // unrelated events must not cancel a pending action
    }
    let settle = output_policy::settle_ms(&action);
    let gen = state.default_gen.fetch_add(1, Ordering::AcqRel) + 1;
    let h = handle.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(settle));
        if h.state::<AppState>().default_gen.load(Ordering::Acquire) != gen {
            return; // a newer change superseded this one
        }
        commands::apply_action(&h, action);
    });
}

const AUDIO_EXTENSIONS: [&str; 7] = ["wav", "flac", "mp3", "ogg", "m4a", "mp4", "aac"];

/// First command-line argument that names an existing audio file.
fn find_launch_file() -> Option<String> {
    std::env::args_os()
        .skip(1)
        .map(std::path::PathBuf::from)
        .find_map(|p| {
            let ext = p.extension()?.to_str()?.to_ascii_lowercase();
            (AUDIO_EXTENSIONS.contains(&ext.as_str()) && p.is_file())
                .then(|| p.display().to_string())
        })
}

/// Where start-up has got to, for the splash window. Each stage is announced as it begins; the splash asks for the current one
/// when it loads (`boot_state`) and follows the `boot` events after that, so it can never show a stage that is not happening.
static BOOT: std::sync::Mutex<(u32, &'static str)> = std::sync::Mutex::new((0, "Starting"));

#[derive(serde::Serialize, Clone)]
struct Boot {
    percent: u32,
    message: &'static str,
    version: &'static str,
}

fn boot_now() -> Boot {
    let (percent, message) = *BOOT.lock().unwrap_or_else(|e| e.into_inner());
    Boot {
        percent,
        message,
        version: env!("CARGO_PKG_VERSION"),
    }
}

fn set_boot(app: Option<&AppHandle>, percent: u32, message: &'static str) {
    *BOOT.lock().unwrap_or_else(|e| e.into_inner()) = (percent, message);
    if let Some(a) = app {
        let _ = a.emit("boot", boot_now());
    }
}

/// When the splash first asked for its state: the moment it is actually on screen. The minimum is counted from here, so a slow
/// first launch (WebView2 starting cold) cannot use it up before anyone has seen the splash.
static SPLASH_SEEN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

#[tauri::command]
fn boot_state() -> Boot {
    let _ = SPLASH_SEEN.set(std::time::Instant::now());
    boot_now()
}

static STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
/// The splash stays up just long enough not to flash when the interface is ready almost at once. It is not a delay: the main
/// window is shown the moment it is ready once this has passed.
const SPLASH_MIN: Duration = Duration::from_millis(700);

/// The interface is ready: show the main window and let the splash go (after it has been on screen long enough to read).
#[tauri::command]
fn show_main(app: AppHandle) {
    set_boot(Some(&app), 100, "Ready");
    let wait = SPLASH_MIN.saturating_sub(
        SPLASH_SEEN
            .get()
            .or(STARTED.get())
            .map(|t| t.elapsed())
            .unwrap_or_default(),
    );
    std::thread::spawn(move || {
        std::thread::sleep(wait);
        reveal(&app);
    });
}

fn reveal(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.set_focus();
    }
    if let Some(s) = app.get_webview_window("splash") {
        let _ = s.close();
    }
}

fn main() {
    let _ = STARTED.set(std::time::Instant::now());
    set_boot(None, 10, "Starting the audio engine");
    let state = AppState::new();
    set_boot(None, 38, "Detecting output devices");
    if let Some(f) = find_launch_file() {
        if let Ok(mut slot) = state.launch_file.lock() {
            *slot = Some(f);
        }
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .setup(|app| {
            // safety net: if the interface never reports ready, show the window anyway
            let h = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(12));
                reveal(&h);
            });
            if let Ok(dir) = app.path().app_log_dir() {
                logging::init(dir);
            }
            let hrtf = audio_engine::hrtf_availability();
            logging::log(&format!(
                "Steam Audio {}: {}",
                hrtf.version,
                if hrtf.available {
                    "loaded".to_string()
                } else {
                    format!("unavailable ({})", hrtf.error.unwrap_or_default())
                }
            ));
            commands::restore_hrtf(app.handle());
            // Status telemetry at ~30 Hz: control state and meters only, never audio samples.
            let handle = app.handle().clone();
            std::thread::Builder::new()
                .name("status-poller".into())
                .spawn(move || loop {
                    std::thread::sleep(Duration::from_millis(33));
                    let state = handle.state::<AppState>();
                    // try_lock: never stall telemetry (or the UI) behind a long load/rebuild.
                    let status = match state.engine.try_lock() {
                        Ok(mut e) => e.status().map(StatusDto::from),
                        Err(_) => continue,
                    };
                    let _ = handle.emit("engine-status", status);
                })?;

            let pinned_for_test = std::env::var("VYOM_DEVICE").ok().filter(|d| !d.is_empty());
            commands::reopen_volume(app.handle(), pinned_for_test);

            let h2 = app.handle().clone();
            match audio_output_wasapi::watch_devices(move |ev| on_device_event(&h2, ev)) {
                Ok(w) => {
                    if let Ok(mut slot) = app.state::<AppState>().watcher.lock() {
                        *slot = Some(w);
                    }
                }
                Err(e) => eprintln!("device change notifications unavailable: {e}"),
            }
            set_boot(Some(app.handle()), 68, "Preparing the interface");
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            show_main,
            boot_state,
            commands::list_devices,
            commands::probe_device,
            commands::hw_measure,
            commands::hw_resume_start,
            commands::hw_resume_status,
            commands::hw_resume_stop,
            commands::set_device,
            commands::set_auto_switch,
            commands::list_venues,
            commands::set_low_latency,
            commands::hrtf_status,
            commands::hrtf_inspect,
            commands::hrtf_current,
            commands::hrtf_select_sofa,
            commands::hrtf_library,
            commands::hrtf_select_builtin,
            commands::hrtf_use_default,
            commands::layout_save,
            commands::layout_load,
            commands::ab_match,
            commands::scope,
            commands::resampler_info,
            commands::library_scan,
            commands::library_inspect,
            commands::graph_status,
            commands::engine_health,
            commands::third_party_notice,
            commands::diagnostics_report,
            commands::open_log_folder,
            commands::spectrum,
            commands::eq_auto_gain,
            commands::session_save,
            commands::session_load,
            commands::export_stems,
            commands::import_stems,
            commands::take_launch_file,
            commands::log_dir,
            commands::list_presets,
            commands::save_preset,
            commands::load_preset,
            commands::delete_preset,
            commands::load_track,
            commands::play,
            commands::pause,
            commands::stop,
            commands::seek,
            commands::get_system_volume,
            commands::set_system_volume,
            commands::set_system_mute,
            commands::set_mode,
            commands::set_output,
            commands::set_params,
            commands::eq_response,
            commands::waveform,
            commands::analyze_file,
            commands::export_batch,
            commands::cancel_export,
            commands::start_channel_test,
            commands::stop_channel_test,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Vyomdhvani");
}
