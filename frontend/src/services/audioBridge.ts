// The only module that talks to the native side. Everything crossing this boundary is control
// state, meter readings or summaries: audio samples never pass through IPC.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  Analysis, Band, ChannelTestEvent, MeasureKind, MeasureReport, ResumeStatus, DiagnosticsReport, Scope, Device, DevicesChanged, ExportFormat, ExportProgress, HrtfStatus, Mode, OutputSwitched, Params, PresetFile, PresetSummary, HrtfLibraryEntry, Probe, Sofa, Spectrum, Status, SystemVolume, Track, Venue,
  MonitorState, SpeakerSetting,
} from "./types";
import type { LibraryItem, LibraryScan } from "../lib/library";
import { isProject, PROJECT_EXTENSION, PROJECT_OPENS, type AbMatch, type ProjectLoad, type SessionLoad, type StemImport, type StemSet, type RecoveryInfo, type BackupItem, type TemplateItem, type RelinkMatch, type Consolidated } from "../lib/session";
import type { EngineHealth, GraphStatus } from "./types";
import type { ArmSetting, Ear, MonitorStatus, RecordDelay, RecordInput, Recorded, RecordShape, RecordStatus, StudioDoc, StudioOp, StudioRecoveryInfo, StudioStrip } from "../lib/studio";
import type { StripPreset } from "../lib/stripPresets";
import type { Recipe } from "../lib/instruments";
import type { Tone, TonePart, ToneSubject } from "../lib/tone";

export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (isTauri) return invoke<T>(cmd, args);
  const { mockInvoke } = await import("./mock");
  return mockInvoke(cmd, args) as Promise<T>;
}

type Unlisten = () => void;

async function on<T>(event: string, cb: (payload: T) => void): Promise<Unlisten> {
  if (isTauri) return listen<T>(event, (e) => cb(e.payload));
  const { mockListen } = await import("./mock");
  return mockListen(event, cb as (p: unknown) => void);
}

const AUDIO_EXTENSIONS = ["wav", "aiff", "aif", "aifc", "caf", "flac", "mp3", "mp2", "mp1", "m4a", "mp4", "aac", "alac", "ogg", "oga", "opus", "webm", "mka", "mkv"];

/** Bring the main window up, minimised or behind: what it asks must be seen. */
export const raiseMain = async () => { if (isTauri) await invoke("raise_main").catch(() => {}); };
/** File dialogs belong to the main window. Asked for from the second screen, it comes up first. */
const dialogs = async () => {
  if (!document.hasFocus()) await raiseMain();
  return import("@tauri-apps/plugin-dialog");
};

