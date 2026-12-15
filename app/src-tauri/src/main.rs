// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ab;
mod commands;
mod diagnostics;
mod library;
mod dto;
mod logging;
mod output_policy;
mod presets;
mod session;
mod stems;
mod state;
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
        DeviceEvent::Added { id } => DevicesChangedEvent { kind: "added", id: Some(id.clone()), active: None },
        DeviceEvent::Removed { id } => DevicesChangedEvent { kind: "removed", id: Some(id.clone()), active: None },
        DeviceEvent::State { id, active } => DevicesChangedEvent { kind: "state", id: Some(id.clone()), active: Some(*active) },
        DeviceEvent::DefaultChanged { id } => DevicesChangedEvent { kind: "default", id: id.clone(), active: None },
    };
    logging::log(&format!("device event: {} (active: {:?})", payload.kind, payload.active));
    let _ = handle.emit("devices-changed", payload);

    let state = handle.state::<AppState>();
    let policy = state.policy.lock().map(|p| p.clone()).unwrap_or(Policy::Follow);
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
    std::env::args_os().skip(1).map(std::path::PathBuf::from).find_map(|p| {
        let ext = p.extension()?.to_str()?.to_ascii_lowercase();
        (AUDIO_EXTENSIONS.contains(&ext.as_str()) && p.is_file()).then(|| p.display().to_string())
    })
}

fn main() {
    let state = AppState::new();
    if let Some(f) = find_launch_file() {
        if let Ok(mut slot) = state.launch_file.lock() {
            *slot = Some(f);
        }
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .setup(|app| {
            if let Ok(dir) = app.path().app_log_dir() {
                logging::init(dir);
            }
            let hrtf = audio_engine::hrtf_availability();
            logging::log(&format!("Steam Audio {}: {}", hrtf.version, if hrtf.available { "loaded".to_string() } else { format!("unavailable ({})", hrtf.error.unwrap_or_default()) }));
            commands::restore_hrtf(app.handle());
            // Status telemetry at ~30 Hz: control state and meters only, never audio samples.
            let handle = app.handle().clone();
            std::thread::Builder::new().name("status-poller".into()).spawn(move || loop {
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
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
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
