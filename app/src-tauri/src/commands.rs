//! Tauri commands: a thin typed layer over the engine. Heavy work (decode, render) runs on
//! blocking threads; the engine itself is only ever touched under a short mutex.

use crate::dto::*;
use crate::output_policy::{Action, Policy, Reason};
use crate::state::AppState;
use audio_diagnostics as diag;
use audio_dsp::BiquadCoeffs;
use audio_engine::{Engine, SinkKind};
use audio_export::{write_wav, FlacBits, WavFormat};
use audio_graph::GraphConfig;
use audio_types::{AudioBuffer, ChannelLayout};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use tauri::{AppHandle, Emitter, Manager, State};

type CmdResult<T> = Result<T, String>;

fn with_engine<T>(
    state: &State<'_, AppState>,
    f: impl FnOnce(&mut Engine) -> CmdResult<T>,
) -> CmdResult<T> {
    let mut e = state
        .engine
        .lock()
        .map_err(|_| "engine lock poisoned".to_string())?;
    f(&mut e)
}

// ---------------------------------------------------------------- devices

#[tauri::command]
pub async fn list_devices() -> CmdResult<Vec<DeviceDto>> {
    tauri::async_runtime::spawn_blocking(|| {
        audio_output_wasapi::list_devices()
            .map(|v| {
                v.into_iter()
                    .map(|d| DeviceDto {
                        id: d.id,
                        name: d.name,
                        is_default: d.is_default,
                    })
                    .collect()
            })
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn probe_device(selector: Option<String>) -> CmdResult<ProbeDto> {
    tauri::async_runtime::spawn_blocking(move || {
        audio_output_wasapi::probe_device(selector.as_deref())
            .map(ProbeDto::from)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Hardware measurements (latency, polarity, sweep, program material, exclusive mode). They open
/// their own streams and listen to the device mix, so playback must be paused first.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn hw_measure(
    state: State<'_, AppState>,
    kind: String,
    device: Option<String>,
    input: Option<String>,
    exclusive: bool,
    channel: Option<usize>,
    file: Option<String>,
) -> CmdResult<audio_hwtest::Report> {
    let (playing, loaded) = with_engine(&state, |e| {
        Ok((
            matches!(
                e.status().map(|s| s.state),
                Some(audio_engine::PlayState::Playing)
            ),
            e.track().map(|t| t.path.clone()),
        ))
    })?;
    if playing {
        return Err("Pause playback first: the measurement listens to the device mix, and the music would be captured too.".into());
    }
    if state.measuring.swap(true, Ordering::AcqRel) {
        return Err("A measurement is already running.".into());
    }
    let device = device.or_else(|| state.current_output.lock().ok().and_then(|c| c.clone()));
    let is_exclusive = exclusive || kind == "exclusive";
    let opts = audio_hwtest::Opts {
        device: device.clone(),
        input,
        exclusive,
    };
    let result = tauri::async_runtime::spawn_blocking(move || match kind.as_str() {
        "latency" => audio_hwtest::latency(&opts, 6),
        "polarity" => audio_hwtest::polarity(&opts),
        "sweep" => audio_hwtest::sweep(&opts, channel.unwrap_or(0), 3.0),
        "program" => {
            let p = file
                .map(std::path::PathBuf::from)
                .or(loaded)
                .ok_or_else(|| {
                    "Load a track first: the program test plays your own audio.".to_string()
                })?;
            audio_hwtest::program(&opts, &p, 6.0)
        }
        "exclusive" => {
            audio_hwtest::exclusive(device, audio_types::ChannelLayout::Stereo, 48000, false)
        }
        other => Err(format!("unknown measurement '{other}'")),
    })
    .await
    .map_err(|e| e.to_string());
    // Exclusive mode takes the endpoint from the engine's shared stream, which then stalls. Open the
    // engine's output again so the loaded track is playable straight after the test.
    if is_exclusive {
        let sel = state.current_output.lock().ok().and_then(|c| c.clone());
        let _ = with_engine(&state, |e| e.set_sink(SinkKind::Device(sel)));
    }
    state.measuring.store(false, Ordering::Release);
    result?
}

#[tauri::command]
pub async fn hw_resume_start(
    state: State<'_, AppState>,
    device: Option<String>,
) -> CmdResult<audio_hwtest::ResumeStatus> {
    let device = device.or_else(|| state.current_output.lock().ok().and_then(|c| c.clone()));
    let watch = tauri::async_runtime::spawn_blocking(move || {
        audio_hwtest::ResumeWatch::start(device, 48000)
    })
    .await
    .map_err(|e| e.to_string())??;
    let status = watch.status();
    let mut slot = state
        .resume_watch
        .lock()
        .map_err(|_| "watch lock poisoned".to_string())?;
    *slot = Some(watch);
    Ok(status)
}

#[tauri::command]
pub async fn hw_resume_status(state: State<'_, AppState>) -> CmdResult<audio_hwtest::ResumeStatus> {
    let slot = state
        .resume_watch
        .lock()
        .map_err(|_| "watch lock poisoned".to_string())?;
    Ok(slot.as_ref().map(|w| w.status()).unwrap_or_default())
}

#[tauri::command]
pub async fn hw_resume_stop(state: State<'_, AppState>) -> CmdResult<audio_hwtest::ResumeStatus> {
    let mut slot = state
        .resume_watch
        .lock()
        .map_err(|_| "watch lock poisoned".to_string())?;
    Ok(slot.take().map(|mut w| w.stop()).unwrap_or_default())
}

/// Request the driver's smallest shared-mode period (only used when the driver offers one).
#[tauri::command]
pub async fn set_low_latency(state: State<'_, AppState>, enabled: bool) -> CmdResult<()> {
    with_engine(&state, |e| e.set_low_latency(enabled))
}

/// Switch the output endpoint (`None` = system default). The loaded track resumes in place.
#[tauri::command]
pub async fn set_device(
    app: AppHandle,
    state: State<'_, AppState>,
    selector: Option<String>,
) -> CmdResult<()> {
    with_engine(&state, |e| e.set_sink(SinkKind::Device(selector.clone())))?;
    // Choosing a device pins it; choosing "follow Windows" (None) unpins.
    if let Ok(mut p) = state.policy.lock() {
        *p = match &selector {
            Some(id) => Policy::Pinned(id.clone()),
            None => Policy::Follow,
        };
    }
    if let Ok(mut c) = state.current_output.lock() {
        *c = selector.clone();
    }
    reopen_volume(&app, selector);
    Ok(())
}

/// The venue presets (room character built from the effects rack), with measured reverb times.
#[tauri::command(async)]
pub fn list_venues() -> Vec<crate::venues::Venue> {
    crate::venues::venues()
}

/// Switch to newly connected outputs automatically (only while following Windows).
#[tauri::command]
pub fn set_auto_switch(state: State<'_, AppState>, enabled: bool) {
    state.auto_switch.store(enabled, Ordering::Release);
}

/// Carry out an output decision (after the settle delay): verify the target is a live render
/// endpoint, move the engine, re-bind the system-volume control to it, and tell the UI.
pub fn apply_action(h: &AppHandle, action: Action) {
    let devices = audio_output_wasapi::list_devices().unwrap_or_default();
    let default_name = devices
        .iter()
        .find(|d| d.is_default)
        .map(|d| d.name.clone());
    let (selector, reason, name): (Option<String>, &'static str, String) = match action {
        Action::UseDevice(id) => {
            // Added/State events also fire for microphones and other non-render endpoints.
            let Some(d) = devices.iter().find(|d| d.id == id) else {
                return;
            };
            if d.is_default {
                (None, "connected", d.name.clone())
            } else {
                (Some(id), "connected", d.name.clone())
            }
        }
        Action::UseDefault(r) => (
            None,
            if r == Reason::Disconnected {
                "disconnected"
            } else {
                "default"
            },
            default_name.unwrap_or_else(|| "the Windows default output".into()),
        ),
        Action::Ignore => return,
    };

    let state = h.state::<AppState>();
    let result = state
        .engine
        .lock()
        .map_err(|_| "engine lock poisoned".to_string())
        .and_then(|mut e| e.set_sink(SinkKind::Device(selector.clone())));
    match result {
        Ok(()) => {
            if let Ok(mut c) = state.current_output.lock() {
                *c = selector.clone();
            }
            if selector.is_none() {
                // Back on the Windows default: a pinned device that vanished is no longer pinned.
                if let Ok(mut p) = state.policy.lock() {
                    *p = Policy::Follow;
                }
            }
            reopen_volume(h, selector.clone());
            crate::logging::log(&format!("output switched ({reason}): {name}"));
            let _ = h.emit(
                "output-switched",
                OutputSwitchedDto {
                    reason,
                    device_id: selector,
                    name,
                },
            );
        }
        Err(e) => {
            crate::logging::log(&format!("could not switch output ({reason}): {e}"));
            let _ = h.emit("device-follow-failed", e);
        }
    }
}

fn presets_dir(app: &AppHandle) -> CmdResult<PathBuf> {
    app.path()
        .app_data_dir()
        .map(|d| d.join("presets"))
        .map_err(|e| e.to_string())
}

fn strips_dir(app: &AppHandle) -> CmdResult<PathBuf> {
    Ok(presets_dir(app)?.with_file_name("channel-presets"))
}

#[tauri::command(async)]
pub fn list_strip_presets(app: AppHandle) -> CmdResult<Vec<crate::strip_presets::StripPreset>> {
    Ok(crate::strip_presets::list(&strips_dir(&app)?))
}

#[tauri::command(async)]
pub fn save_strip_preset(
    app: AppHandle,
    name: String,
    strip: session_model::Strip,
    overwrite: bool,
) -> CmdResult<()> {
    crate::strip_presets::save(&strips_dir(&app)?, &name, strip, overwrite)
}

#[tauri::command(async)]
pub fn delete_strip_preset(app: AppHandle, name: String) -> CmdResult<()> {
    crate::strip_presets::delete(&strips_dir(&app)?, &name)
}

#[tauri::command(async)]
pub fn list_presets(app: AppHandle) -> CmdResult<Vec<crate::presets::PresetSummary>> {
    Ok(crate::presets::list(&presets_dir(&app)?))
}

#[tauri::command(async)]
pub fn save_preset(
    app: AppHandle,
    name: String,
    mode: ModeDto,
    params: ParamsDto,
    overwrite: bool,
) -> CmdResult<()> {
    crate::presets::save(&presets_dir(&app)?, &name, mode, params, overwrite)
}

#[tauri::command(async)]
pub fn load_preset(app: AppHandle, name: String) -> CmdResult<crate::presets::PresetFile> {
    crate::presets::load(&presets_dir(&app)?, &name)
}

#[tauri::command(async)]
pub fn delete_preset(app: AppHandle, name: String) -> CmdResult<()> {
    crate::presets::delete(&presets_dir(&app)?, &name)
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchFile {
    pub path: String,
    /// False when `VYOM_NO_AUTOPLAY=1` (test and kiosk use): the file loads paused.
    pub autoplay: bool,
}

/// The audio file the app was launched with, if any (returned once).
#[tauri::command]
pub fn take_launch_file(state: State<'_, AppState>) -> Option<LaunchFile> {
    let path = state.launch_file.lock().ok().and_then(|mut f| f.take())?;
    let autoplay = std::env::var_os("VYOM_NO_AUTOPLAY").is_none_or(|v| v != "1");
    Some(LaunchFile { path, autoplay })
}

/// Where diagnostic logs are kept (they never contain file paths or audio metadata).
#[tauri::command]
pub fn log_dir() -> Option<String> {
    crate::logging::dir().map(|d| d.display().to_string())
}

/// Whether the Steam Audio SDK loaded (HRTF modes need it).
#[tauri::command(async)]
pub fn hrtf_status() -> HrtfStatusDto {
    audio_engine::hrtf_availability().into()
}

/// Inspect a SOFA file without using it: metadata, coverage and warnings, or the reason it is refused.
#[tauri::command]
pub async fn hrtf_inspect(path: String) -> CmdResult<SofaDto> {
    tauri::async_runtime::spawn_blocking(move || {
        let info = audio_sofa::inspect_file(&path).map_err(|e| e.to_string())?;
        Ok(SofaDto::new(&info, Some(path)))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The SOFA HRTF in use, or `None` for the built-in default.
#[tauri::command(async)]
pub fn hrtf_current(state: State<'_, AppState>) -> Option<SofaDto> {
    let path = state.sofa_path.lock().ok().and_then(|p| p.clone());
    audio_engine::current_hrtf()
        .sofa
        .map(|i| SofaDto::new(&i, path))
}

fn hrtf_pref_file(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    app.path().app_data_dir().ok().map(|d| d.join("hrtf.txt"))
}

/// Measured HRTF sets bundled with the app: (id, file, name, description, licence).
const HRTF_LIBRARY: &[(&str, &str, &str, &str, &str)] = &[
    (
        "mit-kemar",
        "hrtf/mit_kemar_normal_pinna.sofa",
        "MIT KEMAR (normal pinna)",
        "Dummy-head measurement, 710 directions, 44.1 kHz",
        "MIT Media Lab; no usage restrictions",
    ),
    (
        "cipic-003",
        "hrtf/subject_003.sofa",
        "CIPIC subject 003",
        "Human subject, 1250 directions, 44.1 kHz",
        "CIPIC, UC Regents; copyright notice kept",
    ),
];

/// Stored in place of a file path when the chosen HRTF is a bundled one, so it survives reinstalls.
const BUILTIN_PREFIX: &str = "builtin:";

fn library_file(app: &tauri::AppHandle, id: &str) -> Result<PathBuf, String> {
    let (_, rel, ..) = HRTF_LIBRARY
        .iter()
        .find(|e| e.0 == id)
        .ok_or_else(|| "unknown HRTF set".to_string())?;
    let p = app
        .path()
        .resolve(rel, tauri::path::BaseDirectory::Resource)
        .map_err(|e| e.to_string())?;
    if p.is_file() {
        Ok(p)
    } else {
        Err("that HRTF set is not installed with this build".to_string())
    }
}

/// The measured HRTF sets that ship with the app and are present on disk.
#[tauri::command(async)]
pub fn hrtf_library(app: tauri::AppHandle) -> Vec<HrtfLibraryDto> {
    HRTF_LIBRARY
        .iter()
        .filter(|e| library_file(&app, e.0).is_ok())
        .map(|e| HrtfLibraryDto {
            id: e.0.into(),
            name: e.2.into(),
            description: e.3.into(),
            licence: e.4.into(),
        })
        .collect()
}

/// Use a bundled measured HRTF. Same checks as a loaded file; the choice is remembered by name.
#[tauri::command]
pub async fn hrtf_select_builtin(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> CmdResult<SofaDto> {
    let path = library_file(&app, &id)?;
    let mut dto = hrtf_select_sofa(app.clone(), state.clone(), path.display().to_string()).await?;
    let marker = format!("{BUILTIN_PREFIX}{id}");
    if let Ok(mut s) = state.sofa_path.lock() {
        *s = Some(marker.clone());
    }
    if let Some(f) = hrtf_pref_file(&app) {
        let _ = std::fs::write(f, &marker);
    }
    dto.path = Some(marker);
    Ok(dto)
}

/// Use a SOFA file as the HRTF for all HRTF modes, live and in export. The choice is remembered.
#[tauri::command]
pub async fn hrtf_select_sofa(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> CmdResult<SofaDto> {
    let p = path.clone();
    let info = tauri::async_runtime::spawn_blocking(move || {
        let bytes = audio_sofa::read_file(&p).map_err(|e| format!("cannot read file: {e}"))?;
        audio_engine::select_sofa(bytes)
    })
    .await
    .map_err(|e| e.to_string())??;
    with_engine(&state, |e| e.refresh_hrtf())?;
    if let Ok(mut s) = state.sofa_path.lock() {
        *s = Some(path.clone());
    }
    if let Some(f) = hrtf_pref_file(&app) {
        if let Some(dir) = f.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(f, &path);
    }
    Ok(SofaDto::new(&info, Some(path)))
}

/// Go back to the built-in generic HRTF.
#[tauri::command]
pub async fn hrtf_use_default(app: tauri::AppHandle, state: State<'_, AppState>) -> CmdResult<()> {
    audio_engine::select_default_hrtf();
    with_engine(&state, |e| e.refresh_hrtf())?;
    if let Ok(mut s) = state.sofa_path.lock() {
        *s = None;
    }
    if let Some(f) = hrtf_pref_file(&app) {
        let _ = std::fs::remove_file(f);
    }
    Ok(())
}

/// Restore the remembered SOFA choice at start-up. A file that has gone missing or no longer
/// validates is reported in the log and the default HRTF stays in use.
pub fn restore_hrtf(app: &tauri::AppHandle) {
    let Some(f) = hrtf_pref_file(app) else { return };
    let Ok(path) = std::fs::read_to_string(&f) else {
        return;
    };
    let path = path.trim().to_string();
    let real = match path.strip_prefix(BUILTIN_PREFIX) {
        Some(id) => library_file(app, id).map(|p| p.display().to_string()),
        None => Ok(path.clone()),
    };
    let result = real
        .and_then(|p| audio_sofa::read_file(&p).map_err(|e| e.to_string()))
        .and_then(audio_engine::select_sofa);
    match result {
        Ok(_) => {
            if let Ok(mut s) = app.state::<AppState>().sofa_path.lock() {
                *s = Some(path);
            }
            crate::logging::log("restored the remembered SOFA HRTF");
        }
        Err(e) => crate::logging::log(&format!("remembered SOFA HRTF not restored: {e}")),
    }
}

// ---------------------------------------------------------------- speaker layouts

/// Save a speaker layout file. The text is validated with the same parser the export uses, so a file
/// that is written is a file that can be read back; it goes to a temporary name first.
#[tauri::command]
pub async fn layout_save(path: String, text: String) -> CmdResult<()> {
    tauri::async_runtime::spawn_blocking(move || {
        audio_spatial::layout_file::parse_layout(&text)?;
        let dest = PathBuf::from(&path);
        let mut tmp_name = dest
            .file_name()
            .map(|n| n.to_os_string())
            .unwrap_or_default();
        tmp_name.push(".part");
        let tmp = dest.with_file_name(tmp_name);
        std::fs::write(&tmp, text.as_bytes())
            .map_err(|e| format!("cannot write the layout file: {e}"))?;
        // rename replaces an existing file in one step, so a failure leaves the old file in place
        std::fs::rename(&tmp, &dest).map_err(|e| format!("cannot save the layout file: {e}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Read a speaker layout file for the editor. Size is bounded and the contents are validated before
/// they are handed to the UI.
#[tauri::command]
pub async fn layout_load(path: String) -> CmdResult<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let meta =
            std::fs::metadata(&path).map_err(|e| format!("cannot read the layout file: {e}"))?;
        if meta.len() as usize > audio_spatial::layout_file::MAX_BYTES {
            return Err("that file is too large to be a speaker layout".to_string());
        }
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("cannot read the layout file: {e}"))?;
        audio_spatial::layout_file::parse_layout(&text)?;
        Ok(text)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------- resampler

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResamplerDto {
    pub active: bool,
    pub library: String,
    pub kind: String,
    pub sinc_len: usize,
    pub oversampling: usize,
    pub window: String,
    pub length_rule: String,
}

/// How a conversion between two sample rates is done, for the integrity inspector.
#[tauri::command(async)]
pub fn resampler_info(in_rate: u32, out_rate: u32) -> CmdResult<ResamplerDto> {
    if !(8_000..=768_000).contains(&in_rate) || !(8_000..=768_000).contains(&out_rate) {
        return Err("sample rates must be between 8 kHz and 768 kHz".into());
    }
    let d = audio_resample::describe(in_rate, out_rate);
    Ok(ResamplerDto {
        active: d.active,
        library: d.library.into(),
        kind: d.kind.into(),
        sinc_len: d.sinc_len,
        oversampling: d.oversampling,
        window: d.window.into(),
        length_rule: d.length_rule.into(),
    })
}

// ---------------------------------------------------------------- scope

/// Samples shown in the scope (about 21 ms at 48 kHz).
const SCOPE_SAMPLES: usize = 1024;

/// The most recent output of the left and right channels for the vectorscope, with their correlation and balance.
#[tauri::command]
pub async fn scope(state: State<'_, AppState>) -> CmdResult<Option<ScopeDto>> {
    with_engine(&state, |e| {
        Ok(e.scope().map(|(l, r)| {
            let (l, r) = (
                l[l.len() - SCOPE_SAMPLES..].to_vec(),
                r[r.len() - SCOPE_SAMPLES..].to_vec(),
            );
            let n = SCOPE_SAMPLES as f64;
            let (ml, mr) = (
                l.iter().map(|v| *v as f64).sum::<f64>() / n,
                r.iter().map(|v| *v as f64).sum::<f64>() / n,
            );
            let (mut sl, mut sr, mut slr) = (0.0, 0.0, 0.0);
            for (a, b) in l.iter().zip(&r) {
                let (a, b) = (*a as f64 - ml, *b as f64 - mr);
                sl += a * a;
                sr += b * b;
                slr += a * b;
            }
            let correlation = if sl > 1e-12 && sr > 1e-12 {
                (slr / (sl * sr).sqrt()) as f32
            } else {
                0.0
            };
            let rms = |x: &[f32]| (x.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / n).sqrt();
            let (rl, rr) = (rms(&l), rms(&r));
            let balance_db = if rl > 1e-9 && rr > 1e-9 {
                (20.0 * (rl / rr).log10()) as f32
            } else {
                0.0
            };
            ScopeDto {
                left: l,
                right: r,
                correlation,
                balance_db,
            }
        }))
    })
}

// ---------------------------------------------------------------- library

/// Audio files in a folder, with their properties (nothing is decoded). Bounded and link-safe; see `library.rs`.
#[tauri::command]
pub async fn library_scan(folder: String) -> CmdResult<crate::library::LibraryScan> {
    tauri::async_runtime::spawn_blocking(move || crate::library::scan(Path::new(&folder)))
        .await
        .map_err(|e| e.to_string())?
}

/// Properties of specific files.
#[tauri::command]
pub async fn library_inspect(paths: Vec<String>) -> CmdResult<Vec<crate::library::LibraryItem>> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::library::inspect_many(&paths.iter().map(PathBuf::from).collect::<Vec<_>>())
    })
    .await
    .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- graph and real-time health

/// The live graph: every stage of the signal path with its channels, latency and current peak.
#[tauri::command]
pub async fn graph_status(state: State<'_, AppState>) -> CmdResult<Option<GraphStatusDto>> {
    with_engine(&state, |e| {
        Ok(e.graph_status().map(|g| {
            let db = |p: f32| {
                if p <= 0.0 {
                    -120.0
                } else {
                    (20.0 * p.log10()).max(-120.0)
                }
            };
            GraphStatusDto {
                latency_ms: g.latency_frames as f64 * 1000.0 / g.sample_rate.max(1) as f64,
                latency_frames: g.latency_frames,
                sample_rate: g.sample_rate,
                stages: g
                    .stages
                    .iter()
                    .map(|s| GraphStageDto {
                        name: s.info.name,
                        in_channels: s.info.in_channels,
                        out_channels: s.info.out_channels,
                        latency_frames: s.info.latency_frames,
                        peak_db: db(s.peak),
                    })
                    .collect(),
            }
        }))
    })
}

/// How the real-time side is doing, from the diagnostics worker, plus the threads the engine runs.
#[tauri::command]
pub async fn engine_health(state: State<'_, AppState>) -> CmdResult<EngineHealthDto> {
    with_engine(&state, |e| {
        let r = e.telemetry().report();
        Ok(EngineHealthDto {
            blocks: r.blocks,
            block_mean_us: r.block_mean_us,
            block_p50_us: r.block_p50_us,
            block_p99_us: r.block_p99_us,
            block_max_us: r.block_max_us,
            deadline_misses: r.deadline_misses,
            underruns: r.underruns,
            underrun_frames: r.underrun_frames,
            graph_swaps: r.swaps,
            swaps_rejected: r.swaps_rejected,
            retire_backlog: r.retire_backlog,
            events_dropped: r.dropped_critical + r.dropped_noncritical,
            device_events: r.device_events,
            threads: vec![
                ThreadDto { name: "wasapi-render", role: "Renders audio. Never allocates, locks, waits or touches files.", real_time: true },
                ThreadDto { name: "decoder", role: "Reads, decodes and resamples the file into a lock-free ring.", real_time: false },
                ThreadDto { name: "controller", role: "Builds chains and parameters, hands them over, frees what the render thread retires.", real_time: false },
                ThreadDto { name: "diagnostics", role: "Collects the counters above. Reports never wait for it.", real_time: false },
                ThreadDto { name: "status-poller", role: "Reads meters and position about 30 times a second for the interface.", real_time: false },
                ThreadDto { name: "wasapi-notify", role: "Listens for device changes.", real_time: false },
                ThreadDto { name: "interface", role: "The window. Receives numbers, never audio.", real_time: false },
            ],
        })
    })
}

// ---------------------------------------------------------------- third-party notices

/// The text of one of the notices installed beside the application (`licenses/`). Only the named files can be read.
#[tauri::command(async)]
pub fn third_party_notice(app: AppHandle, name: String) -> CmdResult<String> {
    let file = match name.as_str() {
        "steam-audio" => "licenses/Steam-Audio-LICENSE.txt",
        "steam-audio-third-party" => "licenses/Steam-Audio-THIRDPARTY.md",
        "hrtf-data" => "licenses/HRTF-DATA.md",
        "all" => "licenses/third-party-notices.md",
        "product" => "NOTICE.md",
        _ => return Err("unknown notice".into()),
    };
    let path = app
        .path()
        .resolve(file, tauri::path::BaseDirectory::Resource)
        .map_err(|e| e.to_string())?;
    std::fs::read_to_string(&path)
        .map_err(|_| format!("The notice {file} was not found next to the application."))
}

// ---------------------------------------------------------------- diagnostics

/// A redacted report for bug reports. Nothing leaves the machine; the UI copies it only on request.
#[tauri::command]
pub async fn diagnostics_report(
    state: State<'_, AppState>,
) -> CmdResult<crate::diagnostics::DiagnosticsReport> {
    let (engine, engine_stats) = with_engine(&state, |e| {
        // the diagnostics worker's own summary: numbers only (block timing, underruns, deadline misses, swaps, drops)
        let stats: Vec<String> = e
            .telemetry()
            .report()
            .to_text()
            .lines()
            .take(10)
            .map(str::to_string)
            .collect();
        Ok((
            e.status().map(|s| crate::diagnostics::EngineSnapshot {
                state: format!("{:?}", s.state).to_lowercase(),
                underruns: s.underruns as u64,
                buffered_ms: s.buffered_ms,
                latency_frames: s.latency_frames,
                stream: s.stream,
                error: s.error,
            }),
            stats,
        ))
    })?;
    let devices = tauri::async_runtime::spawn_blocking(|| {
        audio_output_wasapi::list_devices()
            .map(|v| v.into_iter().map(|d| d.name).collect::<Vec<_>>())
            .unwrap_or_default()
    })
    .await
    .map_err(|e| e.to_string())?;
    let report = crate::diagnostics::DiagnosticsReport {
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        os: crate::diagnostics::windows_version(),
        arch: std::env::consts::ARCH.to_string(),
        cpu_threads: std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
        devices,
        engine,
        log_lines: crate::logging::tail(crate::diagnostics::MAX_LOG_LINES)
            .into_iter()
            .chain(engine_stats)
            .collect(),
    };
    Ok(report.redacted())
}

/// Show the log folder in Explorer.
#[tauri::command(async)]
pub fn open_log_folder() -> CmdResult<()> {
    let dir = crate::logging::dir().ok_or("the log folder is not available")?;
    std::process::Command::new(crate::guard::system_program("explorer.exe"))
        .arg(dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot open the folder: {e}"))
}

// ---------------------------------------------------------------- EQ auto-gain

/// The gain auto-gain applies for these bands, in dB: minus the pink-noise loudness (K-weighted) the EQ adds.
#[tauri::command]
pub async fn eq_auto_gain(bands: Vec<BandDto>) -> CmdResult<f64> {
    let bands: Result<Vec<audio_dsp::EqBand>, String> =
        bands.iter().map(BandDto::to_band).collect();
    Ok(-audio_dsp::eq_loudness_change_db(&bands?, 48000.0))
}

// ---------------------------------------------------------------- spectrum

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpectrumDto {
    pub sample_rate: u32,
    /// Centre frequency of each band, Hz.
    pub freqs: Vec<f32>,
    /// Level of each band in dBFS (a full-scale sine reads 0 dB): the source before processing, and the final output.
    pub pre: Vec<f32>,
    pub post: Vec<f32>,
}

/// The live spectrum of the loaded track, for the EQ display. Empty when nothing is loaded.
#[tauri::command]
pub async fn spectrum(state: State<'_, AppState>) -> CmdResult<Option<SpectrumDto>> {
    with_engine(&state, |e| {
        Ok(e.spectra()
            .filter(|(_, _, rate)| *rate > 0)
            .map(|(pre, post, rate)| SpectrumDto {
                sample_rate: rate,
                freqs: audio_dsp::spectrum::band_centres(rate),
                pre,
                post,
            }))
    })
}

// ---------------------------------------------------------------- A/B comparison

/// Measure what gain makes the raw (unprocessed) version of the loaded programme as loud as the
/// processed one, so an A/B comparison is not decided by loudness. See `ab.rs`.
#[tauri::command]
pub async fn ab_match(
    state: State<'_, AppState>,
    input: String,
    mode: ModeDto,
    params: ParamsDto,
) -> CmdResult<crate::ab::AbMatch> {
    let gp = params.to_params()?;
    let surround = mode.surround_layout().unwrap_or(ChannelLayout::Surround51);
    mode.validate()?;
    let mode = mode.to_mode();
    let cancel = state.export_cancel.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (src, _) = audio_decode::decode_file(Path::new(&input)).map_err(|e| e.to_string())?;
        let layout = output_layout(&mode, &src, surround)?;
        crate::ab::measure_match(&src, mode, layout, gp, &cancel)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The level match for comparing a spatial mode with the original. See `ab.rs`.
#[tauri::command]
pub async fn ab_modes(
    state: State<'_, AppState>,
    path: String,
    mode: ModeDto,
    params: ParamsDto,
) -> CmdResult<crate::ab::AbMatch> {
    let gp = params.to_params()?;
    let surround = mode.surround_layout().unwrap_or(ChannelLayout::Surround51);
    mode.validate()?;
    let mode = mode.to_mode();
    let cancel = state.export_cancel.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (src, _) = audio_decode::decode_file(Path::new(&path)).map_err(|e| e.to_string())?;
        let layout = output_layout(&mode, &src, surround)?;
        let bypass = output_layout(&audio_engine::SpatialMode::Bypass, &src, surround)?;
        crate::ab::measure_mode_match(&src, mode, layout, bypass, gp, &cancel)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------- sessions

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionLoadDto {
    pub session: crate::session::SessionFile,
    /// Queue entries that are no longer on disk.
    pub missing: Vec<String>,
}

// ---------------------------------------------------------------- media

/// Which of these files are not on disk.
#[tauri::command]
pub async fn queue_missing(paths: Vec<String>) -> Vec<String> {
    tauri::async_runtime::spawn_blocking(move || {
        paths
            .into_iter()
            .filter(|p| !Path::new(p).is_file())
            .collect()
    })
    .await
    .unwrap_or_default()
}

/// Look for the missing files of a queue in some folders, by file name, searching below them. Returns what was found.
#[tauri::command]
pub async fn media_relink_search(
    queue: Vec<String>,
    folders: Vec<String>,
) -> CmdResult<Vec<crate::dto::RelinkDto>> {
    tauri::async_runtime::spawn_blocking(move || {
        let wanted: Vec<session_model::media::Wanted> = queue
            .iter()
            .enumerate()
            .filter(|(_, p)| !Path::new(p).is_file())
            .filter_map(|(i, p)| {
                let name = Path::new(p).file_name()?.to_string_lossy().to_string();
                Some(session_model::media::Wanted {
                    key: i.to_string(),
                    file_name: name,
                    size: None,
                    fingerprint: None,
                })
            })
            .collect();
        let folders: Vec<PathBuf> = folders.into_iter().map(PathBuf::from).collect();
        let found = session_model::media::search(&wanted, &folders);
        let mut out: Vec<crate::dto::RelinkDto> = found
            .into_iter()
            .filter_map(|(k, to)| {
                let index: usize = k.parse().ok()?;
                Some(crate::dto::RelinkDto {
                    index,
                    from: queue.get(index)?.clone(),
                    to: to.display().to_string(),
                })
            })
            .collect();
        out.sort_by_key(|r| r.index);
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Make the work portable: copy every file it uses into `Media` in the chosen folder and save a session file beside it that
/// finds them by relative path. The originals are not touched.
/// Refuse to copy a file that is not audio. A session names its media by path, and a session someone else wrote can name any
/// file; collecting a project for carrying elsewhere copies only what a project can actually contain.
pub(crate) fn ensure_audio(path: &Path) -> CmdResult<()> {
    audio_decode::inspect(path).map(|_| ()).map_err(|_| {
        format!(
            "{} is not an audio file, so it is not copied into the project",
            path.display()
        )
    })
}

#[tauri::command]
pub async fn session_consolidate(
    text: String,
    dest: String,
    name: String,
) -> CmdResult<crate::dto::ConsolidateDto> {
    tauri::async_runtime::spawn_blocking(move || {
        let flat = crate::session::parse(&text)?;
        let model = crate::session::to_model(&flat, "consolidated".into())?;
        for src in model
            .media
            .iter()
            .map(|m| m.path.as_str())
            .chain(model.playback.queue.iter().map(String::as_str))
        {
            let p = Path::new(src);
            // a file that is not there is reported as missing by the consolidation itself
            if p.is_file() {
                ensure_audio(p)?;
            }
        }
        let stem: String = name
            .chars()
            .map(|c| {
                if matches!(
                    c,
                    '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0'
                ) {
                    '_'
                } else {
                    c
                }
            })
            .collect();
        let stem = stem.trim().trim_start_matches('.').to_string();
        let stem = if stem.is_empty() {
            "Session".to_string()
        } else {
            stem
        };
        let (file, out, report) =
            session_model::media::consolidate(&model, Path::new(&dest), &stem)?;
        let session = crate::session::flat_from_model(&out)?;
        Ok(crate::dto::ConsolidateDto {
            session_path: file.display().to_string(),
            session,
            copied: report.copied,
            already_there: report.already_there,
            bytes: report.bytes,
            missing: report.missing,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------- backups and templates

fn data_subdir(app: &AppHandle, name: &str) -> CmdResult<PathBuf> {
    app.path()
        .app_data_dir()
        .map(|d| d.join(name))
        .map_err(|e| e.to_string())
}

pub(crate) fn backups_store(app: &AppHandle) -> CmdResult<session_model::backup::Backups> {
    Ok(session_model::backup::Backups::new(data_subdir(
        app, "backups",
    )?))
}

fn templates_store(app: &AppHandle) -> CmdResult<session_model::backup::Templates> {
    Ok(session_model::backup::Templates::new(data_subdir(
        app,
        "templates",
    )?))
}

pub(crate) fn backup_dto(i: session_model::backup::BackupInfo) -> crate::dto::BackupDto {
    crate::dto::BackupDto {
        project: i.project,
        name: i.name,
        version: i.version,
        created: i.created,
        bytes: i.bytes,
        path: i.path.display().to_string(),
    }
}

/// The identity under which "Back up now" keeps versions of the work in the window.
pub(crate) const WORKSPACE_PROJECT: &str = "workspace";

/// Every backup version, newest first.
#[tauri::command]
pub async fn backup_list(app: AppHandle) -> CmdResult<Vec<crate::dto::BackupDto>> {
    let b = backups_store(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        Ok(b.list(None).into_iter().map(backup_dto).collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn backup_delete(app: AppHandle, path: String) -> CmdResult<()> {
    let b = backups_store(&app)?;
    tauri::async_runtime::spawn_blocking(move || b.delete(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn template_list(app: AppHandle) -> CmdResult<Vec<crate::dto::TemplateDto>> {
    let t = templates_store(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        Ok(t.list()
            .into_iter()
            .map(|i| crate::dto::TemplateDto {
                name: i.name,
                modified: i.modified,
                tracks: i.tracks,
            })
            .collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Save the work in the window as a template: its mode, processing, speaker array and HRTF choice, without the queue.
#[tauri::command]
pub async fn template_save(
    app: AppHandle,
    name: String,
    text: String,
    overwrite: bool,
) -> CmdResult<crate::dto::TemplateDto> {
    let t = templates_store(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let flat = crate::session::parse(&text)?;
        let model = crate::session::to_model(&flat, WORKSPACE_PROJECT.into())?;
        let i = t.save(&name, &model, overwrite)?;
        Ok(crate::dto::TemplateDto {
            name: i.name,
            modified: i.modified,
            tracks: i.tracks,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// A new project from a template: its settings, with a new identity and no queue.
#[tauri::command]
pub async fn template_new_project(app: AppHandle, name: String) -> CmdResult<SessionLoadDto> {
    let t = templates_store(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let template = t.load(&name)?;
        let id = format!(
            "p-{:x}-{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
            std::process::id()
        );
        let fresh =
            session_model::backup::new_from_template(&template, &name, &id, "Vyomdhvani 0.1.0");
        let session = crate::session::flat_from_model(&fresh)?;
        Ok(SessionLoadDto {
            session,
            missing: Vec::new(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn template_delete(app: AppHandle, name: String) -> CmdResult<()> {
    let t = templates_store(&app)?;
    tauri::async_runtime::spawn_blocking(move || t.delete(&name))
        .await
        .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------- autosave and recovery

/// Look at what a previous run left behind, and start watching this run. Called once at start-up.
pub fn start_recovery(app: &AppHandle) {
    let state = app.state::<AppState>();
    let Ok(dir) = app.path().app_data_dir().map(|d| d.join("recovery")) else {
        return;
    };
    let r = session_model::recovery::Recovery::new(dir);
    let pending = match r.find() {
        Ok(Some(found)) => match crate::session::flat_from_model(&found.session) {
            Ok(session) => {
                let missing = crate::session::missing_files(&session);
                crate::logging::log(&format!(
                    "recovery: found an autosave from {} (skipped {} damaged)",
                    found.saved_at, found.skipped
                ));
                Some(crate::dto::RecoveryDto {
                    session,
                    missing,
                    saved_at: found.saved_at,
                })
            }
            Err(e) => {
                crate::logging::log(&format!(
                    "recovery: the autosave cannot be opened by this version: {e}"
                ));
                None
            }
        },
        Ok(None) => None,
        Err(e) => {
            crate::logging::log(&format!("recovery: could not look for an autosave: {e}"));
            None
        }
    };
    // an autosave this version cannot open is kept on disk until the next clean exit; nothing is offered
    if pending.is_none() && r.was_interrupted() {
        r.clear_autosaves();
    }
    if let Err(e) = r.begin("workstation", None) {
        crate::logging::log(&format!("recovery: could not start watching: {e}"));
    }
    if let Ok(mut p) = state.pending_recovery.lock() {
        *p = pending;
    };
    if let Ok(mut slot) = state.recovery.lock() {
        *slot = Some(r);
    };
}

/// The application is closing normally: nothing needs recovering.
pub fn end_recovery(app: &AppHandle) {
    let state = app.state::<AppState>();
    if let Ok(slot) = state.recovery.lock() {
        if let Some(r) = slot.as_ref() {
            r.end();
        }
    };
}

/// Work from an interrupted run, if there is some. The interface offers to restore it.
#[tauri::command(async)]
pub fn recovery_pending(state: State<'_, AppState>) -> Option<crate::dto::RecoveryDto> {
    state.pending_recovery.lock().ok().and_then(|p| p.clone())
}

/// The user restored or discarded the recovered work: forget it and clear the autosaves it came from.
#[tauri::command(async)]
pub fn recovery_resolve(state: State<'_, AppState>) {
    if let Ok(mut p) = state.pending_recovery.lock() {
        *p = None;
    }
    if let Ok(slot) = state.recovery.lock() {
        if let Some(r) = slot.as_ref() {
            r.clear_autosaves();
        }
    }
}

/// Write an autosave of the work in progress. The text is validated like a save.
#[tauri::command]
pub async fn autosave_write(text: String, state: State<'_, AppState>) -> CmdResult<()> {
    let flat = crate::session::parse(&text)?;
    let model = crate::session::to_model(&flat, state.autosave_id.clone())?;
    // the recovered work stays on disk until the user has dealt with it
    if state
        .pending_recovery
        .lock()
        .map(|p| p.is_some())
        .unwrap_or(false)
    {
        return Ok(());
    }
    let slot = state
        .recovery
        .lock()
        .map_err(|_| "recovery is busy".to_string())?;
    let r = slot.as_ref().ok_or("recovery is not running")?;
    r.autosave(&model).map(|_| ())
}

// ---------------------------------------------------------------- stems

/// Render the processed output of one file and name its channels, for stem export. The graph is the
/// same one playback and the normal export use; a custom array is rendered the way `export_custom` does.
#[allow(clippy::too_many_arguments)]
pub(crate) fn render_for_stems(
    mut src: AudioBuffer,
    mode: audio_engine::SpatialMode,
    surround: ChannelLayout,
    params: audio_engine::GraphParams,
    custom: Option<&audio_spatial::layout_file::LayoutFile>,
    bass_management: bool,
    wav: WavFormat,
    rate: Option<u32>,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(AudioBuffer, Vec<crate::stems::ChannelInfo>), String> {
    if let Some(r) = rate {
        src = audio_resample::resample_buffer(&src, r)?;
    }
    match custom {
        None => {
            let layout = output_layout(&mode, &src, surround)?;
            let mut cfg = GraphConfig::new(mode);
            cfg.params = params;
            cfg.params.limiter_enabled =
                limiter_has_a_part(&mode, &params, &src, matches!(wav, WavFormat::Float32));
            let out = audio_export::render_offline_ctl(&src, cfg, layout, cancel, &mut |_| {})
                .map_err(|e| e.to_string())?;
            Ok((out, crate::stems::standard_channels(layout)))
        }
        Some(layout) => {
            use audio_spatial::vbap::{limit_true_peak_in_place, render_layout, RenderOptions};
            let ceiling = params
                .limiter_enabled
                .then_some(params.limiter_ceiling_db as f64);
            let mut bed_params = params;
            bed_params.limiter_enabled = false;
            let bed_layout = output_layout(
                &audio_engine::SpatialMode::Bypass,
                &src,
                ChannelLayout::Surround51,
            )?;
            let mut cfg = GraphConfig::new(audio_engine::SpatialMode::Bypass);
            cfg.params = bed_params;
            let bed = audio_export::render_offline_ctl(&src, cfg, bed_layout, cancel, &mut |_| {})
                .map_err(|e| e.to_string())?;
            if cancel.load(Ordering::Acquire) {
                return Err("cancelled".to_string());
            }
            let mut finished = render_layout(
                &bed,
                &layout.speakers,
                &RenderOptions {
                    bass_management,
                    ..Default::default()
                },
            )?;
            drop(bed); // the bed is not needed once it is panned; do not hold it through the limiter
            if let Some(c) = ceiling {
                limit_true_peak_in_place(&mut finished, c);
            }
            let names = crate::stems::array_channels(&layout.speakers, finished.spec.channels);
            Ok((finished, names))
        }
    }
}

/// Export the processed output as one mono WAV per channel plus a manifest, into a new
/// `<name>_stems` folder inside `output_dir`.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn export_stems(
    state: State<'_, AppState>,
    input: String,
    output_dir: String,
    mode: ModeDto,
    params: ParamsDto,
    bits: String,
    rate: Option<u32>,
    overwrite: bool,
    layout: Option<String>,
    layout_bass_management: Option<bool>,
) -> CmdResult<crate::stems::StemSet> {
    let wav = match OutFormat::parse(&bits)? {
        OutFormat::Wav(f) => f,
        OutFormat::Flac(_) => return Err("stems are written as WAV".into()),
    };
    let custom = match layout.as_deref() {
        Some(text) => {
            let l = audio_spatial::layout_file::parse_layout(text)?;
            if !l
                .speakers
                .iter()
                .any(|s| s.role == audio_spatial::vbap::Role::Main)
            {
                return Err("the layout needs at least one main speaker".into());
            }
            Some(l)
        }
        None => None,
    };
    let gp = params.to_params()?;
    let surround = mode.surround_layout().unwrap_or(ChannelLayout::Surround51);
    let mode_name = format!("{:?}", mode)
        .split(|c: char| !c.is_alphanumeric())
        .next()
        .unwrap_or("")
        .to_string();
    mode.validate()?;
    let mode = mode.to_mode();
    let mix = studio_mix(&state, std::iter::once(&input))?;
    if state.export_running.swap(true, Ordering::AcqRel) {
        return Err("an export is already running".into());
    }
    state.export_cancel.store(false, Ordering::Release);
    let cancel = state.export_cancel.clone();
    let running = state.export_running.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let inp = PathBuf::from(&input);
        let base = match &mix {
            Some(m) => m.file_name(),
            None => inp
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "export".into()),
        };
        let src = match &mix {
            Some(m) => m.render(&cancel, &mut |_| {})?,
            None => {
                audio_decode::decode_file(&inp)
                    .map_err(|e| e.to_string())?
                    .0
            }
        };
        let dir = PathBuf::from(&output_dir).join(format!(
            "{}_stems",
            crate::stems::file_safe(&base, "export")
        ));
        let ceiling = gp.limiter_enabled.then_some(gp.limiter_ceiling_db);
        let (rendered, channels) = render_for_stems(
            src,
            mode,
            surround,
            gp,
            custom.as_ref(),
            layout_bass_management.unwrap_or(false),
            wav,
            rate,
            &cancel,
        )?;
        let processing = serde_json::json!({
            "mode": if custom.is_some() { "custom speaker array".to_string() } else { mode_name },
            "arrayName": custom.as_ref().map(|l| l.name.clone()),
            "limiterCeilingDb": ceiling,
        });
        crate::stems::write_stems(
            &dir, &base, &rendered, &channels, wav, overwrite, &input, processing,
        )
    })
    .await
    .map_err(|e| e.to_string());
    running.store(false, Ordering::Release);
    result?
}

/// Assemble stems into one multichannel file next to them and return its path; the app then opens it like
/// any other track. `paths` is one `stems.json` or the mono stem files in channel order.
#[tauri::command]
pub async fn import_stems(paths: Vec<String>) -> CmdResult<crate::stems::StemImport> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::stems::import(&paths.iter().map(PathBuf::from).collect::<Vec<_>>())
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------- transport

#[tauri::command]
pub async fn load_track(state: State<'_, AppState>, path: String) -> CmdResult<TrackDto> {
    with_engine(&state, |e| {
        e.load(Path::new(&path)).map(|t| TrackDto::from(&t))
    })
}

/// Let go of the loaded file or timeline, as before anything was opened.
#[tauri::command]
pub async fn unload_track(state: State<'_, AppState>) -> CmdResult<()> {
    with_engine(&state, |e| {
        e.unload();
        Ok(())
    })
}

#[tauri::command]
pub async fn play(state: State<'_, AppState>) -> CmdResult<()> {
    with_engine(&state, |e| e.play())
}

#[tauri::command]
pub async fn pause(state: State<'_, AppState>) -> CmdResult<()> {
    with_engine(&state, |e| e.pause())
}

#[tauri::command]
pub async fn stop(state: State<'_, AppState>) -> CmdResult<()> {
    with_engine(&state, |e| e.stop())
}

#[tauri::command]
pub async fn seek(state: State<'_, AppState>, secs: f64) -> CmdResult<()> {
    with_engine(&state, |e| e.seek(secs))
}

/// (Re)bind the system-volume control to an output (`None` = the Windows default) and tell the UI.
pub fn reopen_volume(app: &AppHandle, selector: Option<String>) {
    let handle = app.clone();
    let ctl = audio_output_wasapi::open_volume(selector.as_deref(), move |s| {
        crate::logging::log(&format!(
            "system volume event: {:.0}% muted={}",
            s.volume * 100.0,
            s.muted
        ));
        let _ = handle.emit(
            "system-volume",
            VolumeDto {
                volume: s.volume,
                muted: s.muted,
            },
        );
    });
    let initial = ctl.as_ref().ok().and_then(|c| c.get().ok());
    if let Err(e) = &ctl {
        crate::logging::log(&format!("system volume unavailable for this output: {e}"));
    }
    if let Ok(mut slot) = app.state::<AppState>().volume.lock() {
        *slot = ctl.ok(); // dropping the previous controller unregisters its notifications
    }
    if let Some(s) = initial {
        let _ = app.emit(
            "system-volume",
            VolumeDto {
                volume: s.volume,
                muted: s.muted,
            },
        );
    }
}

/// Current Windows volume and mute of the selected output, or `None` if it has no volume control.
#[tauri::command]
pub fn get_system_volume(state: State<'_, AppState>) -> Option<VolumeDto> {
    let slot = state.volume.lock().ok()?;
    slot.as_ref()?.get().ok().map(|s| VolumeDto {
        volume: s.volume,
        muted: s.muted,
    })
}

#[tauri::command]
pub fn set_system_volume(state: State<'_, AppState>, volume: f32) -> CmdResult<()> {
    let slot = state
        .volume
        .lock()
        .map_err(|_| "volume lock poisoned".to_string())?;
    slot.as_ref()
        .ok_or("this output has no system volume control")?
        .set_volume(volume)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_system_mute(state: State<'_, AppState>, muted: bool) -> CmdResult<()> {
    let slot = state
        .volume
        .lock()
        .map_err(|_| "volume lock poisoned".to_string())?;
    slot.as_ref()
        .ok_or("this output has no system volume control")?
        .set_mute(muted)
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- processing

#[tauri::command]
pub async fn set_mode(state: State<'_, AppState>, mode: ModeDto) -> CmdResult<Option<TrackDto>> {
    with_engine(&state, |e| {
        if let Some(layout) = mode.surround_layout() {
            e.set_surround_layout(layout)?; // 5.1 or 7.1, chosen explicitly in the UI
        }
        mode.validate()?;
        e.set_mode(mode.to_mode())?;
        Ok(e.track().map(TrackDto::from))
    })
}

#[tauri::command]
pub async fn set_output(state: State<'_, AppState>, layout: String) -> CmdResult<Option<TrackDto>> {
    let l = parse_layout(&layout)?;
    with_engine(&state, |e| {
        e.set_output(l)?;
        Ok(e.track().map(TrackDto::from))
    })
}

#[tauri::command]
pub async fn set_params(state: State<'_, AppState>, params: ParamsDto) -> CmdResult<()> {
    let p = params.to_params()?;
    with_engine(&state, |e| e.set_params(p))
}

/// Listening checks: `check` is "off", "mono", "left", "right" or "swap"; `solo` and `mute` have bit `n` for channel `n`.
#[tauri::command]
pub async fn set_monitor(
    state: State<'_, AppState>,
    check: String,
    solo: u16,
    mute: u16,
) -> CmdResult<()> {
    use audio_engine::MonitorCheck as C;
    let check = match check.as_str() {
        "off" => C::Off,
        "mono" => C::Mono,
        "left" => C::Left,
        "right" => C::Right,
        "swap" => C::Swap,
        o => return Err(format!("unknown check '{o}'")),
    };
    with_engine(&state, |e| {
        e.set_monitor(audio_engine::Monitor { check, solo, mute })
    })
}

/// The level, delay and polarity of each speaker of the output, for listening only.
#[tauri::command]
pub async fn set_speakers(
    state: State<'_, AppState>,
    level_db: f32,
    speakers: Vec<SpeakerDto>,
) -> CmdResult<()> {
    let s = to_speakers(level_db, &speakers)?;
    with_engine(&state, |e| e.set_speakers(s))
}

/// Magnitude response (dB) of the EQ at `points` log-spaced frequencies from 20 Hz to 20 kHz.
/// Uses the same coefficient code as the audio path, so the plotted curve is the real curve.
#[tauri::command(async)]
pub fn eq_response(bands: Vec<BandDto>, points: usize, sample_rate: u32) -> CmdResult<Vec<f32>> {
    let rate = sample_rate.clamp(8000, 384_000) as f64;
    let coeffs: Vec<BiquadCoeffs> = bands
        .iter()
        .filter(|b| b.gain_db.abs() >= 1e-6)
        .map(|b| {
            let band = b.to_band()?;
            Ok(match band.kind {
                audio_dsp::BandKind::Peaking => {
                    BiquadCoeffs::peaking(rate, band.freq, band.gain_db, band.q)
                }
                audio_dsp::BandKind::LowShelf => {
                    BiquadCoeffs::low_shelf(rate, band.freq, band.gain_db, band.q)
                }
                audio_dsp::BandKind::HighShelf => {
                    BiquadCoeffs::high_shelf(rate, band.freq, band.gain_db, band.q)
                }
                audio_dsp::BandKind::BandPass => BiquadCoeffs::bandpass(rate, band.freq, band.q),
            })
        })
        .collect::<CmdResult<_>>()?;
    let n = points.clamp(2, 4096);
    Ok((0..n)
        .map(|i| {
            let f = 20.0 * (1000.0f64).powf(i as f64 / (n - 1) as f64);
            let mag: f64 = coeffs.iter().map(|c| c.magnitude_at(rate, f)).product();
            (20.0 * mag.max(1e-9).log10()) as f32
        })
        .collect())
}

// ---------------------------------------------------------------- analysis

/// Min/max waveform summary: `bins` pairs flattened as [min0, max0, min1, max1, ...].
#[tauri::command]
pub async fn waveform(path: String, bins: usize) -> CmdResult<Vec<f32>> {
    tauri::async_runtime::spawn_blocking(move || {
        let (buf, _) = audio_decode::decode_file(Path::new(&path)).map_err(|e| e.to_string())?;
        let ch = buf.spec.channels;
        let frames = buf.frames();
        let bins = bins.clamp(16, 4096).min(frames.max(1));
        let mut out = Vec::with_capacity(bins * 2);
        for b in 0..bins {
            let (from, to) = (
                b * frames / bins,
                ((b + 1) * frames / bins)
                    .max(b * frames / bins + 1)
                    .min(frames),
            );
            let (mut lo, mut hi) = (0.0f32, 0.0f32);
            for f in from..to {
                let m = buf.samples[f * ch..f * ch + ch].iter().sum::<f32>() / ch as f32;
                lo = lo.min(m);
                hi = hi.max(m);
            }
            out.push(lo);
            out.push(hi);
        }
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn analyze_file(path: String) -> CmdResult<AnalysisDto> {
    tauri::async_runtime::spawn_blocking(move || {
        let (buf, _) = audio_decode::decode_file(Path::new(&path)).map_err(|e| e.to_string())?;
        Ok(analysis(&buf))
    })
    .await
    .map_err(|e| e.to_string())?
}

fn analysis(buf: &AudioBuffer) -> AnalysisDto {
    let m = diag::measure(buf);
    let tp = diag::true_peak(buf);
    let l = audio_analysis::measure_loudness(buf);
    let names: Vec<&str> = buf
        .spec
        .layout
        .map(|l| l.positions().iter().map(|p| p.short_name()).collect())
        .unwrap_or_default();
    let checks = audio_analysis::measure_checks(buf);
    let series: Vec<f32> = {
        let s = &l.momentary_series;
        let step = (s.len() / 600).max(1);
        s.iter()
            .step_by(step)
            .map(|v| {
                if v.is_finite() {
                    (*v as f32).max(-70.0)
                } else {
                    -70.0
                }
            })
            .collect()
    };
    AnalysisDto {
        checks: ChecksDto {
            crest_factor_db: checks.crest_factor_db,
            dc_offset: checks.dc_offset,
            silence: checks
                .silence
                .iter()
                .map(|s| SilenceDto {
                    start_secs: s.start_secs,
                    end_secs: s.end_secs,
                })
                .collect(),
            leading_silence_secs: checks.leading_silence_secs,
            trailing_silence_secs: checks.trailing_silence_secs,
            balance_db: checks.balance_db,
            clipped_samples: checks.clipped_samples,
        },
        loudness_series: series,
        frames: m.frames,
        duration_secs: buf.duration_secs(),
        non_finite: m.non_finite,
        lr_correlation: (buf.spec.channels == 2).then(|| diag::correlation(buf, 0, 1)),
        channels: m
            .channels
            .iter()
            .zip(&tp)
            .enumerate()
            .map(|(i, (c, t))| ChannelMetricsDto {
                name: names
                    .get(i)
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("ch{}", i + 1)),
                rms_db: diag::dbfs(c.rms).max(-120.0),
                peak_db: diag::dbfs(c.peak).max(-120.0),
                true_peak_db: diag::dbfs(*t).max(-120.0),
                dc: c.dc,
            })
            .collect(),
        loudness: LoudnessDto {
            integrated_lufs: l.integrated,
            range_lu: l.range_lu,
            momentary_max_lufs: l.momentary_max,
            short_term_max_lufs: l.short_term_max,
            true_peak_dbtp: l.true_peak_dbtp.max(-120.0),
        },
    }
}

// ---------------------------------------------------------------- export

#[derive(Clone, Copy)]
enum OutFormat {
    Wav(WavFormat),
    Flac(FlacBits),
}

impl OutFormat {
    fn parse(s: &str) -> Result<Self, String> {
        Ok(match s {
            "pcm16" => Self::Wav(WavFormat::Pcm16),
            "pcm24" => Self::Wav(WavFormat::Pcm24),
            "pcm32" => Self::Wav(WavFormat::Pcm32),
            "float32" => Self::Wav(WavFormat::Float32),
            "flac16" => Self::Flac(FlacBits::B16),
            "flac24" => Self::Flac(FlacBits::B24),
            o => return Err(format!("unknown format '{o}'")),
        })
    }
    fn extension(self) -> &'static str {
        match self {
            Self::Wav(_) => "wav",
            Self::Flac(_) => "flac",
        }
    }
}

fn mode_suffix(m: &audio_engine::SpatialMode, surround: ChannelLayout) -> &'static str {
    use audio_engine::SpatialMode as M;
    match m {
        M::Bypass => "_proc",
        M::Orbit(_) => "_orbit",
        M::Upmix(_) => {
            if surround == ChannelLayout::Surround71 {
                "_7.1"
            } else if surround == ChannelLayout::Stereo {
                "_stereo"
            } else {
                "_5.1"
            }
        }
        M::BinauralOrbit(_) => "_hrtf-orbit",
        M::VirtualSurround(_) => "_virtual-5.1",
        M::VirtualSurround71(_) => "_virtual-7.1",
        M::Space3d(p) => match p.target {
            ChannelLayout::Stereo => "_3d-hp",
            ChannelLayout::Surround71 => "_3d-7.1",
            ChannelLayout::Surround714 => "_3d-7.1.4",
            _ => "_3d-5.1",
        },
        M::Objects(p) => match p.target {
            ChannelLayout::Stereo => "_objects-hp",
            ChannelLayout::Surround71 => "_objects-7.1",
            _ => "_objects-5.1",
        },
    }
}

fn output_layout(
    mode: &audio_engine::SpatialMode,
    src: &AudioBuffer,
    surround: ChannelLayout,
) -> Result<ChannelLayout, String> {
    use audio_engine::SpatialMode as M;
    Ok(match mode {
        M::Bypass => {
            if src.spec.channels > 2 {
                src.spec
                    .layout
                    .ok_or("source has no known channel layout")?
            } else {
                ChannelLayout::Stereo
            }
        }
        M::Orbit(_) | M::BinauralOrbit(_) | M::VirtualSurround(_) | M::VirtualSurround71(_) => {
            ChannelLayout::Stereo
        }
        M::Upmix(_) => surround,
        M::Objects(p) => p.target,
        M::Space3d(p) => p.target,
    })
}

/// Nothing in the chain changes the audio: no spatial mode, gain, EQ or effect, and the limiter is where it stands by default.
/// Such an export is a copy, so the limiter that guards processed audio is left out of it. A ceiling the user chose is kept.
fn chain_is_untouched(mode: &audio_engine::SpatialMode, p: &audio_engine::GraphParams) -> bool {
    let default = audio_engine::GraphParams::default();
    matches!(mode, audio_engine::SpatialMode::Bypass)
        && p.gain_db == 0.0
        && p.eq
            .bands
            .iter()
            .take(p.eq.count)
            .all(|b| b.gain_db.abs() < 1e-6 && b.kind != audio_dsp::BandKind::BandPass)
        && !p.fx.any_enabled()
        && !p.bass_management
        && p.limiter_ceiling_db == default.limiter_ceiling_db
}

/// Whether the limiter runs. An untouched copy goes without it, unless a whole-number format would clip: those cannot hold a sample
/// past full scale, and a lossy file can decode to one or a mix add up to one.
fn limiter_has_a_part(
    mode: &audio_engine::SpatialMode,
    params: &audio_engine::GraphParams,
    src: &AudioBuffer,
    float: bool,
) -> bool {
    let fits = || float || src.samples.iter().all(|s| s.abs() <= 1.0);
    params.limiter_enabled && !(chain_is_untouched(mode, params) && fits())
}

/// Render and write one file. `progress` receives 0..1 for this file.
#[allow(clippy::too_many_arguments)]
fn export_one(
    input: &Path,
    output: &Path,
    mode: audio_engine::SpatialMode,
    surround: ChannelLayout,
    params: audio_engine::GraphParams,
    format: OutFormat,
    rate: Option<u32>,
    overwrite: bool,
    cancel: &std::sync::atomic::AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<ExportResultDto, String> {
    if input == output {
        return Err("refusing to write over the source file".to_string());
    }
    let (src, _) = audio_decode::decode_file(input).map_err(|e| e.to_string())?;
    progress(0.05);
    let named = input.display().to_string();
    export_audio(
        src, named, output, mode, surround, params, format, rate, overwrite, cancel, progress,
    )
}

/// Render audio that is already in memory, a decoded file or the Studio's mix, and write one file.
#[allow(clippy::too_many_arguments)]
fn export_audio(
    mut src: AudioBuffer,
    named: String,
    output: &Path,
    mode: audio_engine::SpatialMode,
    surround: ChannelLayout,
    params: audio_engine::GraphParams,
    format: OutFormat,
    rate: Option<u32>,
    overwrite: bool,
    cancel: &std::sync::atomic::AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<ExportResultDto, String> {
    if let Some(r) = rate {
        src = audio_resample::resample_buffer(&src, r)?;
    }
    progress(0.10);
    let layout = output_layout(&mode, &src, surround)?;
    let mut cfg = GraphConfig::new(mode);
    cfg.params = params;
    cfg.params.limiter_enabled = limiter_has_a_part(
        &mode,
        &params,
        &src,
        matches!(format, OutFormat::Wav(WavFormat::Float32)),
    );
    let limited = cfg.params.limiter_enabled;
    let out = audio_export::render_offline_ctl(&src, cfg, layout, cancel, &mut |p| {
        progress(0.10 + p * 0.80)
    })
    .map_err(|e| e.to_string())?;
    let tp = diag::true_peak(&out).into_iter().fold(0.0f64, f64::max);
    let loud = audio_analysis::measure_loudness(&out);
    let (channels, sample_rate, bits, is_float, mask, frames) = match format {
        OutFormat::Wav(f) => {
            let i = write_wav(output, &out, f, overwrite).map_err(|e| e.to_string())?;
            (
                i.channels,
                i.sample_rate,
                i.bits,
                i.is_float,
                i.channel_mask,
                i.frames,
            )
        }
        OutFormat::Flac(b) => {
            let i =
                audio_export::write_flac(output, &out, b, overwrite).map_err(|e| e.to_string())?;
            (
                i.channels,
                i.sample_rate,
                i.bits,
                false,
                layout.win_channel_mask(),
                i.frames,
            )
        }
    };
    progress(1.0);
    Ok(ExportResultDto {
        input: named,
        output: output.display().to_string(),
        ok: true,
        error: None,
        channels,
        sample_rate,
        bits,
        is_float,
        channel_mask: mask,
        frames,
        duration_secs: frames as f64 / sample_rate as f64,
        true_peak_db: diag::dbfs(tp).max(-120.0),
        sample_peak_db: loud.sample_peak_dbfs.max(-120.0),
        integrated_lufs: loud.integrated,
        loudness_range_lu: loud.range_lu,
        limited,
    })
}

/// Export to a custom speaker array: the processing graph (EQ, effects, gain) runs on the source, the
/// result is panned to the layout's speakers with per-speaker trim and delay, and a final true-peak
/// limiter holds the ceiling at the speakers. The file is a WAV with the array's channel count and no
/// standard speaker mask ("direct out", numbered by output). Loudness is not reported: BS.1770 weighting
/// is defined for standard layouts, not arbitrary arrays.
#[allow(clippy::too_many_arguments)]
fn export_custom(
    input: &Path,
    output: &Path,
    layout: &audio_spatial::layout_file::LayoutFile,
    bass_management: bool,
    params: audio_engine::GraphParams,
    format: OutFormat,
    rate: Option<u32>,
    overwrite: bool,
    cancel: &std::sync::atomic::AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<ExportResultDto, String> {
    if input == output {
        return Err("refusing to write over the source file".to_string());
    }
    let OutFormat::Wav(wav) = format else {
        return Err("FLAC cannot carry a custom speaker array (8 channels, standard layouts only); choose WAV".to_string());
    };
    let (src, _) = audio_decode::decode_file(input).map_err(|e| e.to_string())?;
    progress(0.05);
    let named = input.display().to_string();
    export_audio_custom(
        src,
        None,
        named,
        output,
        layout,
        bass_management,
        params,
        wav,
        rate,
        overwrite,
        cancel,
        progress,
    )
}

#[allow(clippy::too_many_arguments)]
fn export_audio_custom(
    mut src: AudioBuffer,
    // what is already meant for each main speaker, besides what is in `src`
    mut feeds: Option<AudioBuffer>,
    named: String,
    output: &Path,
    layout: &audio_spatial::layout_file::LayoutFile,
    bass_management: bool,
    params: audio_engine::GraphParams,
    wav: WavFormat,
    rate: Option<u32>,
    overwrite: bool,
    cancel: &std::sync::atomic::AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<ExportResultDto, String> {
    use audio_spatial::vbap::{limit_true_peak_in_place, render_layout_with, RenderOptions};
    if let Some(r) = rate {
        src = audio_resample::resample_buffer(&src, r)?;
        feeds = match feeds {
            Some(f) => Some(audio_resample::resample_buffer(&f, r)?),
            None => None,
        };
    }
    progress(0.10);
    // The limiter moves to the end of the chain: panning sums correlated channels after it would have run.
    let ceiling = params
        .limiter_enabled
        .then_some(params.limiter_ceiling_db as f64);
    let mut bed_params = params;
    bed_params.limiter_enabled = false;
    let bed_layout = output_layout(
        &audio_engine::SpatialMode::Bypass,
        &src,
        ChannelLayout::Surround51,
    )?;
    let mut cfg = GraphConfig::new(audio_engine::SpatialMode::Bypass);
    cfg.params = bed_params;
    let bed = audio_export::render_offline_ctl(&src, cfg, bed_layout, cancel, &mut |p| {
        progress(0.10 + p * 0.55)
    })
    .map_err(|e| e.to_string())?;
    if cancel.load(Ordering::Acquire) {
        return Err("cancelled".to_string());
    }
    if let Some(f) = &mut feeds {
        through_the_chain(f, &bed_params, cancel)?;
    }
    let mut finished = render_layout_with(
        &bed,
        feeds.as_ref().map(|f| f.samples.as_slice()),
        &layout.speakers,
        &RenderOptions {
            bass_management,
            ..Default::default()
        },
    )?;
    drop(feeds);
    drop(bed); // the bed is not needed once it is panned; do not hold it through the limiter
    progress(0.75);
    if let Some(c) = ceiling {
        limit_true_peak_in_place(&mut finished, c);
    }
    progress(0.85);
    let tp = diag::true_peak(&finished)
        .into_iter()
        .fold(0.0f64, f64::max);
    let sample_peak = finished.samples.iter().fold(0.0f32, |m, x| m.max(x.abs())) as f64;
    let info = audio_export::write_wav_custom(output, &finished, wav, 0, overwrite)
        .map_err(|e| e.to_string())?;
    progress(1.0);
    Ok(ExportResultDto {
        input: named,
        output: output.display().to_string(),
        ok: true,
        error: None,
        channels: info.channels,
        sample_rate: info.sample_rate,
        bits: info.bits,
        is_float: info.is_float,
        channel_mask: info.channel_mask,
        frames: info.frames,
        duration_secs: info.frames as f64 / info.sample_rate as f64,
        true_peak_db: diag::dbfs(tp).max(-120.0),
        sample_peak_db: diag::dbfs(sample_peak).max(-120.0),
        integrated_lufs: None,
        loudness_range_lu: None,
        limited: ceiling.is_some(),
    })
}

/// The level and the equaliser of the chain on any number of channels, two at a time: both do the same to every channel. Effects are
/// not for this, since they answer to all channels together.
fn through_the_chain(
    buf: &mut AudioBuffer,
    params: &audio_engine::GraphParams,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    let n = buf.spec.channels;
    let mut params = *params;
    params.eq_own = audio_engine::GraphParams::default().eq_own;
    for c in (0..n).step_by(2) {
        let second = (c + 1).min(n - 1);
        let mut two = AudioBuffer::new(audio_types::AudioSpec::new(
            buf.spec.sample_rate,
            ChannelLayout::Stereo,
        ));
        two.samples = (buf.samples.chunks_exact(n))
            .flat_map(|f| [f[c], f[second]])
            .collect();
        let mut cfg = GraphConfig::new(audio_engine::SpatialMode::Bypass);
        cfg.params = params;
        let out =
            audio_export::render_offline_ctl(&two, cfg, ChannelLayout::Stereo, cancel, &mut |_| {})
                .map_err(|e| e.to_string())?;
        for (f, o) in buf
            .samples
            .chunks_exact_mut(n)
            .zip(out.samples.chunks_exact(2))
        {
            f[c] = o[0];
            f[second] = o[1];
        }
    }
    Ok(())
}

/// Render the Studio's mix and write it, through the same steps as a file. A mix has no name on disk: the report shows the session's.
#[allow(clippy::too_many_arguments)]
fn export_mix(
    mix: &crate::studio::Mix,
    output: &Path,
    custom: Option<&audio_spatial::layout_file::LayoutFile>,
    bass_management: bool,
    mode: audio_engine::SpatialMode,
    surround: ChannelLayout,
    params: audio_engine::GraphParams,
    format: OutFormat,
    rate: Option<u32>,
    overwrite: bool,
    cancel: &std::sync::atomic::AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<ExportResultDto, String> {
    if mix.reads(output) {
        return Err("refusing to write over a file the session uses".to_string());
    }
    let mut first = |p: f32| progress(p * 0.5);
    let places = mix.has_places();
    let mut mode = mode;
    let mut feeds = None;
    let src = match custom {
        // straight onto the array; effects need channels they know, so with them it goes by way of 7.1.4
        Some(l) if places && params.fx == audio_engine::GraphParams::default().fx => {
            use audio_spatial::vbap::Role;
            let mut dirs: Vec<_> = (l.speakers.iter())
                .filter(|s| s.role == Role::Main)
                .map(|s| Some((s.azimuth_deg, s.elevation_deg)))
                .collect();
            let n = dirs.len();
            dirs.extend([None, None]);
            let all = mix.render_on(&dirs, [n, n + 1], cancel, &mut first)?;
            let mut rest = AudioBuffer::new(audio_types::AudioSpec::new(
                mix.sample_rate(),
                ChannelLayout::Stereo,
            ));
            rest.samples = all
                .chunks_exact(n + 2)
                .flat_map(|f| [f[n], f[n + 1]])
                .collect();
            feeds = Some(AudioBuffer {
                spec: audio_types::AudioSpec {
                    sample_rate: mix.sample_rate(),
                    channels: n,
                    layout: None,
                },
                samples: (all.chunks_exact(n + 2))
                    .flat_map(|f| &f[..n])
                    .copied()
                    .collect(),
            });
            rest
        }
        Some(_) if places => mix.render_for(ChannelLayout::Surround714, cancel, &mut first)?,
        None if places && matches!(mode, audio_engine::SpatialMode::Upmix(_)) => {
            // everything has its speakers already
            mode = audio_engine::SpatialMode::Bypass;
            mix.render_for(surround, cancel, &mut first)?
        }
        _ => mix.render(cancel, &mut first)?,
    };
    let named = mix.file_name();
    let rest = &mut |p: f32| progress(0.5 + p * 0.5);
    match (custom, format) {
        (None, _) => export_audio(
            src, named, output, mode, surround, params, format, rate, overwrite, cancel, rest,
        ),
        (Some(l), OutFormat::Wav(wav)) => export_audio_custom(
            src,
            feeds,
            named,
            output,
            l,
            bass_management,
            params,
            wav,
            rate,
            overwrite,
            cancel,
            rest,
        ),
        _ => Err("FLAC cannot carry a custom speaker array; choose WAV".to_string()),
    }
}

/// Export one or many files. With a single input and `output_file` the exact path is used;
/// otherwise each result goes to `output_dir` as `<name><suffix>.<ext>`. Progress is reported on
/// the `export-progress` event; `cancel_export` stops at the next block boundary. A failing file
/// does not stop the batch.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn export_batch(
    app: AppHandle,
    state: State<'_, AppState>,
    inputs: Vec<String>,
    output_dir: Option<String>,
    output_file: Option<String>,
    mode: ModeDto,
    params: ParamsDto,
    format: String,
    rate: Option<u32>,
    overwrite: bool,
    layout: Option<String>,
    layout_bass_management: Option<bool>,
) -> CmdResult<()> {
    if inputs.is_empty() {
        return Err("no input files".into());
    }
    // A custom speaker layout replaces the spatial mode for this export.
    let custom = match layout.as_deref() {
        Some(text) => {
            let l = audio_spatial::layout_file::parse_layout(text)?;
            if !l
                .speakers
                .iter()
                .any(|s| s.role == audio_spatial::vbap::Role::Main)
            {
                return Err("the layout needs at least one main speaker".into());
            }
            Some(l)
        }
        None => None,
    };
    let custom_bass = layout_bass_management.unwrap_or(false);
    if inputs.len() > 1 && output_dir.is_none() {
        return Err("a batch needs an output folder".into());
    }
    if inputs.len() == 1 && output_file.is_none() && output_dir.is_none() {
        return Err("choose where to save the export".into());
    }
    let fmt = OutFormat::parse(&format)?;
    let gp = params.to_params()?;
    let surround = mode.export_layout().unwrap_or(ChannelLayout::Surround51);
    mode.validate()?;
    let mode = mode.to_mode();
    // the mix is taken now, as it is heard at this moment; what is edited after this is not in it
    let mix = studio_mix(&state, inputs.iter())?;
    if surround == ChannelLayout::Surround714
        && custom.is_none()
        && !(inputs.iter().all(|i| i == crate::studio::MIX_INPUT)
            && mix.as_ref().is_some_and(|m| m.has_places()))
    {
        return Err("The 7.1.4 render is for a Studio mix with channels in the room".into());
    }
    if state.export_running.swap(true, Ordering::AcqRel) {
        return Err("an export is already running".into());
    }
    state.export_cancel.store(false, Ordering::Release);
    let cancel = state.export_cancel.clone();
    let running = state.export_running.clone();

    std::thread::spawn(move || {
        let count = inputs.len();
        let mut results: Vec<ExportResultDto> = Vec::with_capacity(count);
        let mut cancelled = false;
        let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
        for (i, input) in inputs.iter().enumerate() {
            let inp = PathBuf::from(input);
            let mix = mix.as_ref().filter(|_| input == crate::studio::MIX_INPUT);
            let name = match mix {
                Some(m) => m.file_name(),
                None => inp
                    .file_stem()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "export".into()),
            };
            let out = match (&output_file, &output_dir) {
                (Some(f), _) if count == 1 => PathBuf::from(f),
                (_, Some(d)) => match &custom {
                    Some(l) => PathBuf::from(d).join(format!(
                        "{name}_array-{}ch.{}",
                        l.speakers
                            .iter()
                            .map(|s| s.output)
                            .max()
                            .map_or(0, |m| m + 1),
                        fmt.extension()
                    )),
                    None => PathBuf::from(d).join(format!(
                        "{name}{}.{}",
                        match (mix, &mode) {
                            (Some(_), audio_engine::SpatialMode::Bypass) => "",
                            _ => mode_suffix(&mode, surround),
                        },
                        fmt.extension()
                    )),
                },
                _ => unreachable!("validated above"),
            };
            let emit = |app: &AppHandle,
                        fraction: f32,
                        state: &'static str,
                        results: &[ExportResultDto]| {
                let _ = app.emit(
                    "export-progress",
                    ExportProgressDto {
                        state,
                        job_index: i,
                        job_count: count,
                        file: name.clone(),
                        fraction: (i as f32 + fraction) / count as f32,
                        results: results.to_vec(),
                    },
                );
            };
            let mut on_progress = |p: f32| {
                if last_emit.elapsed() > std::time::Duration::from_millis(60) {
                    last_emit = std::time::Instant::now();
                    emit(&app, p, "running", &results);
                }
            };
            let r = match (mix, &custom) {
                (Some(m), l) => export_mix(
                    m,
                    &out,
                    l.as_ref(),
                    custom_bass,
                    mode,
                    surround,
                    gp,
                    fmt,
                    rate,
                    overwrite,
                    &cancel,
                    &mut on_progress,
                ),
                (None, Some(l)) => export_custom(
                    &inp,
                    &out,
                    l,
                    custom_bass,
                    gp,
                    fmt,
                    rate,
                    overwrite,
                    &cancel,
                    &mut on_progress,
                ),
                (None, None) => export_one(
                    &inp,
                    &out,
                    mode,
                    surround,
                    gp,
                    fmt,
                    rate,
                    overwrite,
                    &cancel,
                    &mut on_progress,
                ),
            };
            match r {
                Ok(item) => results.push(item),
                Err(e) if e.contains("cancelled") => {
                    cancelled = true;
                    break;
                }
                Err(e) => {
                    crate::logging::log(&format!("export failed: {e}"));
                    let named = if mix.is_some() { &name } else { input };
                    results.push(ExportResultDto::failed(named, &out, e))
                }
            }
            emit(&app, 1.0, "running", &results);
        }
        running.store(false, Ordering::Release);
        let _ = app.emit(
            "export-progress",
            ExportProgressDto {
                state: if cancelled { "cancelled" } else { "done" },
                job_index: results.len().min(count.saturating_sub(1)),
                job_count: count,
                file: String::new(),
                fraction: if cancelled {
                    results.len() as f32 / count as f32
                } else {
                    1.0
                },
                results,
            },
        );
    });
    Ok(())
}

/// The Studio's mix, when an export asks for it.
fn studio_mix<'a>(
    state: &AppState,
    mut inputs: impl Iterator<Item = &'a String>,
) -> CmdResult<Option<crate::studio::Mix>> {
    if !inputs.any(|i| i == crate::studio::MIX_INPUT) {
        return Ok(None);
    }
    let studio = state.studio.lock().unwrap_or_else(|e| e.into_inner());
    studio.mix().map(Some)
}

#[tauri::command]
pub fn cancel_export(state: State<'_, AppState>) {
    state.export_cancel.store(true, Ordering::Release);
}

// ---------------------------------------------------------------- channel test

#[tauri::command]
pub async fn start_channel_test(
    app: AppHandle,
    state: State<'_, AppState>,
    layout: String,
    device: Option<String>,
    channel: Option<usize>,
    noise: Option<Vec<SpeakerDto>>,
) -> CmdResult<()> {
    let layout = parse_layout(&layout)?;
    // levels are matched with the trims in place, at full monitor level
    let noise = match noise {
        Some(each) => {
            *state.test_speakers.lock().map_err(|_| "engine lock")? = to_speakers(0.0, &each)?;
            Some(state.test_speakers.clone())
        }
        None => None,
    };
    if channel.is_some_and(|k| k >= layout.channel_count()) {
        return Err(format!(
            "channel {} does not exist in {layout}",
            channel.unwrap_or(0) + 1
        ));
    }
    if state.channel_test_running.swap(true, Ordering::AcqRel) {
        return Err("a channel test is already running".into());
    }
    state.channel_test_stop.store(false, Ordering::Release);
    let stop = state.channel_test_stop.clone();
    let running = state.channel_test_running.clone();
    std::thread::spawn(move || {
        let result = run_channel_test(&app, layout, device, channel, noise, &stop);
        running.store(false, Ordering::Release);
        let _ = app.emit(
            "channel-test",
            ChannelTestEvent {
                running: false,
                channel_index: None,
                channel_name: None,
                error: result.err(),
            },
        );
    });
    Ok(())
}

/// The test signal for one channel only: that channel's tone for its 2 s slot (1 s for the LFE), silence elsewhere.
pub(crate) fn single_channel_clip(
    layout: ChannelLayout,
    channel: usize,
    secs_each: f64,
) -> AudioBuffer {
    let all = diag::channel_id(48000, layout, secs_each);
    let ch = layout.channel_count();
    let seg = (secs_each * 48000.0) as usize;
    AudioBuffer {
        spec: all.spec,
        samples: all.samples[channel * seg * ch..(channel + 1) * seg * ch].to_vec(),
    }
}

/// Noise for matching the levels of speakers with a sound level meter: -20 dBFS RMS, 500 Hz to 2 kHz, where a room and the
/// speaker's own bass and treble matter least, and 40 to 80 Hz for the LFE. One speaker after the other, or only one.
pub(crate) fn level_noise(
    layout: ChannelLayout,
    only: Option<usize>,
    secs_each: f64,
) -> AudioBuffer {
    const RATE: u32 = 48000;
    let ch = layout.channel_count();
    let pink = diag::pink_noise(RATE, secs_each, 0.5, 1);
    let seg = pink.samples.len();
    let band = |lo: f64, hi: f64| {
        let mut v = pink.samples.clone();
        for c in [
            BiquadCoeffs::highpass(RATE as f64, lo),
            BiquadCoeffs::highpass(RATE as f64, lo),
            BiquadCoeffs::lowpass(RATE as f64, hi),
            BiquadCoeffs::lowpass(RATE as f64, hi),
        ] {
            let mut f = audio_dsp::Biquad::default();
            v.iter_mut().for_each(|s| *s = f.tick(&c, *s as f64) as f32);
        }
        let rms = (v.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / seg as f64).sqrt();
        let fade = RATE as usize / 50;
        for (i, s) in v.iter_mut().enumerate() {
            let edge = (i.min(seg - 1 - i) as f32 / fade as f32).min(1.0);
            *s *= (0.1 / rms) as f32 * edge;
        }
        v
    };
    let (main, low) = (band(500.0, 2000.0), band(40.0, 80.0));
    let which: Vec<usize> = only.map_or((0..ch).collect(), |k| vec![k]);
    let mut samples = vec![0.0f32; which.len() * seg * ch];
    for (n, &c) in which.iter().enumerate() {
        let lfe = layout.positions()[c] == audio_types::SpeakerPosition::Lfe;
        for (i, s) in if lfe { &low } else { &main }.iter().enumerate() {
            samples[(n * seg + i) * ch + c] = *s;
        }
    }
    AudioBuffer {
        spec: audio_types::AudioSpec::new(RATE, layout),
        samples,
    }
}

fn run_channel_test(
    app: &AppHandle,
    layout: ChannelLayout,
    device: Option<String>,
    only: Option<usize>,
    noise: Option<std::sync::Arc<std::sync::Mutex<audio_engine::Speakers>>>,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    // Same signal as `audio-lab channel-test`: 2 s per channel, -30 dBFS, LFE limited to 1 s.
    const TONE_SECS: f64 = 2.0;
    const NOISE_SECS: f64 = 4.0;
    let secs_each = if noise.is_some() {
        NOISE_SECS
    } else {
        TONE_SECS
    };
    let buf = match only {
        _ if noise.is_some() => level_noise(layout, only, secs_each),
        Some(k) => single_channel_clip(layout, k, secs_each),
        None => diag::channel_id(48000, layout, secs_each),
    };
    let mut tmp = std::env::temp_dir();
    tmp.push(format!(
        "vyomdhvani_channel_test_{}.wav",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&tmp);
    write_wav(&tmp, &buf, WavFormat::Float32, false).map_err(|e| e.to_string())?;

    let outcome = (|| {
        let mut e = Engine::new(SinkKind::Device(device));
        // tones are quiet; the noise is at the level it says, as playback would be
        e.set_volume(if noise.is_some() { 1.0 } else { 0.5 });
        let levels = || noise.as_ref().and_then(|n| n.lock().ok().map(|s| *s));
        let mut now = levels();
        if let Some(s) = now {
            e.set_speakers(s)?;
        }
        e.set_output(layout)?;
        e.load(&tmp)?;
        e.play()?;
        let positions = layout.positions();
        loop {
            std::thread::sleep(std::time::Duration::from_millis(50));
            if stop.load(Ordering::Acquire) {
                return Ok(());
            }
            let next = levels();
            if next != now {
                now = next;
                e.set_speakers(now.unwrap_or_default())?;
            }
            let Some(st) = e.status() else { return Ok(()) };
            let idx =
                only.unwrap_or(((st.position_secs / secs_each) as usize).min(positions.len() - 1));
            let _ = app.emit(
                "channel-test",
                ChannelTestEvent {
                    running: true,
                    channel_index: Some(idx),
                    channel_name: Some(positions[idx].short_name().to_string()),
                    error: None,
                },
            );
            if st.device_lost {
                return Err("audio device was removed".to_string());
            }
            if st.finished {
                return Ok(());
            }
        }
    })();
    let _ = std::fs::remove_file(&tmp);
    outcome
}

/// Change the speaker levels of the matching noise while it plays.
#[tauri::command]
pub fn set_test_speakers(state: State<'_, AppState>, speakers: Vec<SpeakerDto>) -> CmdResult<()> {
    *state.test_speakers.lock().map_err(|_| "engine lock")? = to_speakers(0.0, &speakers)?;
    Ok(())
}

#[tauri::command]
pub fn stop_channel_test(state: State<'_, AppState>) {
    state.channel_test_stop.store(true, Ordering::Release);
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio_engine::{BinauralOrbitParams, GraphParams, SpatialMode};
    use audio_types::AudioSpec;
    use std::sync::atomic::AtomicBool;

    /// Unique per call, so tests running in parallel never share files.
    fn tmp(name: &str) -> PathBuf {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let mut p = std::env::temp_dir();
        p.push(format!(
            "vyom_host_{}_{}_{name}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_file(&p);
        p
    }

    fn source(secs: f64) -> PathBuf {
        let b = diag::pink_noise(48000, secs, 0.4, 2);
        let p = tmp("src.wav");
        write_wav(&p, &b, WavFormat::Float32, false).unwrap();
        p
    }

    fn run(
        mode: SpatialMode,
        fmt: &str,
        out: &Path,
        cancel: &AtomicBool,
    ) -> Result<ExportResultDto, String> {
        let src = source(2.0);
        let r = export_one(
            &src,
            out,
            mode,
            ChannelLayout::Surround51,
            GraphParams::default(),
            OutFormat::parse(fmt).unwrap(),
            None,
            false,
            cancel,
            &mut |_| {},
        );
        let _ = std::fs::remove_file(src);
        r
    }

    /// The export summary promises the whole graph. Prove it: each effect, enabled alone, must change
    /// the exported audio, and bypassing it again must restore the dry render exactly.
    fn atmos_style_layout_json() -> String {
        // A 7.1.4-style array written the way the editor writes it; FR is muted, the sub is on output 11.
        let rows = [
            ("FL", -30, 0, "full", false),
            ("FR", 30, 0, "full", true),
            ("FC", 0, 0, "full", false),
            ("BL", -150, 0, "full", false),
            ("BR", 150, 0, "full", false),
            ("SL", -90, 0, "full", false),
            ("SR", 90, 0, "full", false),
            ("TFL", -45, 45, "height", false),
            ("TFR", 45, 45, "height", false),
            ("TBL", -135, 45, "height", false),
            ("TBR", 135, 45, "height", false),
        ];
        let mut sp: Vec<String> = rows.iter().enumerate().map(|(i, (n, az, el, kind, mute))| format!(r#"{{"id":"s{i}","name":"{n}","azimuthDeg":{az},"elevationDeg":{el},"distanceM":3,"output":{i},"kind":"{kind}","gainDb":0,"delayMs":0,"mute":{mute}}}"#)).collect();
        sp.push(r#"{"id":"sub","name":"LFE","azimuthDeg":0,"elevationDeg":0,"distanceM":1.5,"output":11,"kind":"sub","gainDb":0,"delayMs":0,"mute":false}"#.to_string());
        format!(
            r#"{{"format":"vyomdhvani-speaker-layout","version":1,"layout":{{"name":"7.1.4","speakers":[{}]}}}}"#,
            sp.join(",")
        )
    }

    fn float_wav_channel_peak(path: &Path, channels: usize, ch: usize) -> f32 {
        let b = std::fs::read(path).unwrap();
        let data = &b[68..];
        data.chunks_exact(4 * channels)
            .map(|f| {
                f32::from_le_bytes([f[4 * ch], f[4 * ch + 1], f[4 * ch + 2], f[4 * ch + 3]]).abs()
            })
            .fold(0.0, f32::max)
    }

    #[test]
    fn layout_files_round_trip_and_bad_files_are_refused_without_leaving_partials() {
        let dir = tmp("layouts");
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("studio.json");
        tauri::async_runtime::block_on(async {
            layout_save(file.display().to_string(), atmos_style_layout_json())
                .await
                .unwrap();
            let back = layout_load(file.display().to_string()).await.unwrap();
            assert_eq!(
                audio_spatial::layout_file::parse_layout(&back)
                    .unwrap()
                    .speakers
                    .len(),
                12
            );
            // saving over an existing file replaces it
            layout_save(file.display().to_string(), atmos_style_layout_json())
                .await
                .unwrap();
            // invalid text is refused and no .part file is left behind
            let bad = dir.join("bad.json");
            assert!(layout_save(bad.display().to_string(), "{}".into())
                .await
                .is_err());
            assert!(!bad.exists() && !dir.join("bad.json.part").exists());
            // a damaged or foreign file on disk is refused on load
            std::fs::write(dir.join("foreign.json"), r#"{"format":"other"}"#).unwrap();
            assert!(layout_load(dir.join("foreign.json").display().to_string())
                .await
                .unwrap_err()
                .contains("not a Vyomdhvani"));
            assert!(layout_load(dir.join("missing.json").display().to_string())
                .await
                .is_err());
        });
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn exports_to_a_custom_speaker_array_with_a_validated_multichannel_file() {
        let layout = audio_spatial::layout_file::parse_layout(&atmos_style_layout_json()).unwrap();
        let cancel = AtomicBool::new(false);
        let src = source(2.0);
        let out = tmp("array.wav");
        let params = GraphParams {
            limiter_enabled: true,
            limiter_ceiling_db: -1.0,
            ..GraphParams::default()
        };
        let r = export_custom(
            &src,
            &out,
            &layout,
            true,
            params,
            OutFormat::parse("float32").unwrap(),
            None,
            false,
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(
            (r.channels, r.channel_mask, r.sample_rate, r.is_float),
            (12, 0, 48000, true),
            "12 channels, direct-out mask"
        );
        assert!(r.frames >= 96_000);
        assert!(
            r.true_peak_db <= -0.9,
            "the final limiter holds the ceiling at the speakers: {} dBTP",
            r.true_peak_db
        );
        assert!(
            r.integrated_lufs.is_none(),
            "BS.1770 is not defined for an arbitrary array"
        );
        // the file reads back with the same header the exporter validated
        let info = audio_export::read_info(&out).unwrap();
        assert_eq!((info.channels, info.frames), (12, r.frames));
        // the muted speaker (FR, output 1) is silent; the front-left (output 0) and the sub (output 11) are not
        assert_eq!(
            float_wav_channel_peak(&out, 12, 1),
            0.0,
            "a muted speaker is silent in the file"
        );
        assert!(float_wav_channel_peak(&out, 12, 0) > 0.05);
        assert!(
            float_wav_channel_peak(&out, 12, 11) > 0.01,
            "bass management feeds the subwoofer"
        );
        // overwrite protection and source protection
        assert!(export_custom(
            &src,
            &out,
            &layout,
            true,
            params,
            OutFormat::parse("float32").unwrap(),
            None,
            false,
            &cancel,
            &mut |_| {}
        )
        .is_err());
        assert!(export_custom(
            &src,
            &src,
            &layout,
            true,
            params,
            OutFormat::parse("float32").unwrap(),
            None,
            true,
            &cancel,
            &mut |_| {}
        )
        .is_err());
        let _ = (std::fs::remove_file(out), std::fs::remove_file(src));
    }

    #[test]
    fn the_processing_graph_runs_before_panning_and_flac_is_refused_for_arrays() {
        let layout = audio_spatial::layout_file::parse_layout(&atmos_style_layout_json()).unwrap();
        let cancel = AtomicBool::new(false);
        let src = source(2.0);
        let render = |gain_db: f32, name: &str| {
            let out = tmp(name);
            let params = GraphParams {
                gain_db,
                limiter_enabled: false,
                ..GraphParams::default()
            };
            let r = export_custom(
                &src,
                &out,
                &layout,
                false,
                params,
                OutFormat::parse("float32").unwrap(),
                None,
                false,
                &cancel,
                &mut |_| {},
            )
            .unwrap();
            let _ = std::fs::remove_file(out);
            r.true_peak_db
        };
        let (quiet, loud) = (render(0.0, "g0.wav"), render(6.0, "g6.wav"));
        assert!(
            (loud - quiet - 6.0).abs() < 0.3,
            "+6 dB of output gain reaches the array: {quiet} -> {loud}"
        );
        let flac = tmp("array.flac");
        let err = export_custom(
            &src,
            &flac,
            &layout,
            false,
            GraphParams::default(),
            OutFormat::parse("flac24").unwrap(),
            None,
            false,
            &cancel,
            &mut |_| {},
        )
        .unwrap_err();
        assert!(err.contains("FLAC") && err.contains("WAV"), "{err}");
        assert!(!flac.exists());
        let _ = std::fs::remove_file(src);
    }

    #[test]
    fn export_applies_every_effect_in_the_rack() {
        use audio_dsp::fx::FxSettings;
        let cancel = AtomicBool::new(false);
        // Genuinely stereo: the right channel is the left delayed by 337 frames, so width, mid/side and
        // crossfeed have something to act on (pink noise alone is identical in both channels).
        let mut buf = diag::pink_noise(48000, 2.0, 0.4, 2);
        let frames = buf.samples.len() / 2;
        for i in (337..frames).rev() {
            buf.samples[i * 2 + 1] = buf.samples[(i - 337) * 2];
        }
        let src = tmp("stereo_src.wav");
        write_wav(&src, &buf, WavFormat::Float32, false).unwrap();
        let render = |fx: FxSettings, name: &str| -> Vec<f32> {
            let out = tmp(name);
            let params = GraphParams {
                fx,
                limiter_enabled: false,
                ..GraphParams::default()
            };
            export_one(
                &src,
                &out,
                SpatialMode::Bypass,
                ChannelLayout::Stereo,
                params,
                OutFormat::parse("float32").unwrap(),
                None,
                false,
                &cancel,
                &mut |_| {},
            )
            .unwrap();
            let (b, _) = audio_decode::decode_file(&out).unwrap();
            let _ = std::fs::remove_file(out);
            b.samples
        };
        let dry = render(FxSettings::OFF, "dry.wav");
        assert_eq!(
            dry,
            render(FxSettings::OFF, "dry2.wav"),
            "export must be deterministic"
        );
        let mut cases: Vec<(&str, FxSettings)> = Vec::new();
        let mut f = FxSettings::OFF;
        f.filters.hp_enabled = true;
        f.filters.hp_hz = 400.0;
        cases.push(("high-pass", f));
        let mut f = FxSettings::OFF;
        f.filters.lp_enabled = true;
        f.filters.lp_hz = 2000.0;
        cases.push(("low-pass", f));
        let mut f = FxSettings::OFF;
        f.comp.enabled = true;
        f.comp.threshold_db = -30.0;
        f.comp.ratio = 8.0;
        cases.push(("compressor", f));
        let mut f = FxSettings::OFF;
        f.sat.enabled = true;
        f.sat.drive_db = 18.0;
        cases.push(("saturation", f));
        let mut f = FxSettings::OFF;
        f.width.enabled = true;
        f.width.width = 0.0;
        cases.push(("width", f));
        let mut f = FxSettings::OFF;
        f.crossfeed.enabled = true;
        cases.push(("crossfeed", f));
        let mut f = FxSettings::OFF;
        f.modulation.enabled = true;
        cases.push(("modulation", f));
        let mut f = FxSettings::OFF;
        f.delay.enabled = true;
        cases.push(("delay", f));
        let mut f = FxSettings::OFF;
        f.reverb.enabled = true;
        f.reverb.mix = 0.5;
        cases.push(("reverb", f));
        for (name, fx) in cases {
            let wet = render(fx, "wet.wav");
            let n = wet.len().min(dry.len());
            let diff = (0..n)
                .map(|i| ((wet[i] - dry[i]) as f64).powi(2))
                .sum::<f64>()
                / n as f64;
            assert!(
                diff > 1e-6,
                "{name} did not change the exported audio (mean square difference {diff:e})"
            );
        }
        let _ = std::fs::remove_file(src);
    }

    #[test]
    fn exports_wav_and_flac_with_validated_headers() {
        let cancel = AtomicBool::new(false);
        let wav = tmp("o.wav");
        let r = run(
            SpatialMode::Upmix(Default::default()),
            "pcm24",
            &wav,
            &cancel,
        )
        .unwrap();
        assert_eq!(
            (r.channels, r.channel_mask, r.bits, r.frames),
            (6, 0x3F, 24, 96_000)
        );
        assert!(r.true_peak_db < 0.0);
        assert!(
            r.integrated_lufs.is_some_and(|l| l < 0.0 && l > -60.0),
            "integrated loudness is reported: {:?}",
            r.integrated_lufs
        );
        assert!(r.sample_peak_db <= 0.0 && r.sample_peak_db > -60.0);
        let flac = tmp("o.flac");
        let r = run(
            SpatialMode::Upmix(Default::default()),
            "flac24",
            &flac,
            &cancel,
        )
        .unwrap();
        assert_eq!(
            (r.channels, r.channel_mask, r.bits, r.is_float),
            (6, 0x3F, 24, false)
        );
        // The FLAC decodes back to the same audio as the WAV (both 24-bit renders of the same graph).
        let (a, _) = audio_decode::decode_file(&wav).unwrap();
        let (b, _) = audio_decode::decode_file(&flac).unwrap();
        assert_eq!(
            (a.channels_for_test(), a.frames()),
            (b.channels_for_test(), b.frames())
        );
        let worst = a
            .samples
            .iter()
            .zip(&b.samples)
            .fold(0f32, |m, (x, y)| m.max((x - y).abs()));
        assert!(worst < 2e-6, "wav24 vs flac24 differ by {worst}");
        let _ = (std::fs::remove_file(wav), std::fs::remove_file(flac));
    }

    trait Ch {
        fn channels_for_test(&self) -> usize;
    }
    impl Ch for AudioBuffer {
        fn channels_for_test(&self) -> usize {
            self.spec.channels
        }
    }

    #[test]
    fn stereo_upmix_exports_as_7_1_with_the_home_theatre_mask() {
        let cancel = AtomicBool::new(false);
        let src = source(2.0);
        let out = tmp("o71.wav");
        let r = export_one(
            &src,
            &out,
            SpatialMode::Upmix(Default::default()),
            ChannelLayout::Surround71,
            GraphParams::default(),
            OutFormat::parse("pcm24").unwrap(),
            None,
            false,
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!((r.channels, r.channel_mask, r.frames), (8, 0x63F, 96_000));
        let flac = tmp("o71.flac");
        let r = export_one(
            &src,
            &flac,
            SpatialMode::Upmix(Default::default()),
            ChannelLayout::Surround71,
            GraphParams::default(),
            OutFormat::parse("flac24").unwrap(),
            None,
            false,
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!((r.channels, r.channel_mask), (8, 0x63F));
        assert_eq!(
            mode_suffix(
                &SpatialMode::Upmix(Default::default()),
                ChannelLayout::Surround71
            ),
            "_7.1"
        );
        let _ = (
            std::fs::remove_file(src),
            std::fs::remove_file(out),
            std::fs::remove_file(flac),
        );
    }

    fn objects_mode(target: &str, count: usize, front_az: f32) -> crate::dto::ModeDto {
        let objects = (0..count)
            .map(|i| crate::dto::ObjectDto {
                azimuth: if i == 0 { front_az } else { 30.0 },
                elevation: 0.0,
                gain_db: 0.0,
                mute: false,
                lfe: false,
            })
            .collect();
        crate::dto::ModeDto::Objects {
            target: target.into(),
            listener_yaw: 0.0,
            objects,
        }
    }

    #[test]
    fn object_mode_exports_to_speakers_and_headphones_and_refuses_bad_shapes() {
        let cancel = AtomicBool::new(false);
        let src = source(2.0); // stereo, 2 s
        let buf = audio_decode::decode_file(&src).unwrap().0;
        for (target, channels, mask) in [("5.1", 6usize, 0x3Fu32), ("7.1", 8, 0x63F)] {
            let mode = objects_mode(target, 2, -30.0);
            mode.validate().unwrap();
            let sm = mode.to_mode();
            let layout = output_layout(&sm, &buf, ChannelLayout::Surround51).unwrap();
            assert_eq!(layout.channel_count(), channels);
            let out = tmp(&format!("objects_{target}.wav"));
            let r = export_one(
                &src,
                &out,
                sm,
                layout,
                GraphParams::default(),
                OutFormat::parse("pcm24").unwrap(),
                None,
                false,
                &cancel,
                &mut |_| {},
            )
            .unwrap();
            assert_eq!(
                (r.channels as usize, r.channel_mask, r.frames),
                (channels, mask, 96_000),
                "{target}"
            );
            let _ = std::fs::remove_file(out);
        }
        assert_eq!(
            mode_suffix(
                &objects_mode("5.1", 2, 0.0).to_mode(),
                ChannelLayout::Surround51
            ),
            "_objects-5.1"
        );
        assert_eq!(
            mode_suffix(
                &objects_mode("headphones", 2, 0.0).to_mode(),
                ChannelLayout::Stereo
            ),
            "_objects-hp"
        );
        assert!(
            objects_mode("5.1", 0, 0.0).validate().is_err(),
            "no sources"
        );
        assert!(
            objects_mode("5.1", 9, 0.0).validate().is_err(),
            "too many sources"
        );
        assert!(
            objects_mode("quad", 2, 0.0).validate().is_err(),
            "unknown target"
        );
        let _ = std::fs::remove_file(src);
    }

    #[test]
    fn object_export_matches_the_graph_the_live_engine_runs() {
        // The same ObjectsParams through a Graph in small "live" blocks and through the export path must agree.
        use audio_graph::{Graph, GraphConfig};
        let cancel = AtomicBool::new(false);
        let src = source(1.5);
        let sbuf = audio_decode::decode_file(&src).unwrap().0;
        let mode = objects_mode("5.1", 2, -20.0);
        let sm = mode.to_mode();
        let out = tmp("objects_match.wav");
        export_one(
            &src,
            &out,
            sm,
            ChannelLayout::Surround51,
            GraphParams::default(),
            OutFormat::parse("float32").unwrap(),
            None,
            false,
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        let (exported, _) = audio_decode::decode_file(&out).unwrap();
        let mut g = Graph::new(
            sbuf.spec.sample_rate,
            2,
            ChannelLayout::Surround51,
            GraphConfig {
                params: GraphParams::default(),
                ..GraphConfig::new(sm)
            },
            480,
        )
        .unwrap();
        let mut live = vec![0.0f32; sbuf.frames() * 6];
        for (a, b) in sbuf.samples.chunks(480 * 2).zip(live.chunks_mut(480 * 6)) {
            g.process(a, &mut b[..a.len() / 2 * 6]);
        }
        let lat = g.latency_frames();
        let err_at = |lag: usize| {
            exported.samples[..(exported.frames() - lag) * 6]
                .iter()
                .zip(&live[lag * 6..])
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max)
        };
        eprintln!(
            "graph latency {lat} frames; error at that lag {}; at 0: {}",
            err_at(lat),
            err_at(0)
        );
        let worst = err_at(lat);
        assert!(
            worst < 1e-6,
            "export and live playback must render the same sound, off by {worst}"
        );
        let _ = (std::fs::remove_file(src), std::fs::remove_file(out));
    }

    #[test]
    fn hrtf_export_is_stereo_and_latency_compensated() {
        if !audio_engine::hrtf_availability().available {
            assert!(
                std::env::var_os("VYOM_REQUIRE_SDK").is_none_or(|v| v != "1"),
                "Steam Audio SDK required but missing"
            );
            eprintln!("SKIPPED: Steam Audio SDK not available");
            return;
        }
        let cancel = AtomicBool::new(false);
        let out = tmp("hrtf.wav");
        let r = run(
            SpatialMode::BinauralOrbit(BinauralOrbitParams::default()),
            "float32",
            &out,
            &cancel,
        )
        .unwrap();
        assert_eq!(
            (r.channels, r.frames),
            (2, 96_000),
            "length must equal the source after latency compensation"
        );
        let _ = std::fs::remove_file(out);
    }

    #[test]
    fn cancel_stops_cleanly_and_leaves_no_files() {
        let cancel = AtomicBool::new(true);
        let out = tmp("cancel.wav");
        let e = run(SpatialMode::Bypass, "pcm16", &out, &cancel).unwrap_err();
        assert!(e.contains("cancelled"), "{e}");
        assert!(!out.exists() && !PathBuf::from(format!("{}.part", out.display())).exists());
    }

    #[test]
    fn bad_inputs_report_errors_instead_of_panicking() {
        let cancel = AtomicBool::new(false);
        let bad = tmp("garbage.wav");
        std::fs::write(&bad, b"not audio").unwrap();
        let e = export_one(
            &bad,
            &tmp("x.wav"),
            SpatialMode::Bypass,
            ChannelLayout::Surround51,
            GraphParams::default(),
            OutFormat::parse("pcm16").unwrap(),
            None,
            false,
            &cancel,
            &mut |_| {},
        )
        .unwrap_err();
        assert!(!e.is_empty());
        let src = source(0.5);
        assert!(export_one(
            &src,
            &src,
            SpatialMode::Bypass,
            ChannelLayout::Surround51,
            GraphParams::default(),
            OutFormat::parse("pcm16").unwrap(),
            None,
            false,
            &cancel,
            &mut |_| {}
        )
        .unwrap_err()
        .contains("over the source"));
        assert!(OutFormat::parse("mp3").is_err());
        let _ = (std::fs::remove_file(bad), std::fs::remove_file(src));
        let _ = AudioSpec::new(48000, ChannelLayout::Stereo);
    }

    #[test]
    fn stem_export_is_the_normal_render_split_per_channel_and_round_trips() {
        let cancel = AtomicBool::new(false);
        let mut buf = diag::pink_noise(48000, 2.0, 0.4, 2);
        let frames = buf.samples.len() / 2;
        for i in (337..frames).rev() {
            buf.samples[i * 2 + 1] = buf.samples[(i - 337) * 2];
        }
        let src = tmp("stems_src.wav");
        write_wav(&src, &buf, WavFormat::Float32, false).unwrap();
        for (mode, layout, n) in [
            (SpatialMode::Bypass, ChannelLayout::Stereo, 2usize),
            (
                SpatialMode::Upmix(Default::default()),
                ChannelLayout::Surround71,
                8,
            ),
        ] {
            let params = || GraphParams {
                limiter_enabled: true,
                ..GraphParams::default()
            };
            // the ordinary multichannel export, read back through the decoder
            let whole = tmp("stems_whole.wav");
            export_one(
                &src,
                &whole,
                mode,
                layout,
                params(),
                OutFormat::parse("float32").unwrap(),
                None,
                true,
                &cancel,
                &mut |_| {},
            )
            .unwrap();
            let (whole_buf, _) = audio_decode::decode_file(&whole).unwrap();
            // the stems of the same settings
            let (rendered, names) = render_for_stems(
                audio_decode::decode_file(&src).unwrap().0,
                mode,
                layout,
                params(),
                None,
                false,
                WavFormat::Float32,
                None,
                &cancel,
            )
            .unwrap();
            assert_eq!(rendered.spec.channels, n);
            assert_eq!(names.len(), n);
            let dir =
                std::env::temp_dir().join(format!("vyom-stems-e2e-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let set = crate::stems::write_stems(
                &dir,
                "src",
                &rendered,
                &names,
                WavFormat::Float32,
                false,
                "src.wav",
                serde_json::json!({}),
            )
            .unwrap();
            assert_eq!(set.stems.len(), n);
            // every stem, decoded from disk, equals its channel of the normal export, sample for sample
            for (k, stem) in set.stems.iter().enumerate() {
                let (mono, _) = audio_decode::decode_file(&dir.join(&stem.file)).unwrap();
                let want: Vec<f32> = whole_buf
                    .samples
                    .iter()
                    .skip(k)
                    .step_by(n)
                    .copied()
                    .collect();
                assert_eq!(
                    mono.samples, want,
                    "{n}-channel stem {} differs from the multichannel export",
                    stem.file
                );
            }
            let _ = std::fs::remove_dir_all(dir);
            let _ = std::fs::remove_file(whole);
        }
        let _ = std::fs::remove_file(src);
    }

    #[test]
    fn level_noise_is_the_same_level_on_every_speaker_and_alone_on_it() {
        for layout in [
            ChannelLayout::Stereo,
            ChannelLayout::Surround51,
            ChannelLayout::Surround71,
        ] {
            let ch = layout.channel_count();
            let all = level_noise(layout, None, 1.0);
            let seg = all.samples.len() / ch / ch;
            for n in 0..ch {
                for c in 0..ch {
                    let part = (n * seg..(n + 1) * seg).map(|f| all.samples[f * ch + c] as f64);
                    let rms = (part.map(|s| s * s).sum::<f64>() / seg as f64).sqrt();
                    let db = 20.0 * rms.max(1e-9).log10();
                    if n == c {
                        assert!((db + 20.0).abs() < 0.3, "{layout} {c}: {db}");
                    } else {
                        assert!(db < -150.0);
                    }
                }
                let one = level_noise(layout, Some(n), 1.0);
                assert_eq!(one.samples, all.samples[n * seg * ch..(n + 1) * seg * ch]);
            }
            assert!(all.samples.iter().all(|s| s.abs() < 1.0));
        }
    }

    #[test]
    fn a_single_channel_clip_plays_only_that_channel_and_matches_the_full_test_signal() {
        for layout in [
            ChannelLayout::Stereo,
            ChannelLayout::Surround51,
            ChannelLayout::Surround71,
        ] {
            let n = layout.channel_count();
            let full = diag::channel_id(48000, layout, 0.5);
            for k in 0..n {
                let clip = single_channel_clip(layout, k, 0.5);
                assert_eq!(clip.spec.channels, n);
                assert_eq!(clip.samples.len(), 24000 * n, "one 0.5 s slot");
                for (i, frame) in clip.samples.chunks_exact(n).enumerate() {
                    for (c, v) in frame.iter().enumerate() {
                        if c != k {
                            assert_eq!(*v, 0.0, "{layout} ch {k}: channel {c} must be silent");
                        } else {
                            assert_eq!(
                                *v,
                                full.samples[(k * 24000 + i) * n + k],
                                "the tone is the same one the full test plays"
                            );
                        }
                    }
                }
                assert!(
                    clip.samples.iter().any(|v| v.abs() > 0.01),
                    "{layout} ch {k} carries a tone"
                );
            }
        }
    }

    /// Gate RG-09: a session saved by the previous release (format 1) opens, migrates, and renders the same. The file below is what the
    /// previous release wrote: a mode, a processing chain (gain, limiter, three EQ bands, a compressor) and a queue. It is rendered twice:
    /// from the settings read straight out of the old file, and from the settings the application gets after the file is migrated.
    #[test]
    fn gate_rg09_a_session_from_the_previous_release_migrates_and_renders_the_same() {
        const V1: &str = r#"{
          "format": "vyomdhvani-session", "version": 1, "name": "Mix A", "savedWith": "Vyomdhvani 0.1.0",
          "mode": { "kind": "upmix", "centreLevel": 0.55, "surroundLevel": 0.4, "decorrelation": 0.3, "lfe": true, "layout": "5.1" },
          "params": { "gainDb": -2.5, "limiterEnabled": true, "limiterCeilingDb": -1.5, "bassManagement": true,
            "eq": [ { "kind": "lowShelf", "freq": 90.0, "gainDb": 3.0, "q": 0.7, "enabled": true },
                    { "kind": "peaking", "freq": 1800.0, "gainDb": -4.0, "q": 1.2, "enabled": true },
                    { "kind": "highShelf", "freq": 9000.0, "gainDb": 2.0, "q": 0.7, "enabled": true } ] },
          "queue": ["C:/Music/a.flac"], "queueIndex": 0, "positionSecs": 0.0, "layout": null, "layoutBassManagement": false
        }"#;
        let cancel = AtomicBool::new(false);
        let buf = diag::pink_noise(48000, 3.0, 0.5, 2);
        let src = tmp("rg09_src.wav");
        write_wav(&src, &buf, WavFormat::Float32, false).unwrap();

        // what the previous release's own reader would have used: the settings straight out of the old file
        let raw: serde_json::Value = serde_json::from_str(V1).unwrap();
        // what this release uses: the file migrated, then the settings taken from the session's playback workspace
        let migrated = session_model::parse(V1).expect("the old file opens and migrates");
        assert_eq!(migrated.version, session_model::VERSION);
        let settings = |mode: serde_json::Value, params: serde_json::Value| {
            let mode: ModeDto = serde_json::from_value(mode).expect("the mode reads");
            let params: ParamsDto = serde_json::from_value(params).expect("the processing reads");
            (mode, params)
        };
        let old = settings(raw["mode"].clone(), raw["params"].clone());
        let new = settings(
            migrated.playback.mode.clone(),
            migrated.playback.params.clone(),
        );
        let render = |(mode, params): (ModeDto, ParamsDto), name: &str| {
            let out = tmp(name);
            export_one(
                &src,
                &out,
                mode.to_mode(),
                mode.surround_layout().unwrap_or(ChannelLayout::Stereo),
                params.to_params().unwrap(),
                OutFormat::parse("float32").unwrap(),
                None,
                true,
                &cancel,
                &mut |_| {},
            )
            .unwrap();
            audio_decode::decode_file(&out).unwrap().0
        };
        let before = render(old, "rg09_old.wav");
        let after = render(new, "rg09_new.wav");
        assert_eq!(
            before.spec.channels, 6,
            "the 5.1 upmix of the old file is six channels"
        );
        assert_eq!(before.samples.len(), after.samples.len());
        assert!(
            before.samples.iter().any(|v| v.abs() > 0.01),
            "there is sound to compare"
        );
        assert!(
            before.samples == after.samples,
            "the migrated session renders sample for sample the same as the old file's settings"
        );
        // and the migrated file is stable: written and read again it gives the same render
        let again = session_model::parse(&session_model::to_text(&migrated).unwrap()).unwrap();
        let third = render(
            settings(again.playback.mode.clone(), again.playback.params.clone()),
            "rg09_again.wav",
        );
        assert!(third.samples == before.samples);
    }

    #[test]
    fn the_whole_loop_render_to_stems_and_back_gives_a_file_that_processes_identically() {
        let cancel = AtomicBool::new(false);
        let mut buf = diag::pink_noise(48000, 2.0, 0.4, 2);
        let frames = buf.samples.len() / 2;
        for i in (337..frames).rev() {
            buf.samples[i * 2 + 1] = buf.samples[(i - 337) * 2];
        }
        let src = tmp("loop_src.wav");
        write_wav(&src, &buf, WavFormat::Float32, false).unwrap();
        let params = || GraphParams {
            limiter_enabled: false,
            ..GraphParams::default()
        };
        // 1. render a 7.1 upmix and keep it as the reference
        let (rendered, names) = render_for_stems(
            audio_decode::decode_file(&src).unwrap().0,
            SpatialMode::Upmix(Default::default()),
            ChannelLayout::Surround71,
            params(),
            None,
            false,
            WavFormat::Float32,
            None,
            &cancel,
        )
        .unwrap();
        // 2. write it out as stems, 3. bring the stems back
        let dir = std::env::temp_dir().join(format!("vyom-loop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let set = crate::stems::write_stems(
            &dir,
            "loop",
            &rendered,
            &names,
            WavFormat::Float32,
            false,
            "loop_src.wav",
            serde_json::json!({}),
        )
        .unwrap();
        let imp = crate::stems::import(&[PathBuf::from(&set.manifest)]).unwrap();
        assert_eq!((imp.channels, imp.frames), (8, rendered.samples.len() / 8));
        // 4. the imported file, processed with nothing on, is the reference again, sample for sample
        let out = tmp("loop_out.wav");
        export_one(
            Path::new(&imp.path),
            &out,
            SpatialMode::Bypass,
            ChannelLayout::Surround71,
            params(),
            OutFormat::parse("float32").unwrap(),
            None,
            true,
            &cancel,
            &mut |_| {},
        )
        .unwrap();
        let (round, _) = audio_decode::decode_file(&out).unwrap();
        assert_eq!(round.spec.channels, 8);
        assert_eq!(
            round.samples, rendered.samples,
            "stems out and back in must reproduce the render exactly"
        );
        let _ = std::fs::remove_dir_all(dir);
        let _ = std::fs::remove_file(out);
        let _ = std::fs::remove_file(src);
    }

    /// A Studio with two loud tracks whose sum passes full scale, one of them with a working channel strip.
    fn loud_studio() -> crate::studio::Studio {
        let take = |name: &str, secs: f64| {
            let mut b = diag::pink_noise(48_000, secs, 0.3, 2);
            let top = b.samples.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            b.samples.iter_mut().for_each(|v| *v *= 0.9 / top);
            crate::studio::Prepared {
                name: name.into(),
                path: tmp(&format!("mix_{name}.wav")).display().to_string(),
                rate: 48_000,
                channels: b.spec.channels,
                frames: (b.samples.len() / b.spec.channels) as u64,
                fingerprint: None,
                samples: b.samples,
            }
        };
        let mut s = crate::studio::Studio::new();
        s.import(vec![take("one", 3.0), take("two", 2.3)], None)
            .unwrap();
        let op = serde_json::json!({ "op": "setStrip", "id": s.dto().tracks[1].id, "strip": {
            "inputGainDb": 12.0, "balance": 0.2, "limiter": { "enabled": true, "ceilingDb": -0.5, "releaseMs": 80.0 } } });
        s.do_op(serde_json::from_value(op).unwrap()).unwrap();
        s
    }

    #[allow(clippy::too_many_arguments)]
    fn mix_to(
        mix: &crate::studio::Mix,
        out: &Path,
        fmt: &str,
        rate: Option<u32>,
        mode: SpatialMode,
        cancel: bool,
    ) -> Result<ExportResultDto, String> {
        let stop = std::sync::atomic::AtomicBool::new(cancel);
        let params = GraphParams {
            limiter_enabled: true,
            ..GraphParams::default()
        };
        let mut last = 0.0f32;
        export_mix(
            mix,
            out,
            None,
            false,
            mode,
            ChannelLayout::Surround51,
            params,
            OutFormat::parse(fmt).unwrap(),
            rate,
            true,
            &stop,
            &mut |p| {
                assert!(p >= last && p <= 1.0, "progress went from {last} to {p}");
                last = p;
            },
        )
    }

    #[test]
    fn the_studio_mix_exports_exactly_what_the_timeline_plays() {
        let mut s = loud_studio();
        let mix = s.mix().unwrap();
        // what the engine is given while it plays, in blocks of another size
        let end = s.dto().end as usize;
        let mut played = vec![[0.0f32; 2]; end];
        for (k, b) in played.chunks_mut(480).enumerate() {
            s.live().render(k as u64 * 480, b);
        }
        let played: Vec<f32> = played.into_iter().flatten().collect();
        assert!(
            played.iter().any(|v| v.abs() > 1.0),
            "the two tracks add up past full scale"
        );
        // an edit made after the export was asked for is not in it
        let track = s.dto().tracks[0].id.clone();
        s.do_op(
            serde_json::from_value(
                serde_json::json!({ "op": "setTrack", "id": track, "mute": true }),
            )
            .unwrap(),
        )
        .unwrap();

        let out = tmp("studio_mix.wav");
        let r = mix_to(&mix, &out, "float32", None, SpatialMode::Bypass, false).unwrap();
        assert_eq!(
            (r.frames, r.sample_rate, r.channels, r.limited),
            (end as u64, 48_000, 2, false)
        );
        assert!(r.input.ends_with(" mix"), "{}", r.input);
        let (back, _) = audio_decode::decode_file(&out).unwrap();
        assert!(
            back.samples == played,
            "sample for sample what is played, peaks past full scale included"
        );

        // a whole-number format cannot hold those peaks: the true-peak limiter does its work there and it is reported
        for fmt in ["pcm24", "flac24", "pcm16"] {
            let r = mix_to(&mix, &out, fmt, None, SpatialMode::Bypass, false).unwrap();
            assert!(
                r.limited && r.true_peak_db <= -0.99,
                "{fmt}: {}",
                r.true_peak_db
            );
            assert_eq!(r.frames, end as u64);
        }
        // and it goes through the same modes and rates as a song
        let r = mix_to(
            &mix,
            &out,
            "pcm24",
            Some(96_000),
            SpatialMode::Upmix(Default::default()),
            false,
        )
        .unwrap();
        assert_eq!((r.channels, r.sample_rate), (6, 96_000));
        assert!((r.duration_secs - end as f64 / 48_000.0).abs() < 1e-3);
        let _ = std::fs::remove_file(out);
    }

    /// RG-17: several objects that move by themselves, to headphones and to speakers.
    #[test]
    fn objects_that_move_export_to_headphones_and_to_every_speaker_layout() {
        let mut s = loud_studio();
        let ids: Vec<String> = (s.dto().tracks.iter().take(2))
            .map(|t| t.id.clone())
            .collect();
        let mut op = |v: serde_json::Value| s.do_op(serde_json::from_value(v).unwrap());
        // one goes from the left to the right, the other from the back to above
        for (id, p) in ids.iter().zip([(-1.0, 0.0, 0.0), (0.0, -1.0, 0.0)]) {
            op(serde_json::json!({ "op": "setStrip", "id": id, "strip": {} })).unwrap();
            op(serde_json::json!({ "op": "setPlace", "id": id, "place": { "x": p.0, "y": p.1, "z": p.2, "air": false } })).unwrap();
        }
        let lane = |t: &str, p: &str, a: f64, b: f64| {
            serde_json::json!({ "op": "lane", "track": t, "param": p,
            "points": [{ "frame": 24_000, "value": a, "curve": "linear" }, { "frame": 72_000, "value": b, "curve": "linear" }] })
        };
        op(lane(&ids[0], "space.x", -1.0, 1.0)).unwrap();
        op(lane(&ids[1], "space.y", -1.0, 0.0)).unwrap();
        op(lane(&ids[1], "space.z", 0.0, 1.0)).unwrap();
        assert!(op(serde_json::json!({ "op": "setPlace", "id": "master", "place": {} })).is_err());
        let solo = |on: usize, s: &mut crate::studio::Studio| {
            for (k, id) in ids.iter().enumerate() {
                let v = serde_json::json!({ "op": "setTrack", "id": id, "mute": k != on });
                s.do_op(serde_json::from_value(v).unwrap()).unwrap();
            }
            s.mix().unwrap()
        };
        let out = tmp("objects.wav");
        let level = |b: &AudioBuffer, c: usize, secs: f64| {
            let n = b.spec.channels;
            let at = (secs * 48_000.0) as usize;
            let e: f64 = (at..at + 9_600)
                .map(|f| (b.samples[f * n + c] as f64).powi(2))
                .sum();
            10.0 * (e / 9_600.0 + 1e-20).log10()
        };
        // headphones: the ear it is near is the louder one
        let mix = solo(0, &mut s);
        mix_to(&mix, &out, "float32", None, SpatialMode::Bypass, false).unwrap();
        let (b, _) = audio_decode::decode_file(&out).unwrap();
        // pink noise is mostly bass, which reaches both ears nearly alike
        assert!(level(&b, 0, 0.1) > level(&b, 1, 0.1) + 2.5);
        assert!(level(&b, 1, 1.8) > level(&b, 0, 1.8) + 2.5);
        // speakers of 7.1: side left is channel 7, side right 8
        let to = |mix: &crate::studio::Mix, layout: ChannelLayout| {
            let stop = std::sync::atomic::AtomicBool::new(false);
            let p = GraphParams {
                limiter_enabled: false,
                ..GraphParams::default()
            };
            let mode = SpatialMode::Upmix(Default::default());
            export_mix(
                mix,
                &out,
                None,
                false,
                mode,
                layout,
                p,
                OutFormat::parse("float32").unwrap(),
                None,
                true,
                &stop,
                &mut |_| {},
            )
            .unwrap();
            audio_decode::decode_file(&out).unwrap().0
        };
        let b = to(&mix, ChannelLayout::Surround71);
        assert!(level(&b, 6, 0.1) > -30.0 && level(&b, 7, 0.1) < -100.0);
        assert!(level(&b, 7, 1.8) > -30.0 && level(&b, 6, 1.8) < -100.0);
        // a pair of speakers and 5.1 get it too, as near as they can
        for layout in [ChannelLayout::Stereo, ChannelLayout::Surround51] {
            let b = to(&mix, layout);
            assert_eq!(b.spec.channels, layout.channel_count());
            assert!(level(&b, 0, 0.1) > level(&b, 1, 0.1) + 3.0, "{layout:?}");
            assert!(level(&b, 1, 1.8) > level(&b, 0, 1.8) + 3.0, "{layout:?}");
        }
        // the other one ends above, where only 7.1.4 has speakers
        let mix = solo(1, &mut s);
        let b = to(&mix, ChannelLayout::Surround714);
        let above = |t: f64| (8..12).map(|c| level(&b, c, t)).fold(-200.0, f64::max);
        assert!(
            above(0.1) < -100.0 && above(1.8) > -30.0,
            "{} {}",
            above(0.1),
            above(1.8)
        );
        // an array of one's own gets the same sound: a speaker where the object is plays it as it is
        let custom = audio_spatial::layout_file::parse_layout(
            r#"{"format":"vyomdhvani-speaker-layout","version":1,"layout":{"name":"four","speakers":[
                {"name":"a","azimuthDeg":-90},{"name":"b","azimuthDeg":90},{"name":"c","azimuthDeg":0},{"name":"d","azimuthDeg":180}]}}"#,
        );
        if let Ok(l) = custom {
            let mix = solo(0, &mut s);
            let stop = std::sync::atomic::AtomicBool::new(false);
            let p = GraphParams {
                limiter_enabled: false,
                gain_db: -6.0,
                ..GraphParams::default()
            };
            export_mix(
                &mix,
                &out,
                Some(&l),
                false,
                SpatialMode::Bypass,
                ChannelLayout::Surround51,
                p,
                OutFormat::parse("float32").unwrap(),
                None,
                true,
                &stop,
                &mut |_| {},
            )
            .unwrap();
            let b = audio_decode::decode_file(&out).unwrap().0;
            assert_eq!(b.spec.channels, 4);
            assert!(
                level(&b, 0, 0.1) > -35.0
                    && level(&b, 1, 0.1) < -100.0
                    && level(&b, 1, 1.8) > -35.0
            );
        } else {
            panic!("{}", custom.err().unwrap());
        }
        // out of the room again: nothing is left that moved it
        s.do_op(
            serde_json::from_value(
                serde_json::json!({ "op": "setPlace", "id": ids[1], "place": null }),
            )
            .unwrap(),
        )
        .unwrap();
        assert!(s.dto().automation.iter().all(|l| l.target.track != ids[1]));
        s.undo().unwrap();
        assert_eq!(s.dto().automation.len(), 3);
        let _ = std::fs::remove_file(out);
    }

    #[test]
    fn a_studio_mix_keeps_the_whole_tail_of_its_effects() {
        let mut s = loud_studio();
        let op = |s: &mut crate::studio::Studio, v: serde_json::Value| {
            s.do_op(serde_json::from_value(v).unwrap()).unwrap()
        };
        for fx in ["reverb", "delay", "parallel", "reverb"] {
            op(&mut s, serde_json::json!({ "op": "addBus", "fx": fx }));
        }
        op(&mut s, serde_json::json!({ "op": "addBus" }));
        let d = s.dto();
        let bus = |n: &str| d.tracks.iter().find(|t| t.name == n).unwrap().clone();
        assert!(bus("Reverb").strip.reverb.enabled && bus("Reverb").strip.reverb.mix == 1.0);
        assert!(bus("Delay").strip.delay.enabled && bus("Parallel").strip.comp.enabled);
        assert!(bus("Reverb 2").strip.reverb.enabled && bus("Bus 5").strip.is_default());
        // nothing is sent anywhere yet, so the mix ends with its last clip
        let out = tmp("studio_tail.wav");
        let go = |s: &crate::studio::Studio| {
            let mix = s.mix().unwrap();
            mix_to(&mix, &out, "float32", None, SpatialMode::Bypass, false).unwrap()
        };
        assert_eq!(go(&s).frames, d.end);

        let send = serde_json::json!({ "op": "setSend", "id": d.tracks[0].id, "target": bus("Reverb").id, "gainDb": -6.0 });
        op(&mut s, send);
        let r = go(&s);
        // 1.8 s to fall 60 dB: well over a second more, and it stops when it can no longer be heard
        let extra = (r.frames - d.end) as f64 / 48_000.0;
        assert!((1.5..3.1).contains(&extra), "{extra} s of tail");
        let (back, _) = audio_decode::decode_file(&out).unwrap();
        let mut played = vec![[0.0f32; 2]; r.frames as usize];
        for (k, b) in played.chunks_mut(480).enumerate() {
            s.live().render(k as u64 * 480, b);
        }
        let same = (r.frames as usize - 960) * 2;
        assert!(back.samples[..same] == played.as_flattened()[..same]);
        assert!(back.samples[back.samples.len() - 2..]
            .iter()
            .all(|v| v.abs() < 1e-5));
        let _ = std::fs::remove_file(out);
    }

    /// F02-008: a 5.1 file is written as stereo or 7.1, each with the right channels and speakers.
    #[test]
    fn a_surround_source_is_exported_to_other_layouts() {
        // a level of its own on every channel
        let levels = [0.10f32, 0.12, 0.20, 0.30, 0.08, 0.06];
        let src = AudioBuffer {
            spec: audio_types::AudioSpec {
                sample_rate: 48_000,
                channels: 6,
                layout: Some(ChannelLayout::Surround51),
            },
            samples: levels.repeat(4800),
        };
        let write = |kind: &str, downmix: &str| {
            let mode: ModeDto = serde_json::from_str(&format!(
                r#"{{"kind":"upmix","centreLevel":0.6,"surroundLevel":0.5,"decorrelation":0.3,"lfe":false,"layout":"{kind}"}}"#
            ))
            .unwrap();
            let mut params = GraphParams {
                limiter_enabled: false,
                ..Default::default()
            };
            params.fold = serde_json::from_str::<crate::dto::DownmixDto>(downmix)
                .unwrap()
                .to_fold();
            let out = tmp(&format!("convert_{kind}.wav"));
            let r = export_audio(
                src.clone(),
                "five".into(),
                &out,
                mode.to_mode(),
                mode.surround_layout().unwrap(),
                params,
                OutFormat::Wav(WavFormat::Float32),
                None,
                true,
                &std::sync::atomic::AtomicBool::new(false),
                &mut |_| {},
            )
            .unwrap();
            let (back, _) = audio_decode::decode_file(&out).unwrap();
            let _ = std::fs::remove_file(out);
            assert_eq!(back.samples.len() / r.channels as usize, 4800);
            (
                r.channels,
                r.channel_mask,
                back.samples[..r.channels as usize].to_vec(),
            )
        };
        let near = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
        let a = std::f32::consts::FRAC_1_SQRT_2;
        let (ch, mask, v) = write("stereo", r#"{"headroom":false}"#);
        assert_eq!((ch, mask), (2, 3));
        assert!(near(&v, &[0.10 + a * 0.28, 0.12 + a * 0.26]), "{v:?}");
        let (.., v) = write("stereo", r#"{"headroom":false,"centreDb":-60,"lfeDb":0}"#);
        assert!(near(&v, &[0.40 + a * 0.08, 0.42 + a * 0.06]), "{v:?}");
        let (ch, mask, v) = write("7.1", "{}");
        assert_eq!((ch, mask), (8, 0x63f));
        assert_eq!(v, [0.10, 0.12, 0.20, 0.30, 0.0, 0.0, 0.08, 0.06]);
    }

    #[test]
    fn a_studio_mix_that_would_be_wrong_is_refused() {
        let empty = crate::studio::Studio::new();
        assert!(empty.mix().err().unwrap().contains("no clips"));

        let mut s = loud_studio();
        // it never writes over a file the session reads
        let source = PathBuf::from(&s.dto().media[0].path);
        std::fs::write(&source, b"the recording").unwrap();
        let mix = s.mix().unwrap();
        let e = mix_to(&mix, &source, "pcm24", None, SpatialMode::Bypass, false).unwrap_err();
        assert!(e.contains("session uses"), "{e}");
        assert_eq!(std::fs::read(&source).unwrap(), b"the recording");
        let _ = std::fs::remove_file(source);
        // cancelled: no file is left
        let out = tmp("mix_cancelled.wav");
        let _ = std::fs::remove_file(&out);
        let e = mix_to(&mix, &out, "pcm24", None, SpatialMode::Bypass, true).unwrap_err();
        assert!(e.contains("cancelled") && !out.exists());

        // audio that is not there stops the export, unless nothing of it would be heard
        s.live().lock().media = Default::default();
        assert!(s.mix().err().unwrap().contains("missing"));
        for id in [0, 1].map(|i| s.dto().tracks[i].id.clone()) {
            s.do_op(
                serde_json::from_value(
                    serde_json::json!({ "op": "setTrack", "id": id, "mute": true }),
                )
                .unwrap(),
            )
            .unwrap();
        }
        assert!(s.mix().is_ok());
    }

    #[test]
    fn stems_of_untouched_audio_are_the_audio_and_the_limiter_only_steps_in_where_it_must() {
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let params = GraphParams {
            limiter_enabled: true,
            ..GraphParams::default()
        };
        let stems = |src: &AudioBuffer, wav| {
            render_for_stems(
                src.clone(),
                SpatialMode::Bypass,
                ChannelLayout::Stereo,
                params,
                None,
                false,
                wav,
                None,
                &cancel,
            )
            .unwrap()
            .0
            .samples
        };
        let mut loud = diag::pink_noise(48_000, 1.0, 0.3, 2);
        let top = loud.samples.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        loud.samples.iter_mut().for_each(|v| *v *= 0.999 / top);
        assert!(stems(&loud, WavFormat::Pcm24) == loud.samples);
        loud.samples.iter_mut().for_each(|v| *v *= 1.2);
        assert!(stems(&loud, WavFormat::Float32) == loud.samples);
        assert!(stems(&loud, WavFormat::Pcm24).iter().all(|v| v.abs() < 0.9));
    }

    #[test]
    fn exporting_untouched_audio_gives_an_exact_copy_at_every_depth_with_the_limiter_on() {
        let cancel = AtomicBool::new(false);
        for (bits, wav_fmt, name_fmt, flac_fmt) in [
            (24u32, WavFormat::Pcm24, "pcm24", "flac24"),
            (16, WavFormat::Pcm16, "pcm16", "flac16"),
        ] {
            // A source that really is `bits` deep, as loud as records are (well over the limiter's ceiling): pink noise snapped to the
            // grid, plus a stretch of digital silence.
            let scale = (1i64 << (bits - 1)) as f32;
            let mut buf = diag::pink_noise(44100, 3.0, 0.3, 2);
            let top = buf.samples.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            for v in buf.samples.iter_mut() {
                *v = ((*v * 1.2 / top).clamp(-1.0, 1.0) * scale)
                    .round()
                    .min(scale - 1.0)
                    / scale;
            }
            assert!(buf.samples.iter().any(|v| v.abs() > 0.99));
            let n = buf.samples.len();
            buf.samples[n / 2..n / 2 + 20000]
                .iter_mut()
                .for_each(|v| *v = 0.0);
            let src = tmp(&format!("exact_src_{bits}.wav"));
            write_wav(&src, &buf, wav_fmt, false).unwrap();
            let (source, _) = audio_decode::decode_file(&src).unwrap();
            assert_eq!(
                source.samples, buf.samples,
                "the {bits}-bit source itself must be exact"
            );
            let params = || GraphParams {
                limiter_enabled: true,
                ..GraphParams::default()
            }; // default ceiling, as in the app
            for fmt in [name_fmt, flac_fmt] {
                let out = tmp(&format!(
                    "exact_out_{bits}_{fmt}.{}",
                    if fmt.starts_with("flac") {
                        "flac"
                    } else {
                        "wav"
                    }
                ));
                export_one(
                    &src,
                    &out,
                    SpatialMode::Bypass,
                    ChannelLayout::Stereo,
                    params(),
                    OutFormat::parse(fmt).unwrap(),
                    None,
                    true,
                    &cancel,
                    &mut |_| {},
                )
                .unwrap();
                let (back, _) = audio_decode::decode_file(&out).unwrap();
                assert_eq!(back.spec.sample_rate, 44100);
                assert_eq!(back.samples.len(), source.samples.len(), "{fmt}: length");
                let bad = back
                    .samples
                    .iter()
                    .zip(&source.samples)
                    .filter(|(a, b)| a != b)
                    .count();
                assert_eq!(
                    bad, 0,
                    "{fmt}: {bad} samples changed by an export that processes nothing"
                );
                let _ = std::fs::remove_file(out);
            }
            // float32 is the highest-quality container: also exact
            let out = tmp(&format!("exact_out_{bits}_f32.wav"));
            export_one(
                &src,
                &out,
                SpatialMode::Bypass,
                ChannelLayout::Stereo,
                params(),
                OutFormat::parse("float32").unwrap(),
                None,
                true,
                &cancel,
                &mut |_| {},
            )
            .unwrap();
            let (back, _) = audio_decode::decode_file(&out).unwrap();
            assert_eq!(
                back.samples, source.samples,
                "float32 export of untouched {bits}-bit audio"
            );
            let _ = std::fs::remove_file(out);
            let _ = std::fs::remove_file(src);
        }
    }

    /// Files for `tools/audio-reference-check.py`, which judges them with tools that share no code with this one. Every WAV in
    /// `VYOM_REF_DIR/in` is exported untouched in every format; `probe_*.wav` files also go through channel strips.
    #[test]
    #[ignore = "writes files for tools/audio-reference-check.py"]
    fn reference_files() {
        use session_model::{Session, Strip, Track, TrackKind};
        let dir = PathBuf::from(std::env::var("VYOM_REF_DIR").expect("VYOM_REF_DIR"));
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let cancel = AtomicBool::new(false);
        let mut report = serde_json::Map::new();
        let mut inputs: Vec<PathBuf> = std::fs::read_dir(dir.join("in"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        inputs.sort();
        for input in &inputs {
            let stem = input.file_stem().unwrap().to_string_lossy().to_string();
            let mut jobs = vec![
                ("pcm24", None),
                ("flac24", None),
                ("float32", None),
                ("pcm32", None),
                ("pcm16", None),
            ];
            if stem.starts_with("probe_") {
                jobs.push(("float32", Some(44_100)));
                jobs.push(("float32", Some(96_000)));
            }
            for (fmt, rate) in jobs {
                let f = OutFormat::parse(fmt).unwrap();
                let name = format!("{stem}.{fmt}.{}.{}", rate.unwrap_or(0), f.extension());
                let r = export_one(
                    input,
                    &out.join(&name),
                    SpatialMode::Bypass,
                    ChannelLayout::Stereo,
                    GraphParams {
                        limiter_enabled: true,
                        ..GraphParams::default()
                    },
                    f,
                    rate,
                    true,
                    &cancel,
                    &mut |_| {},
                )
                .unwrap();
                report.insert(
                    name,
                    serde_json::json!({ "lufs": r.integrated_lufs, "lra": r.loudness_range_lu, "truePeak": r.true_peak_db, "samplePeak": r.sample_peak_db }),
                );
            }
            // the same audio through a track (a song only through the limiter, driven hard): pan, fader, balance, and one section of the strip at a time
            let (src, _) = audio_decode::decode_file(input).unwrap();
            let mut mem = audio_timeline::MemoryMedia::new();
            mem.insert("m", 2, &src.samples);
            let frames = src.frames() as u64;
            let track = |id: &str, kind| Track {
                id: id.into(),
                name: id.into(),
                kind,
                channels: 2,
                gain_db: 0.0,
                pan: 0.0,
                mute: false,
                solo: false,
                colour: None,
                folder: None,
                frozen: None,
                place: None,
                output: None,
                sends: vec![],
                strip: Strip::default(),
                clips: vec![],
            };
            let mut s = Session::new("ref", "test");
            s.id = "p".into();
            s.media.push(session_model::Media {
                id: "m".into(),
                path: input.display().to_string(),
                relative: None,
                sample_rate: src.spec.sample_rate,
                channels: 2,
                frames,
                fingerprint: None,
                recipe: None,
            });
            let mut a = track("a", TrackKind::Audio);
            a.clips.push(session_model::Clip {
                id: "c".into(),
                media: "m".into(),
                start: 0,
                offset: 0,
                length: frames,
                gain_db: 0.0,
                fade_in: 0,
                fade_out: 0,
                mute: false,
                reversed: false,
            });
            s.tracks = vec![a, track("master", TrackKind::Master)];
            type Set = fn(&mut Track);
            let sets: [(&str, Set); 7] = [
                ("plain", |_| {}),
                ("eq", |t| {
                    let e = &mut t.strip.eq;
                    e.enabled = true;
                    e.low_cut = true;
                    for (b, g) in e.bands.iter_mut().zip([6.0, -9.0, 4.0, -5.0]) {
                        b.gain_db = g;
                    }
                }),
                ("comp", |t| {
                    t.strip.comp.enabled = true;
                    t.strip.comp.threshold_db = -30.0;
                    t.strip.comp.ratio = 4.0;
                    t.strip.comp.makeup_db = 3.0;
                }),
                ("gate", |t| {
                    t.strip.gate.enabled = true;
                    t.strip.gate.threshold_db = -31.5;
                    t.strip.gate.range_db = -20.0;
                    t.strip.gate.release_ms = 20.0;
                }),
                ("limit", |t| {
                    t.strip.input_gain_db = 12.0;
                    t.strip.limiter.enabled = true;
                    t.strip.limiter.ceiling_db = -3.0;
                }),
                ("pan", |t| {
                    t.pan = 0.35;
                    t.gain_db = -4.5;
                }),
                ("balance", |t| {
                    t.strip.balance = -0.25;
                    t.strip.input_gain_db = -2.0;
                }),
            ];
            for (name, set) in sets {
                if name != "limit" && !stem.starts_with("probe_") {
                    continue;
                }
                let mut one = s.clone();
                set(&mut one.tracks[0]);
                session_model::validate(&one).unwrap();
                let samples =
                    audio_timeline::Timeline::new(&one).render_offline(&mem, 0, frames, 1024);
                let buf = AudioBuffer {
                    spec: src.spec,
                    samples,
                };
                write_wav(
                    &out.join(format!("{stem}.strip-{name}.wav")),
                    &buf,
                    WavFormat::Float32,
                    true,
                )
                .unwrap();
            }
        }
        std::fs::write(
            dir.join("report.json"),
            serde_json::to_string_pretty(&report).unwrap(),
        )
        .unwrap();
    }
}
