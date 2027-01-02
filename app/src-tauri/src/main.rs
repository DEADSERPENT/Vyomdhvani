// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ab;
mod align;
mod commands;
mod diagnostics;
mod dto;
mod guard;
mod library;
mod logging;
mod monitor;
mod output_policy;
mod presets;
mod project;
mod record;
mod screens;
mod session;
mod sound;
mod state;
mod stems;
mod strip_presets;
mod studio;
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

/// First command-line argument that names an existing audio file or project.
fn find_launch_file() -> Option<String> {
    std::env::args_os()
        .skip(1)
        .map(std::path::PathBuf::from)
        .find_map(|p| {
            let ext = p.extension()?.to_str()?.to_ascii_lowercase();
            ((AUDIO_EXTENSIONS.contains(&ext.as_str()) || project::is_project(&p)) && p.is_file())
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

/// Set by the splash once it has drawn 100% and held it for a moment, so the main window never opens over a bar that is still filling.
static SPLASH_DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[tauri::command]
fn splash_done() {
    SPLASH_DONE.store(true, std::sync::atomic::Ordering::SeqCst);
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
        // the splash finishes its bar and says so; if it cannot (it failed to load), do not hold the interface back for long
        let limit = std::time::Instant::now() + Duration::from_millis(3000);
        while !SPLASH_DONE.load(std::sync::atomic::Ordering::SeqCst)
            && std::time::Instant::now() < limit
        {
            std::thread::sleep(Duration::from_millis(20));
        }
        reveal(&app);
    });
}

fn reveal(app: &AppHandle) {
    // one swap: the splash is hidden the instant the main window is shown, then closed for good
    let splash = app.get_webview_window("splash");
    if let Some(w) = app.get_webview_window("main") {
        // always opens maximised, also from a shortcut set to start minimised; a later call leaves the user's size alone.
        // Maximising comes after showing: Windows drops it on a window that is still hidden.
        let opening = !w.is_visible().unwrap_or(false);
        let _ = w.show();
        let minimised = w.is_minimized().unwrap_or(false);
        if minimised {
            let _ = w.unminimize();
        }
        if opening || minimised {
            let _ = w.maximize();
        }
        if let Some(s) = &splash {
            let _ = s.hide();
        }
        let _ = w.set_focus();
    }
    if let Some(s) = splash {
        let _ = s.close();
    }
}

/// The user closes the window. With unsaved Studio work, or while recording, the window stays and the interface asks what to do;
/// it then calls `leave_app`. The work is kept first, in case the application is ended before the answer.
fn hold_close(app: &AppHandle) -> bool {
    let state = app.state::<AppState>();
    let recording = state.recording.lock().is_ok_and(|r| r.is_some());
    let unsaved = match state.studio.try_lock() {
        Ok(s) => {
            let u = s.unsaved_work();
            if u {
                s.keep_now();
            }
            u
        }
        // busy with an edit: the interface asks again
        Err(_) => true,
    };
    let unsaved = unsaved || state.pages_unsaved.load(Ordering::Relaxed);
    if recording || unsaved {
        // closed from the taskbar while minimised: the question must be seen
        if let Some(w) = app.get_webview_window("main") {
            if w.is_minimized().unwrap_or(false) {
                let _ = w.unminimize();
            }
            let _ = w.set_focus();
        }
        let _ = app.emit("close-requested", ());
    }
    recording || unsaved
}

/// Close the application: the interface has dealt with the unsaved work.
#[tauri::command]
fn leave_app(app: AppHandle) {
    app.exit(0);
}

fn main() {
    guard::harden();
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
        .plugin(
            tauri::plugin::Builder::<tauri::Wry>::new("own-pages")
                .on_navigation(|w, url| {
                    // the second screen is an empty page that the main window draws into
                    (w.label() == screens::SECOND && url.as_str() == "about:blank")
                        || guard::own_page(url.scheme(), url.host_str(), url.port())
                })
                .build(),
        )
        .manage(state)
        .setup(|app| {
            screens::create_main(app)?;
            screens::open_on_current(app.handle());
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
            commands::start_recovery(app.handle());
            if let Ok(dir) = app.path().app_data_dir().map(|d| d.join("recovery-studio")) {
                if let Ok(mut s) = app.state::<state::AppState>().studio.lock() {
                    s.start_recovery(dir);
                }
                // the studio keeps its own autosave: a few seconds after a change, never touching the saved session
                let handle = app.handle().clone();
                std::thread::Builder::new()
                    .name("studio-autosave".into())
                    .spawn(move || {
                        let t0 = std::time::Instant::now();
                        loop {
                            std::thread::sleep(std::time::Duration::from_millis(1000));
                            if let Ok(mut s) = handle.state::<state::AppState>().studio.lock() {
                                s.autosave_tick(t0.elapsed().as_millis() as u64);
                            }
                        }
                    })
                    .ok();
            }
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
        .on_window_event(|w, event| {
            use tauri::WindowEvent::{Moved, Resized, ScaleFactorChanged};
            if matches!(event, Moved(_) | Resized(_) | ScaleFactorChanged { .. }) {
                screens::fit(w.app_handle(), w.label());
            }
            // the second screen belongs to the main window and goes with it
            if w.label() == "main" && matches!(event, tauri::WindowEvent::Destroyed) {
                if let Some(s) = w.app_handle().get_webview_window(screens::SECOND) {
                    let _ = s.close();
                }
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if w.label() == "main" && hold_close(w.app_handle()) {
                    api.prevent_close();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            show_main,
            leave_app,
            screens::close_second,
            screens::raise_main,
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
            commands::ab_modes,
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
            project::project_save,
            project::project_open,
            project::project_changed,
            commands::queue_missing,
            studio::studio_state,
            studio::studio_import,
            studio::studio_load_into,
            studio::studio_ride,
            studio::studio_do,
            studio::studio_undo,
            sound::studio_part,
            sound::studio_bounce,
            sound::studio_tone,
            sound::audition,
            studio::studio_set_loop,
            studio::studio_archive,
            studio::studio_redo,
            studio::studio_waveform,
            splash_done,
            studio::studio_levels,
            studio::studio_recovery_pending,
            studio::studio_recovery_resolve,
            studio::studio_prepare,
            studio::studio_new,
            studio::studio_save,
            studio::studio_open,
            record::record_inputs,
            monitor::monitor_set,
            monitor::monitor_status,
            record::record_delay,
            record::record_measure,
            record::record_start,
            record::record_status,
            record::record_stop,
            record::record_recover,
            commands::media_relink_search,
            commands::session_consolidate,
            commands::backup_list,
            project::backup_now,
            project::backup_restore,
            commands::backup_delete,
            commands::template_list,
            commands::template_save,
            commands::template_new_project,
            commands::template_delete,
            commands::recovery_pending,
            commands::recovery_resolve,
            commands::autosave_write,
            commands::export_stems,
            commands::import_stems,
            commands::take_launch_file,
            commands::log_dir,
            commands::list_strip_presets,
            commands::save_strip_preset,
            commands::delete_strip_preset,
            commands::list_presets,
            commands::save_preset,
            commands::load_preset,
            commands::delete_preset,
            commands::load_track,
            commands::unload_track,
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
            commands::set_monitor,
            commands::set_speakers,
            commands::set_test_speakers,
            commands::eq_response,
            commands::waveform,
            commands::analyze_file,
            commands::export_batch,
            commands::cancel_export,
            commands::start_channel_test,
            commands::stop_channel_test,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Vyomdhvani")
        .run(|handle, event| {
            // a normal exit leaves nothing to recover; a crash or a kill never reaches here, so the next start finds the autosave
            if let tauri::RunEvent::Exit = event {
                record::finish_on_exit(&handle.state::<state::AppState>());
                commands::end_recovery(handle);
                if let Ok(mut s) = handle.state::<state::AppState>().studio.lock() {
                    s.end_recovery();
                }
            }
        });
}