export const bridge = {
  // ---- devices
  listDevices: () => call<Device[]>("list_devices"),
  probeDevice: (selector: string | null) => call<Probe>("probe_device", { selector }),
  setDevice: (selector: string | null) => call<void>("set_device", { selector }),
  hwMeasure: (kind: MeasureKind, opts: { device?: string | null; exclusive?: boolean; channel?: number; file?: string | null } = {}) =>
    call<MeasureReport>("hw_measure", { kind, device: opts.device ?? null, input: null, exclusive: opts.exclusive ?? false, channel: opts.channel ?? null, file: opts.file ?? null }),
  hwResumeStart: (device: string | null) => call<ResumeStatus>("hw_resume_start", { device }),
  hwResumeStatus: () => call<ResumeStatus>("hw_resume_status"),
  hwResumeStop: () => call<ResumeStatus>("hw_resume_stop"),
  hrtfStatus: () => call<HrtfStatus>("hrtf_status"),
  hrtfCurrent: () => call<Sofa | null>("hrtf_current"),
  hrtfLibrary: () => call<HrtfLibraryEntry[]>("hrtf_library"),
  hrtfSelectBuiltin: (id: string) => call<Sofa>("hrtf_select_builtin", { id }),
  hrtfInspect: (path: string) => call<Sofa>("hrtf_inspect", { path }),
  hrtfSelectSofa: (path: string) => call<Sofa>("hrtf_select_sofa", { path }),
  hrtfUseDefault: () => call<void>("hrtf_use_default"),
  takeLaunchFile: () => call<{ path: string; autoplay: boolean } | null>("take_launch_file"),
  setLowLatency: (enabled: boolean) => call<void>("set_low_latency", { enabled }),
  setAutoSwitch: (enabled: boolean) => call<void>("set_auto_switch", { enabled }),

  // ---- presets
  listStripPresets: () => call<StripPreset[]>("list_strip_presets"),
  saveStripPreset: (name: string, strip: StudioStrip, overwrite: boolean) => call<void>("save_strip_preset", { name, strip, overwrite }),
  deleteStripPreset: (name: string) => call<void>("delete_strip_preset", { name }),
  listPresets: () => call<PresetSummary[]>("list_presets"),
  listVenues: () => call<Venue[]>("list_venues"),
  savePreset: (name: string, mode: Mode, params: Params, overwrite: boolean) => call<void>("save_preset", { name, mode, params, overwrite }),
  loadPreset: (name: string) => call<PresetFile>("load_preset", { name }),
  deletePreset: (name: string) => call<void>("delete_preset", { name }),

  // ---- transport
  loadTrack: (path: string) => call<Track>("load_track", { path }),
  /** Let go of what is loaded, as before anything was opened. */
  unloadTrack: () => call<void>("unload_track"),
  /** Close the application, once any unsaved work has been dealt with. */
  leaveApp: () => call<void>("leave_app"),
  play: () => call<void>("play"),
  pause: () => call<void>("pause"),
  stop: () => call<void>("stop"),
  seek: (secs: number) => call<void>("seek", { secs }),
  // The app has no volume of its own: this is the Windows volume of the selected output.
  getSystemVolume: () => call<SystemVolume | null>("get_system_volume"),
  setSystemVolume: (volume: number) => call<void>("set_system_volume", { volume }),
  setSystemMute: (muted: boolean) => call<void>("set_system_mute", { muted }),

  // ---- processing
  setMode: (mode: Mode) => call<Track | null>("set_mode", { mode }),
  setOutput: (layout: string) => call<Track | null>("set_output", { layout }),
  setParams: (params: Params) => call<void>("set_params", { params }),
  setMonitor: (m: MonitorState) => call<void>("set_monitor", { check: m.check, solo: m.solo, mute: m.mute }),
  setSpeakers: (levelDb: number, speakers: SpeakerSetting[]) => call<void>("set_speakers", { levelDb, speakers }),
  setTestSpeakers: (speakers: SpeakerSetting[]) => call<void>("set_test_speakers", { speakers }),
  abModes: (path: string, mode: Mode, params: Params) => call<{ matchDb: number }>("ab_modes", { path, mode, params }),
  eqResponse: (bands: Band[], points: number, sampleRate: number) =>
    call<number[]>("eq_response", { bands, points, sampleRate }),

  // ---- analysis / export
  waveform: (path: string, bins: number) => call<number[]>("waveform", { path, bins }),
  analyzeFile: (path: string) => call<Analysis>("analyze_file", { path }),
  exportBatch: (a: {
    inputs: string[]; outputDir: string | null; outputFile: string | null; mode: Mode; params: Params;
    format: ExportFormat; rate: number | null; overwrite: boolean;
    /** Speaker-layout JSON (see lib/layout.ts); when set it replaces the spatial mode for this export. */
    layout?: string | null; layoutBassManagement?: boolean;
  }) => call<void>("export_batch", { layout: null, layoutBassManagement: false, ...a }),
  layoutSave: (path: string, text: string) => call<void>("layout_save", { path, text }),
  layoutLoad: (path: string) => call<string>("layout_load", { path }),
  spectrum: () => call<Spectrum | null>("spectrum"),
  scope: () => call<Scope | null>("scope"),
  libraryScan: (folder: string) => call<LibraryScan>("library_scan", { folder }),
  libraryInspect: (paths: string[]) => call<LibraryItem[]>("library_inspect", { paths }),
  diagnosticsReport: () => call<DiagnosticsReport>("diagnostics_report"),
  openLogFolder: () => call<void>("open_log_folder"),
  graphStatus: () => call<GraphStatus | null>("graph_status"),
  engineHealth: () => call<EngineHealth>("engine_health"),
  thirdPartyNotice: (name: string) => call<string>("third_party_notice", { name }),
  eqAutoGain: (bands: Band[]) => call<number>("eq_auto_gain", { bands }),
  abMatch: (input: string, mode: Mode, params: Params) => call<AbMatch>("ab_match", { input, mode, params }),
  importStems: (paths: string[]) => call<StemImport>("import_stems", { paths }),
  projectSave: (path: string, text: string, page: string) => call<StudioDoc>("project_save", { path, text, page }),
  projectOpen: (path: string) => call<ProjectLoad>("project_open", { path }),
  /** Whether the pages beside the Studio hold changes that are not in the project's file. */
  projectChanged: (changed: boolean) => call<void>("project_changed", { changed }),
  studioState: () => call<StudioDoc>("studio_state"),
  recordInputs: () => call<RecordInput[]>("record_inputs"),
  /** Hear the inputs of these tracks, or of none. */
  monitorSet: (ears: Ear[]) => call<void>("monitor_set", { ears }),
  monitorStatus: () => call<MonitorStatus | null>("monitor_status"),
  /** The delay remembered for the output in use and an input, or null. */
  recordDelay: (input: string | null) => call<number | null>("record_delay", { input }),
  /** Plays ten short chirps and hears them with the input. */
  recordMeasure: (input: string | null) => call<RecordDelay>("record_measure", { input }),
  recordStart: (arms: (ArmSetting & { track: string | null })[], at: number, shape: RecordShape | null = null) => call<RecordStatus>("record_start", { arms, at, shape }),
  recordStatus: () => call<RecordStatus | null>("record_status"),
  recordStop: () => call<Recorded>("record_stop"),
  /** Bring back the takes of an unfinished recording; with `discard`, leave them where they are on disk and forget them. */
  recordRecover: (discard = false) => call<Recorded | null>("record_recover", { discard }),
  studioImport: (paths: string[], at?: number, track?: string) => call<StudioDoc>("studio_import", { paths, at: at ?? null, track: track ?? null }),
  /** Put a part on the timeline, or change the one a clip plays (`alone`: only for that clip). */
  studioPart: (edit: { clip?: string; alone?: boolean; track?: string; at?: number; recipe: Recipe }) => call<{ studio: StudioDoc; clip: string }>("studio_part", { edit }),
  studioBounce: (id: string) => call<StudioDoc>("studio_bounce", { id }),
  studioTone: (of: ToneSubject, other: ToneSubject | null, part: TonePart, span: [number, number] | null) => call<Tone>("studio_tone", { of, other, part, span }),
  /** Play a sound by itself, in the place of the one before; nothing stops it. Returns its length in seconds. */
  audition: (what: { kind: "file"; path: string } | { kind: "note"; recipe: Recipe; pitch: number; velocity: number } | { kind: "part"; recipe: Recipe } | null) => call<number>("audition", { what }),
  /** Hold a setting at a value over its lane while a hand moves it; null lets it go. */
  studioRide: (track: string, param: string, value: number | null) => call<void>("studio_ride", { track, param, value }),
  /** Load a file into an effect of a channel: the impulse response of a convolution reverb. */
  studioLoadInto: (track: string, insert: string, path: string) => call<StudioDoc>("studio_load_into", { track, insert, path }),
  studioDo: (op: StudioOp) => call<StudioDoc>("studio_do", { op }),
  studioUndo: () => call<StudioDoc>("studio_undo"),
  studioArchive: (dir: string) => call<{ session: string; files: number; bytes: number }>("studio_archive", { dir }),
  studioSetLoop: (range: [number, number] | null) => call<StudioDoc>("studio_set_loop", { range }),
  studioRedo: () => call<StudioDoc>("studio_redo"),
  studioRecoveryPending: () => call<StudioRecoveryInfo | null>("studio_recovery_pending"),
  studioRecoveryResolve: (restore: boolean) => call<StudioDoc>("studio_recovery_resolve", { restore }),
  studioLevels: () => call<Record<string, number>>("studio_levels"),
  studioWaveform: (media: string, from: number, to: number, buckets: number) => call<number[]>("studio_waveform", { media, from, to, buckets }),
  /** Make the engine hold the studio's timeline (paused at the start) unless it already does. */
  studioPrepare: () => call<Track>("studio_prepare"),
  studioNew: () => call<StudioDoc>("studio_new"),
  queueMissing: (paths: string[]) => call<string[]>("queue_missing", { paths }),
  mediaRelinkSearch: (queue: string[], folders: string[]) => call<RelinkMatch[]>("media_relink_search", { queue, folders }),
  sessionConsolidate: (text: string, dest: string, name: string) => call<Consolidated>("session_consolidate", { text, dest, name }),
  backupList: () => call<BackupItem[]>("backup_list"),
  backupNow: (text: string) => call<BackupItem | null>("backup_now", { text }),
  backupRestore: (path: string) => call<ProjectLoad>("backup_restore", { path }),
  backupDelete: (path: string) => call<void>("backup_delete", { path }),
  templateList: () => call<TemplateItem[]>("template_list"),
  templateSave: (name: string, text: string, overwrite: boolean) => call<TemplateItem>("template_save", { name, text, overwrite }),
  templateNewProject: (name: string) => call<SessionLoad>("template_new_project", { name }),
  templateDelete: (name: string) => call<void>("template_delete", { name }),
  recoveryPending: () => call<RecoveryInfo | null>("recovery_pending"),
  recoveryResolve: () => call<void>("recovery_resolve"),
  autosaveWrite: (text: string) => call<void>("autosave_write", { text }),
  exportStems: (a: {
    input: string; outputDir: string; mode: Mode; params: Params; bits: "pcm16" | "pcm24" | "pcm32" | "float32";
    rate: number | null; overwrite: boolean; layout?: string | null; layoutBassManagement?: boolean;
  }) => call<StemSet>("export_stems", { layout: null, layoutBassManagement: false, ...a }),
  cancelExport: () => call<void>("cancel_export"),

  // ---- channel test
  startChannelTest: (layout: string, device: string | null, channel: number | null = null, noise: SpeakerSetting[] | null = null) => call<void>("start_channel_test", { layout, device, channel, noise }),
  stopChannelTest: () => call<void>("stop_channel_test"),

  // ---- events
  onStatus: (cb: (s: Status | null) => void) => on<Status | null>("engine-status", cb),
  onChannelTest: (cb: (e: ChannelTestEvent) => void) => on<ChannelTestEvent>("channel-test", cb),
  onExportProgress: (cb: (p: ExportProgress) => void) => on<ExportProgress>("export-progress", cb),
  onOutputSwitched: (cb: (e: OutputSwitched) => void) => on<OutputSwitched>("output-switched", cb),
  onSystemVolume: (cb: (v: SystemVolume) => void) => on<SystemVolume>("system-volume", cb),
  onDevicesChanged: (cb: (e: DevicesChanged) => void) => on<DevicesChanged>("devices-changed", cb),
  onCloseRequested: (cb: () => void) => on<null>("close-requested", cb),
  onDeviceFollowFailed: (cb: (message: string) => void) => on<string>("device-follow-failed", cb),

  // ---- files
  async pickAudioFile(): Promise<string | null> {
    if (!isTauri) return "C:\\Demo\\Pink Study.wav";
    const { open } = await dialogs();
    const r = await open({ multiple: false, directory: false, filters: [{ name: "Audio and projects", extensions: [...AUDIO_EXTENSIONS, ...PROJECT_OPENS] }, { name: "Vyomdhvani project", extensions: PROJECT_OPENS }, { name: "All files", extensions: ["*"] }] });
    return typeof r === "string" ? r : null;
  },
  async pickSofaFile(): Promise<string | null> {
    if (!isTauri) return "C:\\Demo\\demo_head.sofa";
    const { open } = await dialogs();
    const r = await open({ multiple: false, directory: false, filters: [{ name: "SOFA HRTF", extensions: ["sofa"] }] });
    return typeof r === "string" ? r : null;
  },
  async pickAudioFiles(): Promise<string[]> {
    if (!isTauri) return ["C:\\Demo\\Second Take.wav", "C:\\Demo\\Third Take.flac"];
    const { open } = await dialogs();
    const r = await open({ multiple: true, directory: false, filters: [{ name: "Audio", extensions: AUDIO_EXTENSIONS }, { name: "All files", extensions: ["*"] }] });
    return Array.isArray(r) ? r : typeof r === "string" ? [r] : [];
  },
  async pickFolder(): Promise<string | null> {
    if (!isTauri) return "C:\\Exports";
    const { open } = await dialogs();
    const r = await open({ directory: true, multiple: false });
    return typeof r === "string" ? r : null;
  },
  async pickLayoutOpen(): Promise<string | null> {
    if (!isTauri) return "C:\\Demo\\studio.layout.json";
    const { open } = await dialogs();
    const r = await open({ multiple: false, directory: false, filters: [{ name: "Speaker layout", extensions: ["json"] }] });
    return typeof r === "string" ? r : null;
  },
  async pickLayoutSave(defaultName: string): Promise<string | null> {
    if (!isTauri) return `C:\\Demo\\${defaultName}`;
    const { save } = await dialogs();
    return save({ defaultPath: defaultName, filters: [{ name: "Speaker layout", extensions: ["json"] }] });
  },
  /** A stems.json manifest, or the mono stem files themselves in channel order. */
  async pickStems(): Promise<string[]> {
    if (!isTauri) return ["C:\\Exports\\Pink Study_stems\\stems.json"];
    const { open } = await dialogs();
    const r = await open({ multiple: true, directory: false, filters: [{ name: "Stems (manifest or WAV files)", extensions: ["json", "wav"] }] });
    return Array.isArray(r) ? r : typeof r === "string" ? [r] : [];
  },
  async pickProjectOpen(): Promise<string | null> {
    if (!isTauri) return "C:\\Demo\\Project.vyom";
    const { open } = await dialogs();
    const r = await open({ multiple: false, directory: false, filters: [{ name: "Vyomdhvani project", extensions: PROJECT_OPENS }] });
    return typeof r === "string" ? r : null;
  },
  async pickProjectSave(defaultName: string): Promise<string | null> {
    if (!isTauri) return `C:\\Demo\\${defaultName}`;
    const { save } = await dialogs();
    return save({ defaultPath: defaultName, filters: [{ name: "Vyomdhvani project", extensions: [PROJECT_EXTENSION] }] });
  },
  async pickSavePath(defaultName: string): Promise<string | null> {
    if (!isTauri) return `C:\\Exports\\${defaultName}`;
    const { save } = await dialogs();
    const ext = defaultName.split(".").pop() ?? "wav";
    return save({ defaultPath: defaultName, filters: [{ name: ext.toUpperCase(), extensions: [ext] }] });
  },
  /** Files dropped onto the window (native paths). */
  async onFileDrop(cb: (paths: string[]) => void, onHover?: (over: boolean) => void): Promise<Unlisten> {
    if (!isTauri) return () => {};
    const { getCurrentWebview } = await import("@tauri-apps/api/webview");
    const take = (paths: string[]) => { onHover?.(false); cb(paths.filter((p) => isProject(p) || AUDIO_EXTENSIONS.includes(p.split(".").pop()?.toLowerCase() ?? ""))); };
    const own = await getCurrentWebview().onDragDropEvent((e) => {
      const t = e.payload.type;
      if (t === "enter" || t === "over") onHover?.(true);
      else if (t === "leave") onHover?.(false);
      else if (t === "drop") take(e.payload.paths);
    });
    // the second screen has no code of its own, so what is dropped there is heard here
    const target = { kind: "WebviewWindow" as const, label: "second" };
    const other = await Promise.all([
      listen("tauri://drag-enter", () => onHover?.(true), { target }),
      listen("tauri://drag-leave", () => onHover?.(false), { target }),
      listen<{ paths: string[] }>("tauri://drag-drop", (e) => take(e.payload.paths), { target }),
    ]);
    return () => { own(); other.forEach((off) => off()); };
  },
};
