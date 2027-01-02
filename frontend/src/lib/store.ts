// Tiny external store. Components subscribe through selectors, so the 30 Hz status stream only
// re-renders the pieces that read it. Selectors must return stable values (primitives or
// references that only change when the underlying data changes).

import { copy as copySlot, EMPTY_SLOTS, recall as recallSlot, store as slotsStore, swap as swapSlots, type SlotId, type Slots } from "./slots";
import { defaultObjects, fitObjects, type ObjectPos, type ObjectsTarget } from "./objects";
import { friendlyError, isDeviceUnavailable } from "./errors";
import { applyPreset, type EqPreset } from "./eqPresets";
import { cloneFx } from "./fxDefaults";
import { emptyHistory, recordEdit, redoStep, undoStep, type History, type Snapshot } from "./history";
import { afterClip, barFrames, findClip, silentTake, snapFrame, type ArmSetting, type Ear, type MonitorStatus, type RecordInput, type Recorded, type RecordMode, type RecordShape, type RecordStatus, type StudioDoc, type StudioOp, type StudioRecoveryInfo } from "./studio";
import { mergeItems, sanitiseItems, type LibraryItem } from "./library";
import { formatDiagnostics } from "./diagnostics";
import { defaultSessionName, type AbMatch, type BackupItem, type RecoveryInfo, type TemplateItem, SESSION_FORMAT, SESSION_VERSION, isProject, PROJECT_EXTENSION, projectFileName, type ProjectLoad, type SessionDoc, type StemImport, type StemSet } from "./session";
import { DEFAULT_ORDER, effectiveOrder, moveStage, stageEnabled, type FxStageKey } from "./fxChain";
import {
  addSpeaker, checkLayout, distanceDelays, domeLayout, layoutFromJson, layoutToJson, PRESETS, removeSpeaker, ringLayout, updateSpeaker,
  type CustomLayout, type LayoutSpeaker,
} from "./layout";
import { migrateMode, MONITOR_OFF, SPACE_DEFAULT, UPMIX_DEFAULT, VIRTUAL_DEFAULT, withListenOn, spaceParts } from "./spatial";
import { cleanSetup, DIM_DB, LEVEL_MIN, MAX_PROFILES, outputKey, roomOf, speakersOf, toEngine, type Room, type SpeakerCal, type SpeakerSetup } from "./speakers";
import { channelNames } from "./format";
import { useSyncExternalStore } from "react";
import { bridge } from "../services/audioBridge";
import type {
  Downmix,
  Analysis, Band, ChannelTestEvent, Device, ExportFormat, ExportProgress, ExportResult, Fx, HrtfStatus, Mode, ModeKind, MonitorState, Params, PresetSummary, HrtfLibraryEntry, Probe, Sofa, SpeakerSetting, Status, SystemVolume, Track, Venue,
} from "../services/types";

const PAGE_IDS = ["bench", "library", "studio", "spatial", "eq", "dsp", "mastering", "devices", "export", "guide", "settings"] as const;
/** The workspaces the second screen can show. */
export type SecondView = "mixer" | "fx" | "routing" | "room" | "analyse" | "spatial" | "eq" | "dsp" | "mastering" | "library" | "devices";
export type PageId = (typeof PAGE_IDS)[number];

export type ReduceMotion = "system" | "on" | "off";

export const DEFAULT_BANDS: Band[] = [
  { kind: "lowShelf", freq: 80, gainDb: 0, q: 0.71 },
  { kind: "peaking", freq: 200, gainDb: 0, q: 1 },
  { kind: "peaking", freq: 500, gainDb: 0, q: 1 },
  { kind: "peaking", freq: 1000, gainDb: 0, q: 1 },
  { kind: "peaking", freq: 2500, gainDb: 0, q: 1 },
  { kind: "peaking", freq: 6000, gainDb: 0, q: 1 },
  { kind: "highShelf", freq: 12000, gainDb: 0, q: 0.71 },
];

export const DEFAULT_DOWNMIX: Downmix = { centreDb: -3, surroundDb: -3, heightDb: -3, lfeDb: -60, headroom: true };

export const DEFAULT_PARAMS: Params = {
  gainDb: 0, limiterEnabled: true, limiterCeilingDb: -1, bassManagement: false, eq: DEFAULT_BANDS, fx: cloneFx(), eqSolo: null, eqAutoGain: false, downmix: DEFAULT_DOWNMIX,
};

export const DEFAULT_MODES = {
  bypass: { kind: "bypass" } as Mode,
  orbit: { kind: "orbit", periodSecs: 20, mix: 0.5, depth: 0.5 } as Mode,
  upmix: UPMIX_DEFAULT as Mode,
  space3d: SPACE_DEFAULT as Mode,
  binauralOrbit: { kind: "binauralOrbit", periodSecs: 20, mix: 0.6, elevationDeg: 0 } as Mode,
  virtualSurround: VIRTUAL_DEFAULT as Mode,
  objects: { kind: "objects", target: "headphones", listenerYaw: 0, objects: defaultObjects(2) } as Mode,
};

/**
 * The custom speaker array in effect. Objects mode renders only to the standard 5.1 / 7.1 layouts or headphones, so while it
 * is on no custom array applies: otherwise export (which lets an array replace the mode) would not match playback.
 */
export function activeCustomLayout<L>(s: { layoutActive: boolean; layout: L | null; mode: Mode }): L | null {
  return s.layoutActive && s.layout && s.mode.kind !== "objects" ? s.layout : null;
}

/** The queue entry that stands for the Studio's mix instead of a file (MIX_INPUT in app/src-tauri/src/studio.rs). */
export const STUDIO_MIX = "studio:mix";

export interface ExportJob {
  state: "idle" | "running" | "done" | "cancelled" | "error";
  fraction: number;
  jobIndex: number;
  jobCount: number;
  file: string;
  results: ExportResult[];
  error?: string;
}

/** One render of a batch: the same source written in one way. "current" uses the processing chain and mode as they are; the others write that speaker layout. */
export interface ExportRender {
  id: string;
  name: string;
  kind: "current" | "stereo" | "5.1" | "7.1" | "7.1.4";
  format: ExportFormat;
  /** "src" or a rate in Hz. */
  rate: string;
  enabled: boolean;
}

export const RENDER_PRESETS: Record<string, Omit<ExportRender, "id" | "enabled">> = {
  master: { name: "Master", kind: "current", format: "float32", rate: "src" },
  surround51: { name: "5.1 render", kind: "5.1", format: "pcm24", rate: "48000" },
  surround71: { name: "7.1 render", kind: "7.1", format: "pcm24", rate: "48000" },
  surround714: { name: "7.1.4 room render", kind: "7.1.4", format: "pcm24", rate: "48000" },
  stereo: { name: "Stereo render", kind: "stereo", format: "pcm24", rate: "48000" },
  flac: { name: "FLAC copy", kind: "current", format: "flac24", rate: "src" },
};

/** While a batch of renders runs: what the finished ones wrote, so the progress of the next one adds to it. */
let renderBatch: { results: ExportResult[]; index: number; total: number; names: string[]; cancelled: boolean; wake: (() => void) | null } | null = null;

const IDLE_EXPORT: ExportJob = { state: "idle", fraction: 0, jobIndex: 0, jobCount: 0, file: "", results: [] };

export type LeaveWhy = "close" | "new" | "open";
export type LeaveAnswer = "save" | "discard" | "cancel";

export interface State {
  page: PageId;
  /** What the second screen shows; null while it is closed. */
  second: SecondView | null;
  /** The channel whose effects the second screen shows. */
  fxTrack: string | null;
  /** Topic shown on the Guide page. */
  guideTopic: string;
  /** Tracks in play order; `queueIndex` is the one loaded (-1 when none). */
  queue: string[];
  queueIndex: number;
  /** The custom speaker array being designed, if any. */
  layout: CustomLayout | null;
  /** Export to the custom array instead of the standard spatial mode. */
  layoutActive: boolean;
  /** Send the low end to the subwoofers and high-pass the mains when exporting the array. */
  layoutBass: boolean;
  layoutSelected: string | null;
  layoutPast: CustomLayout[];
  layoutFuture: CustomLayout[];
  status: Status | null;
  track: Track | null;
  mode: Mode;
  modeMemory: Record<ModeKind, Mode>;
  /** Listening checks in effect; not saved. */
  monitor: MonitorState;
  /** For Original, which has no output setting of its own: what the listener is using. */
  listenOn: "speakers" | "headphones";
  /** While comparing with Original at matched loudness: what to return to. */
  modeAb: { mode: Mode; gainDb: number; matchDb: number } | null;
  params: Params;
  /** The channel whose EQ curve is being edited, by its place in the source; null is the curve they all share. */
  eqChannel: number | null;
  /** What is being listened to by itself, and since when (ms) and for how long (seconds). */
  auditioning: { key: string; since: number; secs: number } | null;
  /** Windows volume of the selected output (the app has none of its own); null = no control. */
  systemVolume: SystemVolume | null;
  waveform: Float32Array | null;
  analysis: Analysis | null;
  analyzing: boolean;
  hrtf: HrtfStatus | null;
  /** The SOFA HRTF in use; null is the built-in generic HRTF. */
  sofa: Sofa | null;
  /** Measured HRTF sets that ship with the app. */
  hrtfLibrary: HrtfLibraryEntry[];
  presets: PresetSummary[];
  /** The presets last used, by what they set: shown as in use, or as changed since. */
  used: { eq?: string; venue?: string; spatial?: { name: string; as: string } };
  venues: Venue[];
  devices: Device[];
  deviceId: string | null; // null = system default
  /** Speaker calibration of every output, and the profiles kept by name. */
  speakers: SpeakerSetup;
  /** How loud the speakers are driven for listening. Back at full level on every launch. */
  listen: { levelDb: number; dim: boolean };
  /** Set when a chosen output could not be used; the Devices page offers the recovery steps. */
  deviceProblem: { message: string } | null;
  lowLatency: boolean;
  /** Switch to newly connected outputs automatically (while following Windows). */
  autoSwitch: boolean;
  probe: Probe | null;
  probing: boolean;
  channelTest: ChannelTestEvent | null;
  /** Layout of the channel test last started (the event itself carries only the channel). */
  channelTestLayout: string | null;
  /** The speaker-by-speaker check on the Devices page: what is playing, what is being asked, and what the user confirmed. */
  channelCheck: { layout: string; playing: string | null; asking: string | null; results: Record<string, "heard" | "silent"> };
  exportJob: ExportJob;
  exportRenders: ExportRender[];
  /** The render the Format panel edits. */
  exportRender: string;
  exportInputs: string[];
  /** Files the library knows about (saved). */
  library: LibraryItem[];
  libraryBusy: boolean;
  settings: { reduceMotion: ReduceMotion };
  diagnostics: { state: "idle" | "loading" | "ready" | "error"; text: string; error?: string };
  /** Set while the original is being compared against the processed signal (B). `saved` is what A restores. */
  ab: (AbMatch & { saved: Params }) | null;
  /** Two saved sets of processing settings to switch between. Kept for the session, not saved to disk. */
  slots: Slots;
  /** Result of the last stem export. */
  stems: { state: "idle" | "running" | "done" | "error"; sets: StemSet[]; error?: string };
  busy: string | null;
  /** Steps available to undo and redo (parameter-edit history). */
  undoDepth: number;
  redoDepth: number;
  notice: { text: string; tone: "info" | "error" } | null;
  dragOver: boolean;
  /** Work found from a run that did not close cleanly, waiting for the user to restore or discard it. */
  recovery: RecoveryInfo | null;
  /** Studio work found from a run that did not close cleanly, waiting for the user to restore or discard it. */
  studioRecovery: StudioRecoveryInfo | null;
  /** Loop on: when what is playing reaches its end, it starts again from the beginning. */
  loop: boolean;
  /** Versions of sessions kept by the backup system, newest first. */
  backups: BackupItem[];
  templates: TemplateItem[];
  /** Queue entries that are not on disk. */
  queueMissing: string[];
  /** The production studio's session, as the application holds it, and the clip selected on the timeline. */
  studio: StudioDoc | null;
  studioSel: string | null;
  /** Where the user put the playhead on the timeline (frames), used when the engine is not playing the timeline. */
  studioCursor: number;
  /** What moving a control does to its automation while the timeline plays. */
  autoMode: "read" | "touch" | "latch";
  /** Settings a hand holds while it records automation, by `<track>|<setting>`. */
  rides: Record<string, number>;
  /** The marker selected on the ruler or in the markers list. */
  studioMarker: string | null;
  /** The track the Track panel shows, when no clip is selected. */
  studioTrack: string | null;
  /** Tracks armed for recording, and the input each records from. */
  armed: Record<string, ArmSetting>;
  recordInputs: RecordInput[];
  /** How the inputs that are heard are doing; null while none is. */
  ears: MonitorStatus | null;
  /** The recording in progress, or null. */
  recording: RecordStatus | null;
  /** What the recording in progress does with the range on the ruler. */
  recordShape: RecordShape | null;
  recordMode: RecordMode;
  /** Folders (bus ids) whose member tracks are folded away in the arrangement. */
  foldedFolders: string[];
  /** The question about unsaved Studio work: what the user is about to do, and the session's name. */
  leaving: { why: LeaveWhy; name: string } | null;
  /** Counts the times everything was started afresh; the pages are drawn anew when it changes. */
  workspace: number;
}

const LS = "vyomdhvani.settings.v1";

function loadSaved(): Partial<State> {
  try {
    const raw = localStorage.getItem(LS);
    return raw ? (JSON.parse(raw) as Partial<State>) : {};
  } catch {
    return {};
  }
}

/** What the next launch starts with: the output, the library list and the preferences. The work itself is only ever kept in a session file. */
function persist(s: State) {
  try {
    localStorage.setItem(
      LS,
      JSON.stringify({ deviceId: s.deviceId, lowLatency: s.lowLatency, autoSwitch: s.autoSwitch, library: s.library, settings: s.settings, speakers: s.speakers }),
    );
  } catch {
    /* storage unavailable: settings simply do not persist */
  }
}

const saved = loadSaved();

/** Everything that belongs to the work, on every page, as it is before anything was opened. */
const freshWork = () => ({
  queue: [], queueIndex: -1, queueMissing: [],
  layout: null, layoutActive: false, layoutBass: false, layoutSelected: null, layoutPast: [], layoutFuture: [],
  track: null, status: null, waveform: null, analysis: null, analyzing: false,
  mode: migrateMode(DEFAULT_MODES.bypass),
  modeMemory: Object.fromEntries(Object.entries(DEFAULT_MODES).map(([k, m]) => [k, k === "orbit" || k === "binauralOrbit" ? m : migrateMode(m)])) as Record<ModeKind, Mode>,
  params: { ...DEFAULT_PARAMS },
  monitor: MONITOR_OFF, listenOn: "speakers", modeAb: null, ab: null, slots: EMPTY_SLOTS, loop: false,
  channelTest: null, channelTestLayout: null, channelCheck: { layout: "stereo", playing: null, asking: null, results: {} },
  exportRenders: [{ id: "r1", ...RENDER_PRESETS.master, enabled: true }], exportRender: "r1", exportInputs: [],
  stems: { state: "idle", sets: [] },
  eqChannel: null, auditioning: null,
  studio: null, studioSel: null, studioCursor: 0, autoMode: "read", rides: {}, studioMarker: null, studioTrack: null, armed: {}, recording: null, recordShape: null, foldedFolders: [],
}) satisfies Partial<State>;

/** The Studio's view, track size and dock: kept while the application runs, so that going to another page and back changes nothing. */
const VIEW_KEYS = ["studio.edMode", "studio.view", "studio.density", "studio.dockMode", "studio.dockH"];
export function remembered(key: string, fallback: string | number | boolean): string | number | boolean {
  try { const v = sessionStorage.getItem(`vyomdhvani.${key}`); return v === null ? fallback : (JSON.parse(v) as string | number | boolean); } catch { return fallback; }
}
export function remember(key: string, value: string | number | boolean) {
  try { sessionStorage.setItem(`vyomdhvani.${key}`, JSON.stringify(value)); } catch { /* storage unavailable: the choice just is not kept */ }
}

/** The application opens on the Bench's "Put a signal on the bench" screen. The first file opened there leads on to Spatial. */
let opening = true;

let state: State = {
  ...freshWork(),
  page: "bench",
  second: null,
  fxTrack: null,
  guideTopic: "overview",
  systemVolume: null,
  hrtf: null,
  sofa: null,
  hrtfLibrary: [],
  presets: [],
  used: {},
  venues: [],
  devices: [],
  deviceId: saved.deviceId ?? null,
  speakers: cleanSetup(saved.speakers),
  listen: { levelDb: 0, dim: false },
  deviceProblem: null,
  lowLatency: saved.lowLatency ?? false,
  autoSwitch: saved.autoSwitch ?? true,
  probe: null,
  probing: false,
  exportJob: IDLE_EXPORT,
  library: sanitiseItems((saved as { library?: unknown }).library),
  libraryBusy: false,
  settings: { reduceMotion: (["system", "on", "off"] as const).includes((saved as { settings?: { reduceMotion?: ReduceMotion } }).settings?.reduceMotion as ReduceMotion) ? (saved as { settings: { reduceMotion: ReduceMotion } }).settings.reduceMotion : "system" },
  diagnostics: { state: "idle", text: "" },
  undoDepth: 0,
  redoDepth: 0,
  busy: null,
  notice: null,
  dragOver: false,
  recovery: null,
  studioRecovery: null,
  backups: [],
  templates: [],
  recordInputs: [],
  ears: null,
  recordMode: "free",
  leaving: null,
  workspace: 0,
};

const listeners = new Set<() => void>();

export const store = {
  get: () => state,
  subscribe(cb: () => void) {
    listeners.add(cb);
    return () => void listeners.delete(cb);
  },
  set(patch: Partial<State>) {
    state = { ...state, ...patch };
    listeners.forEach((l) => l());
  },
};

export function useStore<T>(selector: (s: State) => T): T {
  return useSyncExternalStore(store.subscribe, () => selector(state), () => selector(state));
}

// ------------------------------------------------------------------ helpers

/** What a preset of the sound keeps, to tell whether anything has changed since. */
export const soundOf = (s: State) => JSON.stringify([s.mode, s.params]);

let noticeTimer: number | undefined;
export function notify(text: string, tone: "info" | "error" = "info") {
  store.set({ notice: { text, tone } });
  window.clearTimeout(noticeTimer);
  noticeTimer = window.setTimeout(() => store.set({ notice: null }), tone === "error" ? 7000 : 3500);
}

const msg = (e: unknown) => friendlyError(e instanceof Error ? e.message : String(e));

async function guarded<T>(label: string | null, fn: () => Promise<T>): Promise<T | undefined> {
  if (label) store.set({ busy: label });
  try {
    return await fn();
  } catch (e) {
    notify(msg(e), "error");
    return undefined;
  } finally {
    if (label) store.set({ busy: null });
  }
}

/** Run calls strictly one after another (mode changes may rebuild the output stream). */
let chain: Promise<unknown> = Promise.resolve();
function serial<T>(fn: () => Promise<T>): Promise<T | undefined> {
  const next = chain.then(fn, fn).catch((e) => {
    notify(msg(e), "error");
    return undefined;
  });
  chain = next;
  return next as Promise<T | undefined>;
}

/** Leading+trailing throttle for slider streams. */
function throttled<A extends unknown[]>(fn: (...a: A) => void, ms: number) {
  let last = 0;
  let timer: number | undefined;
  let pending: A | null = null;
  const call = (...a: A) => {
    const now = performance.now();
    if (now - last >= ms) {
      last = now;
      fn(...a);
    } else {
      pending = a;
      if (timer === undefined) {
        timer = window.setTimeout(() => {
          timer = undefined;
          last = performance.now();
          if (pending) fn(...pending);
          pending = null;
        }, ms - (now - last));
      }
    }
  };
  /** Drop a send that is still waiting, for a caller that is about to send newer state directly. */
  call.cancel = () => {
    pending = null;
    if (timer !== undefined) window.clearTimeout(timer);
    timer = undefined;
  };
  return call;
}

const pushParams = throttled((p: Params) => void serial(() => bridge.setParams(p)), 40);
const pushMode = throttled((m: Mode) => void serial(async () => applyTrack(await bridge.setMode(m))), 40);
const pushVolume = throttled((v: number) => void bridge.setSystemVolume(v).catch((e) => notify(msg(e), "error")), 30);

/** What the engine was last told about the speakers. */
let toldSpeakers = "";
const pushSpeakers = throttled((levelDb: number, each: SpeakerSetting[]) => void serial(() => bridge.setSpeakers(levelDb, each)).catch((e) => { toldSpeakers = ""; notify(msg(e), "error"); }), 40);
/** Keep the engine on the calibration of the output and layout in use, whichever of them changed. */
function followSpeakers() {
  const s = store.get();
  const layout = s.track?.outputLayout ?? "stereo", room = roomOf(s.speakers, outputKey(s.deviceId, s.devices));
  const each = room.on ? toEngine(speakersOf(room, layout, channelNames(layout).length)) : [];
  const level = Math.max(LEVEL_MIN, s.listen.levelDb + (s.listen.dim ? DIM_DB : 0));
  const now = JSON.stringify([level, each]);
  if (now === toldSpeakers) return;
  toldSpeakers = now;
  pushSpeakers(level, each);
}

function applyTrack(t: Track | null | undefined) {
  if (t) store.set({ track: t });
}

// ------------------------------------------------------------------ autosave

/** What the pages beside the Studio hold, apart from which track is playing and where. */
function workKey(): string {
  const s = store.get();
  return JSON.stringify([s.mode, s.params, s.queue, s.sofa?.path ?? null, s.layoutActive, s.layoutBass, s.layoutActive ? activeCustomLayout(s) : null]);
}
/** The same as it is in the project's file; null while the work is in no file. */
let projectKey: string | null = null;
let toldChanged = false;
const pagesChanged = () => projectKey !== null && projectKey !== workKey();
function tellChanged() {
  const now = pagesChanged();
  if (now === toldChanged) return;
  toldChanged = now;
  void bridge.projectChanged(now).catch(() => {});
}
function inProject(key: string | null) {
  projectKey = key;
  tellChanged();
}
// closing the window is decided outside the interface, so it is told as soon as something differs
let changeTimer: number | undefined;
let seen: unknown[] = [];
store.subscribe(() => {
  if (projectKey === null) return;
  const s = store.get(), now = [s.mode, s.params, s.queue, s.sofa, s.layout, s.layoutActive, s.layoutBass];
  if (now.every((x, i) => x === seen[i])) return;
  seen = now;
  window.clearTimeout(changeTimer);
  changeTimer = window.setTimeout(tellChanged, 200);
});

/** How often the work is autosaved when it has changed (milliseconds). */
export const AUTOSAVE_INTERVAL_MS = 30_000;

/** What counts as a change worth saving: everything in a session except where playback happens to be. */
function autosaveKey(): string {
  const s = store.get();
  return JSON.stringify([s.mode, s.params, s.queue, s.queueIndex, s.sofa?.path ?? null, s.layoutActive, s.layoutBass, s.layoutActive ? activeCustomLayout(s) : null]);
}

let autosaveTimer: number | undefined;
/** The work as it was last autosaved, or as it is with nothing done yet. */
let autosaved = "";
export function stopAutosave() {
  if (autosaveTimer !== undefined) window.clearInterval(autosaveTimer);
  autosaveTimer = undefined;
}
export function startAutosave(intervalMs = AUTOSAVE_INTERVAL_MS) {
  if (autosaveTimer !== undefined) return;
  autosaved = autosaveKey(); // what is already on disk or on screen at start needs no autosave
  autosaveTimer = window.setInterval(() => {
    // the recovered work is kept on disk until the user has restored or discarded it
    if (store.get().recovery) return;
    const key = autosaveKey();
    if (key === autosaved) return;
    void guarded(null, async () => {
      await bridge.autosaveWrite(JSON.stringify(actions.sessionSnapshot()));
      autosaved = key;
    });
  }, intervalMs);
}

// ------------------------------------------------------------------ parameter history

let history: History = emptyHistory();
let holding = false;
const snapshot = (): Snapshot => ({ params: store.get().params, mode: store.get().mode });
const syncDepth = () => store.set({ undoDepth: history.past.length, redoDepth: history.future.length });

/** Run an edit and record it as one history step (merged with the previous step when it is the same parameter, quickly after). */
function recorded(edit: () => void, key?: string) {
  const before = snapshot();
  edit();
  history = recordEdit(history, before, snapshot(), performance.now(), { key, holding });
  syncDepth();
}

/** Put a snapshot back. The engine hears it through the same throttled, serialised path as any edit, so the render thread is never waited on. */
function applySnapshot(snap: Snapshot) {
  const s = store.get();
  const prev = s.mode;
  const track = s.track;
  const mode = snap.mode.kind === "objects" ? { ...snap.mode, objects: fitObjects(snap.mode.objects, track?.channels ?? snap.mode.objects.length) } : snap.mode;
  store.set({ params: snap.params, mode, modeMemory: { ...s.modeMemory, [mode.kind]: mode } });
  persist(store.get());
  pushParams(snap.params);
  const layoutOf = (m: Mode) => (m as { layout?: string }).layout ?? (m as { target?: string }).target ?? null;
  if (mode.kind !== prev.kind || layoutOf(mode) !== layoutOf(prev)) {
    // A different kind of mode, or a different output layout: the engine crossfades or rebuilds, so show the busy state while it does.
    void serial(async () => {
      store.set({ busy: "Rebuilding output" });
      try {
        applyTrack(await bridge.setMode(mode));
      } finally {
        store.set({ busy: null });
      }
    });
  } else if (JSON.stringify(mode) !== JSON.stringify(prev)) {
    pushMode(mode);
  }
}

// ------------------------------------------------------------------ actions

/** The engine counts on past the end of a loop range as it wraps; the position shown is the one inside the range.
 *  A jump of the raw position is a seek: from there the playhead runs on to the end of the range and wraps. */
let loopPrev: number | null = null;
let loopOrigin = 0;
export function noteLoopOrigin(secs: number | null) {
  loopOrigin = secs ?? 0;
  loopPrev = secs;
}
function wrapLoopPosition(status: Status): Status {
  const raw = status.positionSecs;
  if (loopPrev === null || raw < loopPrev - 0.05 || raw - loopPrev > 0.6) loopOrigin = raw;
  loopPrev = raw;
  const s = store.get();
  const r = s.studio?.loopRange;
  if (!r || !s.studio || s.track?.path !== "Timeline" || (s.recording && s.recordShape?.kind !== "loop")) return status;
  const rate = s.studio.sampleRate;
  const a = r[0] / rate;
  const b = r[1] / rate;
  if (b <= a || loopOrigin >= b || raw < b) return status;
  return { ...status, positionSecs: a + ((raw - a) % (b - a)) };
}

// ---- hearing the inputs

/** The inputs that should be heard now, with the levels of their tracks. */
export function wantedEars(s: Pick<State, "armed" | "studio">): Ear[] {
  return (s.studio?.tracks ?? []).filter((t) => t.kind === "audio" && s.armed[t.id]?.monitor)
    .map((t) => { const { input, first, channels } = s.armed[t.id]; return { track: t.id, input, first, channels, gainDb: t.gainDb, pan: t.pan, mute: t.mute }; });
}

let earsTold = "[]", earsBusy = false;
let earsTimer: ReturnType<typeof setInterval> | undefined;

function silenceEars(why: string) {
  const armed = Object.fromEntries(Object.entries(store.get().armed).map(([k, a]) => [k, { ...a, monitor: false }]));
  store.set({ armed });
  notify(why, "error");
}

/** Tell the engine when what should be heard has changed, one change at a time. */
async function tellEars() {
  if (earsBusy) return;
  earsBusy = true;
  try {
    for (;;) {
      const ears = wantedEars(store.get()), key = JSON.stringify(ears);
      if (key === earsTold) break;
      earsTold = key;
      try { await bridge.monitorSet(ears); }
      catch (e) { silenceEars(`The input cannot be heard: ${e instanceof Error ? e.message : String(e)}`); }
    }
  } finally { earsBusy = false; }
  const on = earsTold !== "[]";
  if (on && !earsTimer) earsTimer = setInterval(() => void watchEars(), 500);
  if (!on && earsTimer) { clearInterval(earsTimer); earsTimer = undefined; store.set({ ears: null }); }
}

async function watchEars() {
  const ears = await bridge.monitorStatus().catch(() => null);
  if (!earsTimer) return;
  store.set({ ears });
  if (ears?.cut) silenceEars("The microphone was hearing the speakers, so its sound was turned off. Use headphones to hear an input.");
  // the output changed, or a device went: open them again
  else if (ears?.stale && !store.get().recording) { earsTold = ""; void tellEars(); }
}

let earsSeen: unknown[] = [];
store.subscribe(() => {
  const s = store.get();
  if (s.armed === earsSeen[0] && s.studio === earsSeen[1]) return;
  earsSeen = [s.armed, s.studio];
  void tellEars();
});

// ---- recording

let recordBusy = false;
let recordTimer: ReturnType<typeof setInterval> | undefined;

function showRecorded(done: Recorded, message: string) {
  store.set({ studio: done.studio });
  notify(done.warnings.length ? done.warnings.join(" · ") : message, done.warnings.length ? "error" : "info");
}

async function startRecording() {
  const s = store.get();
  const doc = s.studio;
  if (!doc) return;
  const arms = doc.tracks.filter((t) => t.kind === "audio" && s.armed[t.id]).map((t) => ({ track: t.id, ...s.armed[t.id] }));
  if (!arms.length) return notify("Arm a track (R) before recording.", "error");
  const r = doc.loopRange;
  if (s.recordMode !== "free" && !r) return notify("Mark the range to record in first: hold Shift and drag along the bars.", "error");
  const shape: RecordShape | null = s.recordMode === "free" || !r ? null : { kind: s.recordMode === "punch" ? "punch" : "loop", start: r[0], end: r[1] };
  // a punch is led in by a bar; takes begin with their range
  const at = shape ? Math.max(0, Math.round(shape.kind === "punch" ? shape.start - barFrames(doc) : shape.start))
    : Math.round(s.track?.path === "Timeline" && s.status ? s.status.positionSecs * doc.sampleRate : s.studioCursor);
  // the engine holds the timeline, so the other tracks are heard while recording
  if (doc.end > 0 && !(await actions.studioPrepare())) return;
  const recording = await guarded("Recording", () => bridge.recordStart(arms, at, shape));
  if (!recording) return;
  store.set({ recording, recordShape: shape, studioCursor: recording.at });
  noteLoopOrigin(at / doc.sampleRate);
  recordTimer = setInterval(async () => {
    const next = await bridge.recordStatus().catch(() => null);
    if (!next || !store.get().recording) return;
    const round = shape?.kind === "loop" ? shape.end - shape.start : 0;
    const dead = silentTake(next.takes), before = silentTake(store.get().recording!.takes);
    if (dead && !before) {
      const name = store.get().studio?.tracks.find((t) => t.id === dead.track)?.name ?? "the new track";
      notify(`Nothing is coming in on ${name}. Check that the input is connected and not muted.`, "error");
    }
    store.set({ recording: next, studioCursor: next.at + (round ? next.frames % round : next.frames) });
    // the range is cut out exactly afterwards, so a little more than it is recorded
    if (shape?.kind === "punch" && next.at + next.frames > shape.end + doc.sampleRate * 0.4 && !recordBusy) void actions.toggleRecord();
  }, 100);
}

async function stopRecording() {
  clearInterval(recordTimer);
  const done = await guarded("Could not finish the recording", () => bridge.recordStop());
  const shape = store.get().recordShape;
  store.set({ recording: null, recordShape: null });
  if (!done) return;
  // the takes of the first track recorded on are there to choose from
  const took = shape?.kind === "loop" && done.studio.playlists.find((p) => store.get().armed[p.track])?.track;
  if (took) store.set({ studioTrack: took, studioSel: null });
  showRecorded(done, took ? "The takes are on the track. Open Takes to choose the best parts." : "Recording added to the timeline.");
  if (store.get().track?.path === "Timeline") await bridge.studioPrepare().catch(() => {});
}

/** Whoever waits for the answer to "save first?". */
let answerLeave: ((a: LeaveAnswer) => void) | null = null;

/**
 * Before something that ends the Studio's session: with unsaved work, ask. True when it may go on, which is when the work is saved,
 * discarded, or was never unsaved.
 */
async function mayLeave(why: LeaveWhy): Promise<boolean> {
  if (answerLeave) return false; // it is already being asked
  if (store.get().recording) await stopRecording();
  const doc = await bridge.studioState().catch(() => null);
  const studioWork = !!doc?.dirty && doc.tracks.some((t) => t.kind === "audio");
  if (!doc || !(studioWork || pagesChanged())) return true;
  store.set({ studio: doc });
  const answer = await new Promise<LeaveAnswer>((done) => { answerLeave = done; store.set({ leaving: { why, name: doc.name } }); });
  answerLeave = null;
  store.set({ leaving: null });
  return answer === "discard" || (answer === "save" && (await actions.saveProject()));
}

/** Every page as it is before anything was opened, in the interface and in the engine. `studio` is the session to show in the Studio. */
async function startFresh(studio: StudioDoc | null) {
  pushParams.cancel();
  pushMode.cancel();
  history = emptyHistory();
  opening = true;
  inProject(null);
  for (const k of VIEW_KEYS) try { sessionStorage.removeItem(`vyomdhvani.${k}`); } catch { /* nothing was kept */ }
  const work = freshWork();
  store.set({ ...work, studio, fxTrack: null, undoDepth: 0, redoDepth: 0, workspace: store.get().workspace + 1, ...(store.get().exportJob.state === "running" ? {} : { exportJob: IDLE_EXPORT }) });
  persist(store.get());
  autosaved = autosaveKey();
  await serial(async () => {
    await bridge.stopChannelTest();
    await bridge.unloadTrack();
    await bridge.setMonitor(work.monitor);
    await bridge.setParams(work.params);
    await bridge.setMode(work.mode);
  });
  await guarded(null, () => bridge.recoveryResolve());
  // a status sent before the engine let go would show the old position
  store.set({ status: null });
}

/** Number of the last sound asked for by itself, so that the end of an older one changes nothing. */
let auditions = 0;

/** The EQ curve a channel has: its own, or the shared one. */
export const eqOf = (p: Params, channel: number | null): Band[] => (channel === null ? null : p.eqChannels?.[channel]) ?? p.eq;
const eqNow = () => eqOf(store.get().params, store.get().eqChannel);
const trimmed = (own: (Band[] | null | undefined)[]) => { const out = Array.from(own, (x) => x ?? null); while (out.length && !out[out.length - 1]) out.pop(); return out; };
/** Set the curve being edited. The first change to a channel's gives it a curve of its own. */
function putEq(eq: Band[]) {
  const { params, eqChannel } = store.get();
  if (eqChannel === null) return actions.patchParams({ eq });
  const own = [...(params.eqChannels ?? [])];
  own[eqChannel] = eq;
  actions.patchParams({ eqChannels: trimmed(own) });
}

export const actions = {
  /** A pointer gesture on a control starts or ends: while it lasts, every change to the same parameter is one history step. */
  gesture(active: boolean) {
    holding = active;
  },
  clearHistory() {
    history = emptyHistory();
    syncDepth();
  },
  undo(): boolean {
    if (store.get().ab) actions.exitAb();
    const r = undoStep(history, snapshot());
    if (!r) return false;
    history = r.history;
    applySnapshot(r.snapshot);
    syncDepth();
    return true;
  },
  redo(): boolean {
    if (store.get().ab) actions.exitAb();
    const r = redoStep(history, snapshot());
    if (!r) return false;
    history = r.history;
    applySnapshot(r.snapshot);
    syncDepth();
    return true;
  },
  /** Ctrl+Z: the speaker-array editor keeps its own history while it is the thing being edited; everything else uses the parameter history. */
  undoAny(page: string = store.get().page) {
    const s = store.get();
    if (page === "studio") void actions.studioUndo();
    else if (page === "spatial" && s.layoutActive && s.layoutPast.length > 0) actions.layoutUndo();
    else actions.undo();
  },
  redoAny(page: string = store.get().page) {
    const s = store.get();
    if (page === "studio") void actions.studioRedo();
    else if (page === "spatial" && s.layoutActive && s.layoutFuture.length > 0) actions.layoutRedo();
    else actions.redo();
  },
  setSecond: (second: SecondView | null) => store.set({ second }),
  showFx: (fxTrack: string | null) => store.set({ fxTrack }),
  setPage: (page: PageId) => { opening = false; store.set({ page }); },
  // ---- playback queue: every opened track stays, in order, until it is removed
  queueTouch(path: string) {
    const { queue } = store.get();
    const at = queue.indexOf(path);
    if (at >= 0) store.set({ queueIndex: at });
    else store.set({ queue: [...queue, path], queueIndex: queue.length });
    persist(store.get());
  },
  /** Add files without playing them. Files already queued are skipped. */
  queueAdd(paths: string[]) {
    const { queue } = store.get();
    const fresh = paths.filter((p, i) => !queue.includes(p) && paths.indexOf(p) === i);
    if (fresh.length) store.set({ queue: [...queue, ...fresh] });
    persist(store.get());
  },
  async queueAddFiles() {
    const files = await bridge.pickAudioFiles();
    if (files.length) actions.queueAdd(files);
  },
  async queuePlay(i: number) {
    const path = store.get().queue[i];
    if (path) await actions.openTrack(path);
  },
  async queueNext() {
    const { queue, queueIndex } = store.get();
    if (queueIndex + 1 < queue.length) await actions.queuePlay(queueIndex + 1);
  },
  /** Previous: restart the track if it has played a few seconds, else go to the one before. */
  async queuePrev() {
    const { queue, queueIndex, status } = store.get();
    if ((status?.positionSecs ?? 0) > 3 || queueIndex <= 0) return actions.seek(0);
    if (queue[queueIndex - 1]) await actions.queuePlay(queueIndex - 1);
  },
  /** Remove a track. Removing the one that is playing moves on to its neighbour, or stops if there is none. */
  async queueRemove(i: number) {
    const { queue, queueIndex } = store.get();
    if (i < 0 || i >= queue.length) return;
    const next = queue.filter((_, k) => k !== i);
    const wasCurrent = i === queueIndex;
    store.set({ queue: next, queueIndex: i < queueIndex ? queueIndex - 1 : queueIndex });
    persist(store.get());
    if (!wasCurrent) return;
    if (next.length === 0) {
      store.set({ queueIndex: -1 });
      await actions.stop();
    } else {
      const go = Math.min(i, next.length - 1);
      store.set({ queueIndex: go });
      await actions.queuePlay(go);
    }
  },
  /** Empty the queue except the track that is loaded. */
  queueClear() {
    const { track } = store.get();
    store.set({ queue: track ? [track.path] : [], queueIndex: track ? 0 : -1 });
    persist(store.get());
  },

  // ---- speaker layout editor (design time; the array renders on export)
  /** Replace the layout. `record` keeps the old one for undo; a drag records once, at its start. */
  setLayout(next: CustomLayout | null, record = true) {
    const cur = store.get();
    const past = record && cur.layout ? [...cur.layoutPast, cur.layout].slice(-100) : cur.layoutPast;
    store.set({ layout: next, layoutPast: past, layoutFuture: record ? [] : cur.layoutFuture });
    persist(store.get());
  },
  /** Mark the start of a drag so the whole drag is one undo step. */
  layoutBeginEdit() {
    const { layout, layoutPast } = store.get();
    if (layout) store.set({ layoutPast: [...layoutPast, layout].slice(-100), layoutFuture: [] });
  },
  layoutUsePreset(name: string) {
    const make = PRESETS[name];
    if (!make) return;
    actions.setLayout(make());
    store.set({ layoutActive: true, layoutSelected: null });
    persist(store.get());
  },
  layoutUseRing(n: number) {
    actions.setLayout(ringLayout(n));
    store.set({ layoutActive: true, layoutSelected: null });
    persist(store.get());
  },
  layoutUseDome() {
    actions.setLayout(domeLayout());
    store.set({ layoutActive: true, layoutSelected: null });
    persist(store.get());
  },
  layoutSetActive(on: boolean) {
    if (on && !store.get().layout) actions.setLayout(PRESETS["7.1.4"]());
    store.set({ layoutActive: on });
    persist(store.get());
  },
  setLayoutBass(on: boolean) {
    store.set({ layoutBass: on });
    persist(store.get());
  },
  layoutSelect: (id: string | null) => store.set({ layoutSelected: id }),
  layoutAdd(p: Partial<LayoutSpeaker> = {}) {
    const base = store.get().layout ?? { name: "Custom", speakers: [] };
    const next = addSpeaker(base, p);
    actions.setLayout(next);
    store.set({ layoutSelected: next.speakers.at(-1)?.id ?? null, layoutActive: true });
    persist(store.get());
  },
  layoutRemove(id: string) {
    const l = store.get().layout;
    if (!l) return;
    actions.setLayout(removeSpeaker(l, id));
    if (store.get().layoutSelected === id) store.set({ layoutSelected: null });
  },
  /** Edit one speaker. Pass `record = false` for the steps of a drag (after `layoutBeginEdit`). */
  layoutPatch(id: string, patch: Partial<LayoutSpeaker>, record = true) {
    const l = store.get().layout;
    if (l) actions.setLayout(updateSpeaker(l, id, patch), record);
  },
  layoutAlignByDistance() {
    const l = store.get().layout;
    if (!l) return;
    const delays = distanceDelays(l);
    actions.setLayout({ ...l, speakers: l.speakers.map((s) => ({ ...s, delayMs: Math.round((delays[s.id] ?? 0) * 100) / 100 })) });
  },
  layoutUndo() {
    const { layout, layoutPast, layoutFuture } = store.get();
    const prev = layoutPast.at(-1);
    if (!prev) return;
    store.set({ layout: prev, layoutPast: layoutPast.slice(0, -1), layoutFuture: layout ? [...layoutFuture, layout] : layoutFuture });
    persist(store.get());
  },
  layoutRedo() {
    const { layout, layoutPast, layoutFuture } = store.get();
    const next = layoutFuture.at(-1);
    if (!next) return;
    store.set({ layout: next, layoutFuture: layoutFuture.slice(0, -1), layoutPast: layout ? [...layoutPast, layout] : layoutPast });
    persist(store.get());
  },
  async layoutExportFile() {
    const l = store.get().layout;
    if (!l) return;
    const report = checkLayout(l);
    if (report.errors.length) return notify(report.errors[0], "error");
    const path = await bridge.pickLayoutSave(`${l.name.replace(/[^\w.-]+/g, "_")}.layout.json`);
    if (!path) return;
    await guarded("Could not save the layout", async () => {
      await bridge.layoutSave(path, layoutToJson(l));
      notify(`Layout saved: ${path.split(/[\\/]/).pop()}`);
    });
  },
  async layoutImportFile() {
    const path = await bridge.pickLayoutOpen();
    if (!path) return;
    await guarded("Could not open that layout", async () => {
      const layout = layoutFromJson(await bridge.layoutLoad(path));
      actions.setLayout(layout);
      store.set({ layoutActive: true, layoutSelected: null });
      persist(store.get());
      notify(`Layout opened: ${layout.name} (${layout.speakers.length} speakers)`);
    });
  },

  // ---- sessions

  /** Everything needed to reopen this piece of work, as the document the engine validates and stores. */
  sessionSnapshot(name?: string): SessionDoc {
    const s = store.get();
    const custom = activeCustomLayout(s);
    return {
      format: SESSION_FORMAT, version: SESSION_VERSION,
      name: name ?? defaultSessionName(s.track?.name),
      savedWith: "Vyomdhvani 0.1.0",
      mode: s.mode, params: s.params,
      queue: s.queue, queueIndex: s.queueIndex,
      positionSecs: s.status?.positionSecs ?? 0,
      layout: custom ? layoutToJson(custom) : null,
      layoutBassManagement: custom ? s.layoutBass : false,
      hrtf: s.sofa?.path ?? null,
    };
  },

  /** Save the whole work, whichever page it was made on. True when it is on disk. */
  async saveProject(asNew = false): Promise<boolean> {
    const cur = store.get().studio ?? (await bridge.studioState().catch(() => null));
    if (!cur) return false;
    const name = cur.name === "Untitled" ? defaultSessionName(store.get().queue.length ? store.get().track?.name : null) : cur.name;
    // a file of an earlier version is left as it is: the project goes beside it
    const path = !asNew && cur.path?.toLowerCase().endsWith(`.${PROJECT_EXTENSION}`) ? cur.path : await bridge.pickProjectSave(projectFileName(name));
    if (!path) return false;
    const key = workKey();
    const studio = await guarded("Saving", () => bridge.projectSave(path, JSON.stringify(actions.sessionSnapshot(name)), store.get().page));
    if (!studio) return false;
    store.set({ studio });
    inProject(key);
    notify(`Saved ${studio.name}`);
    return true;
  },

  /** Open a project: every page is as it was saved, and playback is left stopped. */
  async openProject(given?: string) {
    if (!(await mayLeave("open"))) return;
    const path = given ?? (await bridge.pickProjectOpen());
    if (!path) return;
    const p = await guarded("Opening", () => bridge.projectOpen(path));
    if (p) await actions.applyProject(p, `Opened ${p.studio.name}`);
  },

  async applyProject({ studio, session, missing, page }: ProjectLoad, message: string) {
    await startFresh(studio);
    if (session) await actions.applySession(session, missing, message);
    else notify(message);
    const to = PAGE_IDS.find((x) => x === page) ?? (studio.end > 0 ? "studio" : "spatial");
    opening = false;
    actions.setPage(to);
    inProject(studio.path ? workKey() : null);
    if (studio.missing.length) notify(`${studio.missing.length} audio file${studio.missing.length === 1 ? " is" : "s are"} missing. The clips that use them are silent until the files are found.`, "error");
  },

  /** Put a session's settings, speaker array, HRTF choice and queue into the engine and the interface. */
  async applySession(session: SessionDoc, missing: string[], message: string) {
    const restored = migrateMode(session.mode);
    if (store.get().ab) actions.exitAb();
    store.set({ mode: restored, modeMemory: { ...freshWork().modeMemory, [restored.kind]: restored }, slots: EMPTY_SLOTS, layout: null, layoutPast: [], layoutFuture: [] });
    pushMode(session.mode);
    actions.patchParams({ ...DEFAULT_PARAMS, ...session.params });
    actions.clearHistory();
    if (session.layout) {
      actions.setLayout(layoutFromJson(session.layout));
      store.set({ layoutActive: true, layoutBass: session.layoutBassManagement, layoutSelected: null });
    } else {
      store.set({ layoutActive: false });
    }
    if (session.hrtf) {
      if (session.hrtf.startsWith("builtin:")) await actions.chooseHrtf(session.hrtf.slice("builtin:".length));
      else await guarded("The session's HRTF file could not be loaded", async () => store.set({ sofa: await bridge.hrtfSelectSofa(session.hrtf!) }));
    } else if (store.get().sofa) {
      await actions.useDefaultHrtf();
    }
    store.set({ queue: session.queue, queueIndex: -1 });
    const index = session.queueIndex;
    if (index >= 0 && session.queue[index] && !missing.includes(session.queue[index])) {
      await actions.openTrack(session.queue[index], false);
      if (session.positionSecs > 0) await actions.seek(session.positionSecs);
    }
    persist(store.get());
    notify(missing.length ? `${message.split(":")[0]}. ${missing.length} file${missing.length === 1 ? " is" : "s are"} missing from disk.` : message, missing.length ? "error" : "info");
  },

  // ---- production studio

  /** Read the studio's session from the application. */
  async studioLoad() {
    const studio = await guarded(null, () => bridge.studioState());
    if (studio) store.set({ studio });
  },

  /** Arm a track for recording, or disarm it. */
  toggleArm(id: string) {
    if (store.get().recording) return;
    const armed = { ...store.get().armed };
    if (armed[id]) delete armed[id];
    else armed[id] = { input: null, first: 0, channels: 0 };
    store.set({ armed });
  },

  setArm(id: string, setting: ArmSetting) {
    // hearing the input stays as it was chosen when another input is picked
    const monitor = setting.monitor ?? store.get().armed[id]?.monitor;
    store.set({ armed: { ...store.get().armed, [id]: { ...setting, monitor } } });
  },

  /** Choose how recording uses the range; the first time, four bars from the playhead are marked. */
  setRecordMode(recordMode: RecordMode) {
    if (store.get().recording) return;
    store.set({ recordMode });
    const doc = store.get().studio;
    if (recordMode === "free" || !doc || doc.loopRange) return;
    const from = snapFrame(doc, actions.studioFrame(), "bar");
    void actions.studioSetLoop([from, Math.round(from + barFrames(doc) * 4)]);
  },

  async loadRecordInputs() {
    const recordInputs = await guarded(null, () => bridge.recordInputs());
    if (recordInputs) store.set({ recordInputs });
  },

  /** Find how long sound takes from the output into an input, so takes line up with the music. */
  async measureRecordDelay(input: string | null): Promise<number | null> {
    if (store.get().recording || store.get().busy) return null;
    const m = await guarded("Could not measure the delay", () => bridge.recordMeasure(input));
    if (m) notify(`Recording delay measured: ${m.delayMs.toFixed(1)} ms. New takes are lined up with it.`);
    return m?.delayMs ?? null;
  },

  /** Record on the armed tracks from the playhead, or stop and put the takes on the timeline. */
  async toggleRecord() {
    if (recordBusy) return;
    recordBusy = true;
    try {
      if (store.get().recording) await stopRecording();
      else await startRecording();
    } finally {
      recordBusy = false;
    }
  },

  /** Bring back the takes of a recording that a killed run never finished. */
  async recoverRecording() {
    const done = await guarded("Could not recover the last recording", () => bridge.recordRecover());
    if (!done) return;
    showRecorded(done, "The unfinished recording is back on the timeline.");
    actions.setPage("studio");
  },

  /** Make the engine hold the studio's timeline so the transport plays it. Returns false when that failed. */
  async studioPrepare(): Promise<boolean> {
    const track = await guarded(null, () => bridge.studioPrepare());
    if (!track) return false;
    actions.exitAb();
    store.set({ track, waveform: null, analysis: null, analyzing: false });
    return true;
  },

  /** Bring audio files onto new tracks. With no paths, ask for them. */
  async studioImport(paths?: string[], at?: number, track?: string) {
    const files = paths ?? (await bridge.pickAudioFiles());
    if (!files.length) return;
    store.set({ busy: "Importing" });
    try {
      const before = new Set(store.get().studio?.tracks.flatMap((t) => t.clips.map((c) => c.id)) ?? []);
      const studio = await guarded(null, () => bridge.studioImport(files, at, track));
      if (!studio) return;
      const fresh = studio.tracks.flatMap((t) => t.clips).find((c) => !before.has(c.id));
      store.set({ studio, studioSel: fresh?.id ?? store.get().studioSel });
      if (store.get().track?.path === "Timeline") await bridge.studioPrepare().catch(() => {});
    } finally {
      store.set({ busy: null });
    }
  },

  /** Where the playhead is, in session frames: the engine's place while it plays the timeline, else where it was put. */
  studioFrame(): number {
    const s = store.get();
    return Math.max(0, Math.round(s.track?.path === "Timeline" && s.status && s.studio ? s.status.positionSecs * s.studio.sampleRate : s.studioCursor));
  },
  /** Put a copy of a clip after it, and select the copy. */
  studioRepeat(clip: string) {
    const d = store.get().studio, f = d && findClip(d, clip);
    if (!f) return;
    const at = afterClip(d, f.clip), had = new Set(f.track.clips.map((c) => c.id));
    void actions.studioOp({ op: "duplicate", clip, at }, (n) => n.tracks.flatMap((t) => t.clips).find((c) => c.start === at && !had.has(c.id))?.id ?? clip);
  },
  /** Put a part on the timeline, or change the one a clip plays. Returns the clip. */
  async studioPart(edit: Parameters<typeof bridge.studioPart>[0]): Promise<string | null> {
    const done = await guarded(null, () => bridge.studioPart(edit));
    if (!done) return null;
    store.set({ studio: done.studio, ...(edit.clip ? {} : { studioSel: done.clip }) });
    return done.clip;
  },
  /** Print a channel with its effects to a file, on a new track beside it. */
  async studioBounce(id: string) {
    store.set({ busy: "Bouncing" });
    try {
      const studio = await guarded(null, () => bridge.studioBounce(id));
      if (studio) store.set({ studio });
    } finally {
      store.set({ busy: null });
    }
  },
  /** Freeze a track, or free it. */
  async studioFreeze(id: string, on: boolean) {
    store.set({ busy: on ? "Freezing" : "Unfreezing" });
    try {
      await actions.studioOp({ op: "freeze", id, on });
    } finally {
      store.set({ busy: null });
    }
  },
  /** Listen to a sound by itself; the same one again stops it. `again`: start it afresh instead. */
  async audition(key: string, what: NonNullable<Parameters<typeof bridge.audition>[0]>, again = false) {
    const mine = ++auditions;
    if (!again && store.get().auditioning?.key === key) return actions.stopAudition();
    const secs = await guarded(null, () => bridge.audition(what));
    if (mine !== auditions) return;
    if (!secs) return store.set({ auditioning: null });
    store.set({ auditioning: { key, since: performance.now(), secs } });
    window.setTimeout(() => { if (mine === auditions) store.set({ auditioning: null }); }, secs * 1000 + 250);
  },
  async stopAudition() {
    auditions++;
    if (!store.get().auditioning) return;
    store.set({ auditioning: null });
    await bridge.audition(null).catch(() => {});
  },

  /** Give an effect the file it plays through. */
  async studioLoadInto(track: string, insert: string, path: string) {
    store.set({ busy: "Reading the file" });
    try {
      const studio = await guarded(null, () => bridge.studioLoadInto(track, insert, path));
      if (studio) store.set({ studio });
    } finally {
      store.set({ busy: null });
    }
  },

  /** One edit. The result replaces the session; a selection that no longer exists is dropped. */
  async studioOp(op: StudioOp, select?: (d: StudioDoc) => string | null) {
    const studio = await guarded(null, () => bridge.studioDo(op));
    if (!studio) return;
    const sel = store.get().studioSel;
    store.set({ studio, studioSel: select ? select(studio) : findClip(studio, sel) ? sel : null });
  },
  async studioUndo() {
    const studio = await guarded(null, () => bridge.studioUndo());
    if (studio) store.set({ studio, studioSel: findClip(studio, store.get().studioSel) ? store.get().studioSel : null });
  },
  async studioRedo() {
    const studio = await guarded(null, () => bridge.studioRedo());
    if (studio) store.set({ studio, studioSel: findClip(studio, store.get().studioSel) ? store.get().studioSel : null });
  },
  selectClip: (id: string | null) => store.set({ studioSel: id, ...(id ? { studioMarker: null } : {}) }),
  selectMarker: (id: string | null) => store.set({ studioMarker: id, ...(id ? { studioSel: null } : {}) }),
  selectTrack: (id: string | null) => store.set({ studioTrack: id }),
  toggleFolder(id: string) {
    const cur = store.get().foldedFolders;
    store.set({ foldedFolders: cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id] });
  },
  /** Package the work for storage: a folder holding the session and a copy of its audio. */
  async studioArchive() {
    const dir = await bridge.pickFolder();
    if (!dir) return;
    const made = await guarded("Archiving", () => bridge.studioArchive(dir));
    if (made) notify(`Archived ${made.files} audio file${made.files === 1 ? "" : "s"} (${(made.bytes / 1_048_576).toFixed(1)} MB) with the session.`);
  },
  /** Loop playback over a range of the work (session frames), or none. */
  async studioSetLoop(range: [number, number] | null) {
    if (store.get().recording) return;
    const r = range && range[1] > range[0] ? range : null;
    const studio = await guarded(null, () => bridge.studioSetLoop(r));
    if (!studio) return;
    store.set({ studio });
    // from here the engine wraps only if the playhead is inside the range
    noteLoopOrigin(store.get().status?.positionSecs ?? null);
  },
  /** Put the playhead on a frame of the timeline; when the engine holds the timeline it moves there too. */
  studioSeek(frame: number, rate: number) {
    store.set({ studioCursor: Math.max(0, frame) });
    if (store.get().track?.path === "Timeline") void guarded(null, () => bridge.seek(Math.max(0, frame) / rate));
  },

  async studioNew() {
    if (!(await mayLeave("new"))) return;
    const studio = await guarded(null, () => bridge.studioNew());
    if (studio) await startFresh(studio);
  },
  /** The answer to the question about unsaved work. */
  leave: (answer: LeaveAnswer) => answerLeave?.(answer),
  /** The window is being closed and the Studio has unsaved work, or is recording. */
  async closeApp() {
    if (!(await mayLeave("close"))) return;
    // saved or discarded: nothing of it comes back on the next launch
    await bridge.studioNew().catch(() => null);
    await bridge.leaveApp();
  },

  // ---- media

  /** Which queue files are not on disk. */
  async refreshMissing() {
    const q = store.get().queue;
    const queueMissing = q.length ? await guarded(null, () => bridge.queueMissing(q)) : [];
    if (queueMissing) store.set({ queueMissing });
  },

  /** Look for the queue's missing files below a folder, by file name, and point the queue at what is found. */
  async locateMissing() {
    const folder = await bridge.pickFolder();
    if (!folder) return;
    store.set({ busy: "Searching" });
    try {
      await guarded("Could not search that folder", async () => {
        const queue = [...store.get().queue];
        const found = await bridge.mediaRelinkSearch(queue, [folder]);
        for (const f of found) if (queue[f.index] === f.from) queue[f.index] = f.to;
        store.set({ queue });
        persist(store.get());
        await actions.refreshMissing();
        const left = store.get().queueMissing.length;
        notify(found.length ? `${found.length} file${found.length === 1 ? "" : "s"} found and relinked${left ? `, ${left} still missing` : ""}.` : "None of the missing files were found in that folder.", found.length ? "info" : "error");
      });
    } finally {
      store.set({ busy: null });
    }
  },

  /** Copy every file the work uses into a folder, with a session file that finds them by relative path, so the folder can be moved to another machine. */
  async collectSession() {
    const dest = await bridge.pickFolder();
    if (!dest) return;
    store.set({ busy: "Collecting files" });
    try {
      await guarded("Could not collect the session", async () => {
        const doc = actions.sessionSnapshot();
        const r = await bridge.sessionConsolidate(JSON.stringify(doc), dest, doc.name);
        // the work now uses the copies
        store.set({ queue: r.session.queue });
        persist(store.get());
        await actions.refreshMissing();
        const mb = (r.bytes / 1_000_000).toFixed(r.bytes < 10_000_000 ? 1 : 0);
        notify(`Collected ${r.copied} file${r.copied === 1 ? "" : "s"} (${mb} MB) into ${r.sessionPath.replace(/[\\/][^\\/]*$/, "")}.${r.missing.length ? ` ${r.missing.length} could not be found and were left out.` : ""}`, r.missing.length ? "error" : "info");
      });
    } finally {
      store.set({ busy: null });
    }
  },

  // ---- backups and templates

  async refreshBackups() {
    const backups = await guarded(null, () => bridge.backupList());
    if (backups) store.set({ backups });
  },

  /** Keep a version of the work as it is now. */
  async backupNow() {
    await guarded("Could not make a backup", async () => {
      const made = await bridge.backupNow(JSON.stringify(actions.sessionSnapshot()));
      await actions.refreshBackups();
      notify(made ? `Backup made: version ${made.version}` : "The newest backup is already the same as the work now.");
    });
  },

  /** Bring back a backed-up version as the work in the window. */
  async restoreBackup(path: string) {
    await guarded("Could not restore that backup", async () => {
      if (!(await mayLeave("open"))) return;
      const p = await bridge.backupRestore(path);
      await actions.applyProject(p, `Backup restored: ${p.studio.name}`);
    });
  },

  async deleteBackup(path: string) {
    await guarded("Could not delete that backup", async () => {
      await bridge.backupDelete(path);
      await actions.refreshBackups();
    });
  },

  async refreshTemplates() {
    const templates = await guarded(null, () => bridge.templateList());
    if (templates) store.set({ templates });
  },

  /** Save the work in the window as a template: its mode, processing, speaker array and HRTF choice, without the queue. */
  async saveTemplate(name: string, overwrite = false) {
    await guarded("Could not save the template", async () => {
      await bridge.templateSave(name, JSON.stringify(actions.sessionSnapshot(name)), overwrite);
      await actions.refreshTemplates();
      notify(`Template saved: ${name}`);
    });
  },

  /** Start a new project from a template. */
  async newFromTemplate(name: string) {
    await guarded("Could not start from that template", async () => {
      const { session, missing } = await bridge.templateNewProject(name);
      await actions.applySession(session, missing, `New project from template: ${name}`);
    });
  },

  async deleteTemplate(name: string) {
    await guarded("Could not delete that template", async () => {
      await bridge.templateDelete(name);
      await actions.refreshTemplates();
    });
  },

  /** Ask the engine whether the last run left work behind, and keep watching this one. */
  async checkRecovery() {
    const found = await guarded(null, () => bridge.recoveryPending());
    if (found) store.set({ recovery: found });
  },

  /** Bring back the work from the interrupted run. */
  async restoreRecovery() {
    const r = store.get().recovery;
    if (!r) return;
    store.set({ recovery: null });
    await guarded("Could not restore the unsaved work", async () => {
      await actions.applySession(r.session, r.missing, "Unsaved work restored");
      await bridge.recoveryResolve();
    });
  },

  /** Ask whether the studio's last run left unsaved work behind. */
  async checkStudioRecovery() {
    const found = await guarded(null, () => bridge.studioRecoveryPending());
    if (found) store.set({ studioRecovery: found });
    // the takes of an unfinished recording go on top of the recovered session, so they wait for that answer
    else await actions.recoverRecording();
  },

  /** Bring the studio's unsaved work back (its audio is read again) and show it, or leave it behind for good. */
  async resolveStudioRecovery(restore: boolean) {
    store.set({ studioRecovery: null });
    if (restore) store.set({ busy: "Restoring" });
    try {
      const studio = await guarded(restore ? "Could not restore the studio work" : null, () => bridge.studioRecoveryResolve(restore));
      if (!studio) return;
      // the takes of an unfinished recording belong to the work that was discarded
      if (!restore) return void (await guarded(null, () => bridge.recordRecover(true)));
      store.set({ studio, studioSel: null });
      actions.setPage("studio");
      await bridge.studioPrepare().catch(() => {});
      const lost = studio.missing.length;
      notify(lost ? `Studio work restored. ${lost} audio file${lost === 1 ? " is" : "s are"} missing from disk.` : "Studio work restored", lost ? "error" : "info");
      await actions.recoverRecording();
    } finally {
      if (restore) store.set({ busy: null });
    }
  },

  /** Leave the interrupted run's work behind for good. */
  async discardRecovery() {
    store.set({ recovery: null });
    await startFresh(store.get().studio);
  },

  // ---- library

  /** Scan a folder for audio and add what is found. */
  async libraryAddFolder() {
    const folder = await bridge.pickFolder();
    if (!folder) return;
    store.set({ libraryBusy: true });
    try {
      await guarded("Could not scan that folder", async () => {
        const scan = await bridge.libraryScan(folder);
        const { items, added } = mergeItems(store.get().library, scan.items);
        store.set({ library: items });
        persist(store.get());
        notify(`${added} file${added === 1 ? "" : "s"} added${scan.skipped ? `, ${scan.skipped} skipped (not readable as audio)` : ""}${scan.truncated ? ". The folder has more files than the library keeps." : "."}`);
      });
    } finally {
      store.set({ libraryBusy: false });
    }
  },
  async libraryAddFiles() {
    const files = await bridge.pickAudioFiles();
    if (!files.length) return;
    store.set({ libraryBusy: true });
    try {
      await guarded("Could not read those files", async () => {
        const found = await bridge.libraryInspect(files);
        const { items, added } = mergeItems(store.get().library, found);
        store.set({ library: items });
        persist(store.get());
        notify(`${added} file${added === 1 ? "" : "s"} added${found.length < files.length ? `, ${files.length - found.length} could not be read` : ""}.`);
      });
    } finally {
      store.set({ libraryBusy: false });
    }
  },
  libraryRemove(path: string) {
    store.set({ library: store.get().library.filter((i) => i.path !== path) });
    persist(store.get());
  },
  libraryClear() {
    store.set({ library: [] });
    persist(store.get());
  },
  libraryPlay: (path: string) => actions.openTrack(path, true),
  libraryEnqueue(path: string) {
    actions.queueAdd([path]);
  },

  // ---- settings and diagnostics
  setReduceMotion(v: ReduceMotion) {
    store.set({ settings: { ...store.get().settings, reduceMotion: v } });
    persist(store.get());
  },
  /** Forget every saved setting, the library and the queue, then restart the interface with defaults. */
  resetSavedSettings() {
    try {
      localStorage.removeItem(LS);
    } catch {
      /* storage unavailable: nothing was saved */
    }
    try {
      window.location.reload();
    } catch {
      /* not in a browser */
    }
  },
  async loadDiagnostics() {
    store.set({ diagnostics: { state: "loading", text: store.get().diagnostics.text } });
    try {
      const report = await bridge.diagnosticsReport();
      store.set({ diagnostics: { state: "ready", text: formatDiagnostics(report) } });
    } catch (e) {
      store.set({ diagnostics: { state: "error", text: "", error: msg(e) } });
    }
  },
  async copyDiagnostics() {
    const text = store.get().diagnostics.text;
    if (!text) return notify("Refresh the report first", "error");
    try {
      await navigator.clipboard.writeText(text);
      notify("Diagnostics copied. Paths and file names are already removed.");
    } catch {
      notify("Could not copy. Select the text and copy it by hand.", "error");
    }
  },
  openLogFolder: () => guarded("Could not open the log folder", () => bridge.openLogFolder()),

  /** Bring stems back: pick a stems.json or the mono files, assemble them into one multichannel file and open it. */
  async importStems() {
    const picked = await bridge.pickStems();
    if (!picked.length) return;
    await guarded("Could not import the stems", async () => {
      store.set({ busy: "Assembling stems" });
      let imp: StemImport;
      try {
        imp = await bridge.importStems(picked);
      } finally {
        store.set({ busy: null });
      }
      await actions.openTrack(imp.path, false);
      notify(`Opened ${imp.channels} stems as one ${imp.channels === 8 ? "7.1" : imp.channels === 6 ? "5.1" : imp.channels === 2 ? "stereo" : "mono"} file: ${imp.path.split(/[\\/]/).pop()}`);
    });
  },

  /** Write the processed output as one mono WAV per channel, plus a manifest, for a DAW or middleware project. */
  async exportStems(bits: "pcm16" | "pcm24" | "pcm32" | "float32", rate: number | null, overwrite: boolean) {
    const s = store.get();
    const inputs = s.exportInputs;
    if (!inputs.length) return notify("Add at least one file to export", "error");
    const custom = activeCustomLayout(s);
    if (custom) {
      const report = checkLayout(custom);
      if (report.errors.length) return notify(report.errors[0], "error");
    }
    const outputDir = await bridge.pickFolder();
    if (!outputDir) return;
    store.set({ stems: { state: "running", sets: [] } });
    const sets: StemSet[] = [];
    try {
      for (const input of inputs) {
        sets.push(await bridge.exportStems({ input, outputDir, mode: s.mode, params: s.params, bits, rate, overwrite, layout: custom ? layoutToJson(custom) : null, layoutBassManagement: custom ? s.layoutBass : false }));
        store.set({ stems: { state: "running", sets: [...sets] } });
      }
      store.set({ stems: { state: "done", sets } });
    } catch (e) {
      store.set({ stems: { state: "error", sets, error: msg(e) } });
    }
  },

  /** Show a Guide topic; from a working screen this also opens the Guide page. */
  openGuide(topic: string, navigate = true) {
    store.set(navigate ? { guideTopic: topic, page: "guide" } : { guideTopic: topic });
  },

  /** Choose a SOFA file as the HRTF. The engine checks it before using it; a refusal is shown with its reason. */
  async chooseSofa() {
    const path = await bridge.pickSofaFile();
    if (!path) return;
    await guarded("Could not use that SOFA file", async () => {
      const sofa = await bridge.hrtfSelectSofa(path);
      store.set({ sofa });
      notify(`HRTF set to ${sofa.database || sofa.title || "the SOFA file"}.`);
    });
  },
  /** Pick an HRTF from the dropdown: the generic one, a bundled measured set, or a file. */
  async chooseHrtf(value: string) {
    if (value === "default") return actions.useDefaultHrtf();
    if (value === "file") return actions.chooseSofa();
    await guarded("Could not use that HRTF", async () => {
      const sofa = await bridge.hrtfSelectBuiltin(value);
      store.set({ sofa });
      notify(`HRTF set to ${sofa.title || sofa.database}.`);
    });
  },
  async useDefaultHrtf() {
    await guarded("Could not restore the default HRTF", async () => {
      await bridge.hrtfUseDefault();
      store.set({ sofa: null });
      notify("Using the built-in generic HRTF.");
    });
  },
  notify,

  async init() {
    await bridge.onStatus((status) => {
      const prev = store.get().status;
      store.set({ status: status ? wrapLoopPosition(status) : status });
      if (status?.finished && !prev?.finished) {
        if (store.get().loop) void actions.seek(0).then(() => actions.togglePlay());
        else if (store.get().queueIndex + 1 < store.get().queue.length) void actions.queueNext();
      }
      if (status && !status.error && prev?.error) notify("Engine recovered");
    });
    await bridge.onChannelTest((channelTest) => {
      store.set({ channelTest: channelTest.running ? channelTest : null });
      const cc = store.get().channelCheck;
      if (!channelTest.running && cc.playing) {
        // the tone finished: ask whether it was heard (an error ends it without a question)
        store.set({ channelCheck: { ...cc, playing: null, asking: channelTest.error ? null : cc.playing } });
      }
      if (channelTest.error) notify(`Channel test: ${channelTest.error}`, "error");
    });
    await bridge.onOutputSwitched((e) => {
      // The host moved the output (a device connected, disconnected, or Windows changed its default).
      // A pin that no longer applies is cleared so the UI shows "follow Windows" again.
      if (e.deviceId === null && store.get().deviceId !== null) {
        store.set({ deviceId: null });
        persist(store.get());
      }
      void actions.refreshDevices();
      void actions.probeDevice(e.deviceId);
      notify(
        e.reason === "connected" ? `Output switched to ${e.name} (just connected)`
        : e.reason === "disconnected" ? `Output disconnected — switched to ${e.name}`
        : `Following Windows: now playing on ${e.name}`,
      );
    });
    await bridge.onSystemVolume((systemVolume) => store.set({ systemVolume }));
    await bridge.onDevicesChanged(async (ev) => {
      const before = store.get().devices;
      const name = (id: string | null) => before.find((d) => d.id === id)?.name ?? "An audio device";
      await actions.refreshDevices();
      const { deviceId } = store.get();
      if (ev.kind === "removed" || (ev.kind === "state" && ev.active === false)) {
        if (ev.id && ev.id === deviceId) notify(`${name(ev.id)} was disconnected. Playback stopped — pick another output on the Devices page.`, "error");
        else notify(`${name(ev.id)} was disconnected.`);
      } else if ((ev.kind === "added" || (ev.kind === "state" && ev.active === true)) && !store.get().autoSwitch) {
        notify(`${name(ev.id)} connected.`);
      } else if (ev.kind === "default" && deviceId !== null) {
        notify("Windows default output changed (your pinned device is unchanged).");
      }
    });
    await bridge.onExportProgress((p: ExportProgress) => {
      const b = renderBatch;
      const results = b ? [...b.results, ...p.results] : p.results;
      const last = !b || b.index === b.total - 1;
      store.set({
        exportJob: {
          state: p.state === "done" && !last ? "running" : p.state,
          fraction: b ? (b.index + p.fraction) / b.total : p.fraction,
          jobIndex: p.jobIndex, jobCount: p.jobCount, file: b ? `${b.names[b.index]} · ${p.file}` : p.file, results,
        },
      });
      if (p.state === "done" && last) notify(`Export finished: ${results.filter((r) => r.ok).length} of ${b ? results.length : p.jobCount} file(s) written.`);
      if (p.state === "cancelled") { if (b) b.cancelled = true; notify("Export cancelled."); }
      // the render that was running has ended: the next one may start
      if (b && p.state !== "running" && b.wake) { const w = b.wake; b.wake = null; w(); }
    });
    await bridge.onCloseRequested(() => void actions.closeApp());
    await bridge.onDeviceFollowFailed((m) => notify(`Could not follow the new default output: ${m}`, "error"));
    await bridge.onFileDrop(
      (paths) => paths[0] && void actions.openTrack(paths[0]),
      (over) => store.set({ dragOver: over }),
    );
    void guarded(null, async () => store.set({ hrtf: await bridge.hrtfStatus(), sofa: await bridge.hrtfCurrent(), hrtfLibrary: await bridge.hrtfLibrary() }));
    // The engine starts with the same settings as the interface.
    const s = store.get();
    await guarded(null, async () => {
      await bridge.setParams(s.params);
      try {
        await bridge.setMode(s.mode);
      } catch {
        // e.g. a saved HRTF mode while the SDK is missing: fall back to the original signal.
        store.set({ mode: DEFAULT_MODES.bypass });
        await bridge.setMode(DEFAULT_MODES.bypass);
      }
      await actions.useSavedDevice();
      if (s.lowLatency) await bridge.setLowLatency(true);
      await bridge.setAutoSwitch(s.autoSwitch);
    });
    void actions.refreshDevices();
    store.subscribe(followSpeakers);
    followSpeakers();
    void actions.refreshPresets();
    void guarded(null, async () => store.set({ venues: await bridge.listVenues() }));
    void guarded(null, async () => store.set({ systemVolume: await bridge.getSystemVolume() }));
    // Work left by a run that did not close cleanly is offered before anything else is loaded.
    await actions.checkRecovery();
    await actions.checkStudioRecovery();
    startAutosave();
    // "Open with Vyomdhvani": load the file the app was launched with.
    const launch = await guarded(null, () => bridge.takeLaunchFile());
    if (launch) void actions.openTrack(launch.path, launch.autoplay);
  },

  async openTrack(path?: string, autoplay = true) {
    const chosen = path ?? (await bridge.pickAudioFile());
    if (!chosen) return;
    if (isProject(chosen)) return actions.openProject(chosen);
    const track = await guarded("Loading", () => bridge.loadTrack(chosen));
    if (!track) return;
    actions.exitAb();
    const from = store.get().page;
    store.set({ track, waveform: null, analysis: null, analyzing: true, page: opening && from === "bench" ? "spatial" : from });
    opening = false;
    actions.queueTouch(track.path);
    if (!store.get().exportInputs.includes(track.path)) store.set({ exportInputs: [track.path, ...store.get().exportInputs] });
    void bridge
      .waveform(track.path, 1400)
      .then((w) => { if (store.get().track?.path === track.path) store.set({ waveform: Float32Array.from(w) }); })
      .catch((e) => notify(`Waveform: ${msg(e)}`, "error"));
    void bridge
      .analyzeFile(track.path)
      .then((analysis) => { if (store.get().track?.path === track.path) store.set({ analysis, analyzing: false }); })
      .catch((e) => {
        store.set({ analyzing: false });
        notify(`Analysis: ${msg(e)}`, "error");
      });
    if (autoplay) await guarded(null, () => bridge.play());
  },

  toggleLoop() {
    store.set({ loop: !store.get().loop });
  },

  /** `fromStudio`: asked for from a studio view of the second screen, whatever page the main window shows. */
  async togglePlay(fromStudio = false) {
    // in the Studio, or with nothing else to play, play means the timeline: hand it to the engine first when something else is loaded
    const s0 = store.get();
    if ((fromStudio || s0.page === "studio" || !s0.track) && s0.studio && s0.studio.end > 0 && s0.track?.path !== "Timeline") {
      if (!(await actions.studioPrepare())) return;
      if (s0.studioCursor > 0) await guarded(null, () => bridge.seek(s0.studioCursor / s0.studio!.sampleRate));
      await guarded(null, () => bridge.play());
      return;
    }
    const st = store.get().status;
    if (!store.get().track || !st) return;
    await guarded(null, () => (st.state === "playing" ? bridge.pause() : bridge.play()));
  },
  stop: () => guarded(null, () => bridge.stop()),
  seek: (secs: number) => guarded(null, () => bridge.seek(secs)),
  nudge(delta: number) {
    const st = store.get().status;
    if (st) void actions.seek(Math.max(0, Math.min(st.durationSecs ?? Infinity, st.positionSecs + delta)));
  },

  /** Set the Windows volume of the selected output. The slider is optimistic; the real value comes back as an event. */
  setSystemVolume(volume: number) {
    const cur = store.get().systemVolume;
    store.set({ systemVolume: { volume, muted: cur?.muted ?? false } });
    pushVolume(volume);
  },
  async toggleMute() {
    const cur = store.get().systemVolume;
    if (cur) await guarded(null, () => bridge.setSystemMute(!cur.muted));
  },

  /** Carry the 3D scene into the object workspace: the front pair of a stereo file starts where the scene had it. */
  openWorkspace() {
    const s = store.get();
    if (s.mode.kind !== "space3d") return;
    const channels = s.track?.channels ?? 2;
    const objects = defaultObjects(channels);
    if (channels === 2) {
      const parts = spaceParts(s.mode).filter((p) => p.kind === "front");
      parts.forEach((p, i) => { objects[i] = { ...objects[i], azimuth: p.azimuth, elevation: p.elevation }; });
    }
    const target = s.mode.target === "7.1.4" ? "7.1" : s.mode.target;
    const kept = s.modeMemory.objects as Extract<Mode, { kind: "objects" }>;
    store.set({ modeMemory: { ...s.modeMemory, objects: { ...kept, objects, target } } });
    actions.setModeKind("objects");
  },

  setModeKind(kind: ModeKind) {
    actions.exitAb();
    actions.exitModeAb();
    actions.clearMonitor();
    let mode = migrateMode(store.get().modeMemory[kind]);
    if (mode.kind === "objects") mode = { ...mode, objects: fitObjects(mode.objects, store.get().track?.channels ?? 2) };
    recorded(() => store.set({ mode, modeMemory: { ...store.get().modeMemory } }));
    persist(store.get());
    void serial(async () => {
      store.set({ busy: "Rebuilding output" });
      try {
        applyTrack(await bridge.setMode(mode));
      } finally {
        store.set({ busy: null });
      }
    });
  },

  patchMode(patch: Partial<Mode>) {
    actions.exitAb();
    actions.exitModeAb();
    recorded(() => {
      const s = store.get();
      const mode = { ...s.mode, ...patch } as Mode;
      store.set({ mode, modeMemory: { ...s.modeMemory, [mode.kind]: mode } });
      persist(store.get());
      pushMode(mode);
    });
  },

  /** Put a whole mode in place (a change of kind, such as moving the upmix onto headphones). */
  replaceMode(mode: Mode) {
    actions.exitAb();
    actions.exitModeAb();
    actions.clearMonitor();
    recorded(() => {
      const s = store.get();
      store.set({ mode, modeMemory: { ...s.modeMemory, [mode.kind]: mode } });
      persist(store.get());
    });
    void serial(async () => {
      store.set({ busy: "Rebuilding output" });
      try {
        applyTrack(await bridge.setMode(mode));
      } finally {
        store.set({ busy: null });
      }
    });
  },

  setListenOn(on: "speakers" | "headphones") {
    const m = store.get().mode;
    store.set({ listenOn: on });
    if (m.kind === "upmix" || m.kind === "virtualSurround") {
      const next = withListenOn(m, on);
      if (next.kind !== m.kind) actions.replaceMode(next);
    } else if (m.kind === "space3d") {
      const target = on === "headphones" ? "headphones" : m.target === "headphones" ? "5.1" : m.target;
      if (target !== m.target) actions.patchMode({ target });
    }
  },

  // ---- the speakers: what is heard, never what is measured or exported
  setListen: (patch: Partial<State["listen"]>) => store.set({ listen: { ...store.get().listen, ...patch } }),
  patchRoom(patch: Partial<Room>) {
    const { speakers, deviceId, devices } = store.get();
    const key = outputKey(deviceId, devices);
    store.set({ speakers: { ...speakers, rooms: { ...speakers.rooms, [key]: { ...roomOf(speakers, key), ...patch } } } });
    persist(store.get());
  },
  /** Set the speakers of a layout on the output in use. Setting one switches the calibration on. */
  setSpeakers(layout: string, list: SpeakerCal[]) {
    const { speakers, deviceId, devices, channelTest } = store.get();
    const room = roomOf(speakers, outputKey(deviceId, devices));
    actions.patchRoom({ on: true, layouts: { ...room.layouts, [layout]: list } });
    if (channelTest) void guarded(null, () => bridge.setTestSpeakers(toEngine(list)));
  },
  saveSpeakerProfile(name: string, layout: string, list: SpeakerCal[]) {
    const { speakers } = store.get();
    const rest = speakers.profiles.filter((p) => p.name !== name);
    if (!name || rest.length >= MAX_PROFILES) return;
    store.set({ speakers: { ...speakers, profiles: [...rest, { name, layout, speakers: list }].sort((a, b) => a.name.localeCompare(b.name)) } });
    persist(store.get());
    notify(`Speaker profile "${name}" saved`);
  },
  deleteSpeakerProfile(name: string) {
    const { speakers } = store.get();
    store.set({ speakers: { ...speakers, profiles: speakers.profiles.filter((p) => p.name !== name) } });
    persist(store.get());
  },
  /** Noise for a sound level meter: one speaker until stopped, or all in turn, with their trims in place. */
  async startLevelNoise(layout: string, list: SpeakerCal[], channel: number | null) {
    store.set({ channelTestLayout: layout });
    if (store.get().status?.state === "playing") await actions.togglePlay();
    await guarded("Could not play the noise", () => bridge.startChannelTest(layout, store.get().deviceId, channel, toEngine(list)));
  },

  // ---- listening checks: what is heard, never what is exported
  setMonitor(patch: Partial<MonitorState>) {
    const monitor = { ...store.get().monitor, ...patch };
    store.set({ monitor });
    void guarded("Could not change the listening check", () => bridge.setMonitor(monitor));
  },
  clearMonitor() {
    const m = store.get().monitor;
    if (m.check !== "off" || m.solo || m.mute) actions.setMonitor(MONITOR_OFF);
  },
  toggleSpeakerSolo: (channel: number) => actions.setMonitor({ solo: store.get().monitor.solo ^ (1 << channel) }),
  toggleSpeakerMute: (channel: number) => actions.setMonitor({ mute: store.get().monitor.mute ^ (1 << channel) }),

  // ---- compare the mode with Original at the same loudness
  async toggleModeAb() {
    if (store.get().modeAb) return actions.exitModeAb();
    actions.exitAb();
    const s = store.get();
    if (!s.track) return notify("Load a track to compare", "error");
    if (s.mode.kind === "bypass") return notify("Choose 3D or the upmix to compare it with the original");
    store.set({ busy: "Measuring loudness" });
    try {
      const r = await guarded("Could not measure loudness for the comparison", () => bridge.abModes(s.track!.path, s.mode, s.params));
      if (!r) return;
      const now = store.get();
      store.set({ modeAb: { mode: now.mode, gainDb: now.params.gainDb, matchDb: r.matchDb } });
      const params = { ...now.params, gainDb: Math.max(-24, Math.min(24, now.params.gainDb + r.matchDb)) };
      store.set({ params, mode: DEFAULT_MODES.bypass });
      pushParams(params);
      void serial(async () => applyTrack(await bridge.setMode(DEFAULT_MODES.bypass)));
    } finally {
      store.set({ busy: null });
    }
  },
  exitModeAb() {
    const s = store.get();
    if (!s.modeAb) return;
    const { mode, gainDb } = s.modeAb;
    const params = { ...s.params, gainDb };
    store.set({ modeAb: null, mode, params });
    pushParams(params);
    void serial(async () => applyTrack(await bridge.setMode(mode)));
  },

  // ---- object mode: one source per channel of the file
  setObject(index: number, patch: Partial<ObjectPos>) {
    const m = store.get().mode;
    if (m.kind !== "objects" || !m.objects[index]) return;
    const objects = m.objects.map((o, i) => (i === index ? { ...o, ...patch } : o));
    actions.patchMode({ objects });
  },

  setObjectsTarget(target: ObjectsTarget) {
    const m = store.get().mode;
    if (m.kind !== "objects" || m.target === target) return;
    actions.patchMode({ target });
  },

  setListenerYaw: (listenerYaw: number) => actions.patchMode({ listenerYaw }),

  /** Put every source back where the file's own layout has it. */
  resetObjects() {
    const s = store.get();
    if (s.mode.kind !== "objects") return;
    actions.patchMode({ objects: defaultObjects(s.track?.channels ?? s.mode.objects.length), listenerYaw: 0 });
  },

  /** Keep the current settings in slot A or B. */
  slotStore(id: SlotId) {
    if (store.get().ab) actions.exitAb();
    store.set({ slots: slotsStore(store.get().slots, id, store.get().params) });
  },

  /** Switch to the settings kept in a slot. The change goes through undo like any edit. */
  slotRecall(id: SlotId) {
    if (store.get().ab) actions.exitAb();
    const p = recallSlot(store.get().slots, id);
    if (!p) return notify(`Slot ${id.toUpperCase()} is empty. Store the current settings in it first.`, "error");
    recorded(() => {
      store.set({ params: p, slots: { ...store.get().slots, active: id } });
      persist(store.get());
      pushParams(p);
    }, `slot:${id}`);
  },

  slotCopy(from: SlotId) {
    store.set({ slots: copySlot(store.get().slots, from) });
  },

  slotSwap() {
    store.set({ slots: swapSlots(store.get().slots) });
  },

  slotReset() {
    store.set({ slots: EMPTY_SLOTS });
  },

  /** Leave B and return to the settings as they were (A). */
  exitAb() {
    const ab = store.get().ab;
    if (!ab) return;
    store.set({ ab: null, params: ab.saved });
    persist(store.get());
    pushParams(ab.saved);
  },

  /** Compare against the original, level matched. The engine measures both versions of the programme first. */
  async toggleAb(on: boolean) {
    const s = store.get();
    if (!on) return actions.exitAb();
    if (s.ab) return;
    if (!s.track) return notify("Load a track to compare", "error");
    store.set({ busy: "Measuring loudness" });
    try {
      const r = await guarded("Could not measure loudness for the comparison", () => bridge.abMatch(s.track!.path, s.mode, s.params));
      if (!r) return;
      const raw: Params = { ...s.params, eq: DEFAULT_BANDS.map((b) => ({ ...b })), fx: cloneFx(), gainDb: Math.max(-24, Math.min(24, r.matchDb)) };
      store.set({ ab: { ...r, saved: s.params }, params: raw });
      pushParams(raw);
    } finally {
      store.set({ busy: null });
    }
  },

  patchParams(patch: Partial<Params>) {
    if (store.get().ab) actions.exitAb();
    recorded(() => {
      const params = { ...store.get().params, ...patch };
      store.set({ params });
      persist(store.get());
      pushParams(params);
    });
  },

  patchBand(index: number, patch: Partial<Band>) {
    putEq(eqNow().map((b, i) => (i === index ? { ...b, ...patch } : b)));
  },

  /** Listen to only what one band acts on (a band-pass at its frequency and Q). Null ends the solo. */
  setEqSolo(index: number | null) {
    const now = store.get().params.eqSolo ?? null;
    actions.patchParams({ eqSolo: now === index ? null : index });
  },

  setEqAutoGain: (on: boolean) => actions.patchParams({ eqAutoGain: on }),

  applyEqPreset(preset: EqPreset) {
    store.set({ used: { ...store.get().used, eq: preset.name } });
    putEq(applyPreset(eqNow(), preset));
  },

  setEqChannel: (eqChannel: number | null) => store.set({ eqChannel }),
  /** Let a channel follow the shared curve again. */
  joinEq(channel: number) {
    const own = [...(store.get().params.eqChannels ?? [])];
    own[channel] = null;
    actions.patchParams({ eqChannels: trimmed(own) });
  },

  patchFx<K extends keyof Fx>(section: K, patch: Partial<Fx[K]>) {
    const fx = store.get().params.fx;
    actions.patchParams({ fx: { ...fx, [section]: { ...fx[section], ...patch } } });
  },

  resetFx() {
    store.set({ used: { ...store.get().used, venue: undefined } });
    actions.patchParams({ fx: cloneFx() });
  },

  /** Move an effect one place earlier or later in the chain. */
  moveFxStage(position: number, delta: -1 | 1) {
    const fx = store.get().params.fx;
    actions.patchParams({ fx: { ...fx, order: moveStage(effectiveOrder(fx), position, delta) } });
  },

  resetFxOrder() {
    actions.patchParams({ fx: { ...store.get().params.fx, order: [...DEFAULT_ORDER] } });
  },

  /** Bypass or engage one effect without touching its settings. */
  setFxStageEnabled(key: FxStageKey, on: boolean) {
    if (key === "filters") actions.patchFx("filters", { hpEnabled: on, lpEnabled: on });
    else actions.patchFx(key, { enabled: on } as never);
  },

  fxStageEnabled: (key: FxStageKey) => stageEnabled(store.get().params.fx, key),

  /** Apply a venue: its EQ gains, its effects rack and its output gain. The spatial mode is left alone. */
  applyVenue(v: Venue) {
    store.set({ used: { ...store.get().used, venue: v.name, eq: undefined } });
    actions.patchParams({ eq: applyPreset(store.get().params.eq, { gains: v.eq }), eqChannels: [], fx: cloneFx(v.fx), gainDb: v.gainDb });
  },

  resetEq() {
    store.set({ used: { ...store.get().used, eq: undefined } });
    putEq(DEFAULT_BANDS.map((b) => ({ ...b })));
  },

  async setOutput(layout: string) {
    applyTrack(await guarded("Rebuilding output", () => bridge.setOutput(layout)).then((t) => t ?? null));
  },

  // ---- devices
  async refreshDevices() {
    const devices = await guarded(null, () => bridge.listDevices());
    if (devices) store.set({ devices });
  },

  async selectDevice(id: string | null) {
    store.set({ busy: "Switching device" });
    try {
      await bridge.setDevice(id);
      store.set({ deviceId: id, deviceProblem: null });
      persist(store.get());
      void actions.probeDevice(id);
    } catch (e) {
      const raw = e instanceof Error ? e.message : String(e);
      if (isDeviceUnavailable(raw)) await actions.fallBackToDefault(friendlyError(raw));
      else notify(friendlyError(raw), "error");
    } finally {
      store.set({ busy: null });
    }
  },

  /** A chosen output cannot be used: follow the Windows default so audio keeps working, and say why. */
  async fallBackToDefault(reason: string) {
    store.set({ deviceId: null, deviceProblem: { message: reason }, probe: null });
    persist(store.get());
    try {
      await bridge.setDevice(null);
    } catch (e) {
      store.set({ deviceProblem: { message: `${reason} The Windows default output could not be opened either: ${msg(e)}` } });
    }
    await actions.refreshDevices();
    void actions.probeDevice(null);
  },

  /**
   * Re-apply the remembered output at start-up. A saved pin whose device is gone (unplugged, or a
   * driver update changed its ID) is dropped with an explanation instead of an error.
   */
  async useSavedDevice() {
    await actions.refreshDevices();
    const { deviceId, devices } = store.get();
    if (deviceId === null) return;
    if (devices.length > 0 && !devices.some((d) => d.id === deviceId)) {
      await actions.fallBackToDefault("Your previously selected output device is no longer available, so Vyomdhvani is following the Windows default.");
      return;
    }
    try {
      await bridge.setDevice(deviceId);
    } catch (e) {
      const raw = e instanceof Error ? e.message : String(e);
      if (isDeviceUnavailable(raw)) await actions.fallBackToDefault(friendlyError(raw));
      else throw e;
    }
  },

  dismissDeviceProblem: () => store.set({ deviceProblem: null }),

  async probeDevice(id: string | null) {
    store.set({ probing: true });
    const probe = await guarded(null, () => bridge.probeDevice(id));
    store.set({ probe: probe ?? null, probing: false });
  },

  async setAutoSwitch(on: boolean) {
    const ok = await guarded(null, async () => {
      await bridge.setAutoSwitch(on);
      return true;
    });
    if (ok) {
      store.set({ autoSwitch: on });
      persist(store.get());
    }
  },

  async setLowLatency(on: boolean) {
    const ok = await guarded("Rebuilding output", async () => {
      await bridge.setLowLatency(on);
      return true;
    });
    if (ok) {
      store.set({ lowLatency: on });
      persist(store.get());
    }
  },

  async recoverDevice() {
    await actions.selectDevice(store.get().deviceId);
  },

  /** Recovery step 1+3: rescan the endpoints, then reopen the output on whatever is now valid. */
  async rescanAndReopen() {
    await actions.refreshDevices();
    const { deviceId, devices } = store.get();
    if (deviceId !== null && !devices.some((d) => d.id === deviceId)) {
      await actions.fallBackToDefault("The previously selected output device is still not available, so Vyomdhvani is following the Windows default.");
      return;
    }
    store.set({ deviceProblem: null });
    await actions.selectDevice(deviceId);
  },

  async startChannelTest(layout: string) {
    store.set({ channelTestLayout: layout });
    await guarded(null, () => bridge.startChannelTest(layout, store.get().deviceId));
  },
  stopChannelTest: () => {
    const cc = store.get().channelCheck;
    store.set({ channelCheck: { ...cc, playing: null, asking: null } });
    return guarded(null, () => bridge.stopChannelTest());
  },
  setChannelCheckLayout(layout: string) {
    store.set({ channelCheck: { layout, playing: null, asking: null, results: store.get().channelCheck.results } });
  },
  /** Play one speaker's tone; when it ends the page asks whether it was heard. */
  async playChannelPad(layout: string, index: number, name: string) {
    const cc = store.get().channelCheck;
    store.set({ channelTestLayout: layout, channelCheck: { ...cc, layout, playing: name, asking: null } });
    const ok = await guarded("Could not play the test tone", () => bridge.startChannelTest(layout, store.get().deviceId, index).then(() => true));
    if (!ok) store.set({ channelCheck: { ...store.get().channelCheck, playing: null } });
  },
  answerChannel(layout: string, name: string, heard: boolean) {
    const cc = store.get().channelCheck;
    store.set({ channelCheck: { ...cc, asking: null, results: { ...cc.results, [`${layout}:${name}`]: heard ? "heard" : "silent" } } });
  },
  resetChannelCheck() {
    store.set({ channelCheck: { ...store.get().channelCheck, playing: null, asking: null, results: {} } });
  },

  // ---- presets
  async refreshPresets() {
    const presets = await guarded(null, () => bridge.listPresets());
    if (presets) store.set({ presets });
  },

  /** Returns false when the name is taken and `overwrite` was not given. */
  async savePreset(name: string, overwrite = false): Promise<boolean> {
    const s = store.get();
    try {
      await bridge.savePreset(name, s.mode, s.params, overwrite);
    } catch (e) {
      const m = msg(e);
      if (m.includes("already exists")) return false;
      notify(m, "error");
      return true;
    }
    store.set({ used: { ...store.get().used, spatial: { name: name.trim(), as: soundOf(store.get()) } } });
    notify(`Preset "${name.trim()}" saved`);
    await actions.refreshPresets();
    return true;
  },

  async loadPreset(name: string) {
    const file = await guarded("Loading preset", () => bridge.loadPreset(name));
    if (!file) return;
    const s = store.get();
    const loaded = migrateMode(file.mode);
    recorded(() => store.set({ mode: loaded, modeMemory: { ...s.modeMemory, [loaded.kind]: loaded }, params: file.params }), `preset:${file.name}`);
    persist(store.get());
    // a slider nudge just before may still have a trailing send queued; it would land after the preset and undo it
    pushParams.cancel();
    pushMode.cancel();
    await serial(async () => {
      await bridge.setParams(file.params);
      applyTrack(await bridge.setMode(loaded));
    });
    store.set({ used: { spatial: { name: file.name, as: soundOf(store.get()) } } });
    notify(`Preset "${file.name}" loaded`);
  },

  async deletePreset(name: string) {
    await guarded(null, () => bridge.deletePreset(name));
    await actions.refreshPresets();
  },

  // ---- export
  async addExportFiles() {
    const files = await bridge.pickAudioFiles();
    if (!files.length) return;
    const have = new Set(store.get().exportInputs);
    store.set({ exportInputs: [...store.get().exportInputs, ...files.filter((f) => !have.has(f))] });
  },
  /** Put the Studio's mix in the queue. */
  queueStudioMix() {
    const list = store.get().exportInputs;
    if (!list.includes(STUDIO_MIX)) store.set({ exportInputs: [STUDIO_MIX, ...list] });
  },
  /** From the Studio: open the Export page on the mix. The song that was loaded steps aside; a queue of several files is kept. */
  exportStudioMix() {
    const s = store.get();
    if (!s.studio?.end) return notify("Put a clip on the timeline first", "error");
    if (s.exportJob.state !== "running") {
      if (s.exportInputs.length < 2) store.set({ exportInputs: [STUDIO_MIX] });
      else actions.queueStudioMix();
    }
    actions.setPage("export");
  },
  removeExportInput: (path: string) => store.set({ exportInputs: store.get().exportInputs.filter((p) => p !== path) }),
  clearExportInputs: () => store.set({ exportInputs: [] }),
  cancelExport: () => guarded(null, () => bridge.cancelExport()),

  /** Export every queued input. One input asks for a file name; several ask for a folder. */
  addRender(preset: string) {
    const p = RENDER_PRESETS[preset];
    if (!p) return;
    const list = store.get().exportRenders;
    if (list.length >= 8) return notify("A batch holds up to eight renders.", "error");
    let n = 1;
    while (list.some((r) => r.id === `r${n}`)) n++;
    const id = `r${n}`;
    store.set({ exportRenders: [...list, { id, ...p, enabled: true }], exportRender: id });
  },
  removeRender(id: string) {
    const list = store.get().exportRenders.filter((r) => r.id !== id);
    if (!list.length) return;
    store.set({ exportRenders: list, exportRender: store.get().exportRender === id ? list[0].id : store.get().exportRender });
  },
  updateRender(id: string, patch: Partial<Pick<ExportRender, "format" | "rate" | "enabled" | "name">>) {
    store.set({ exportRenders: store.get().exportRenders.map((r) => (r.id === id ? { ...r, ...patch } : r)) });
  },
  selectRender: (id: string) => store.set({ exportRender: id }),
  /** The mode a render is made with: the current one, or the upmix to its layout. */
  renderMode(r: ExportRender): Mode {
    return r.kind === "current" ? store.get().mode : ({ ...DEFAULT_MODES.upmix, layout: r.kind } as Mode);
  },
  /** Run every render that is on, one after the other, into one folder; a single render of a single file keeps its own save dialog. */
  async runRenders(overwrite: boolean) {
    const s = store.get();
    const list = s.exportRenders.filter((r) => r.enabled);
    if (!list.length) return notify("Turn on at least one render.", "error");
    const opts = (r: ExportRender) => ({ format: r.format, rate: r.rate === "src" ? null : Number(r.rate), overwrite, mode: actions.renderMode(r) });
    if (list.length === 1 && s.exportInputs.length === 1) return actions.runExport(opts(list[0]));
    if (!s.exportInputs.length) return notify("Add at least one file to export", "error");
    const dir = await bridge.pickFolder();
    if (!dir) return;
    const batch = { results: [] as ExportResult[], index: 0, total: list.length, names: list.map((r) => r.name), cancelled: false, wake: null as (() => void) | null };
    renderBatch = batch;
    try {
      for (let i = 0; i < list.length; i++) {
        batch.index = i;
        // the host reports the end of a render by an event: wait for it before the next one starts
        await new Promise<void>((done) => {
          batch.wake = done;
          void actions.runExport({ ...opts(list[i]), outputDir: dir }).then(() => { if (store.get().exportJob.state === "error") done(); });
        });
        const job = store.get().exportJob;
        if (batch.cancelled || job.state === "error") break;
        batch.results = job.results;
      }
    } finally {
      renderBatch = null;
    }
  },

  async runExport(opts: { format: ExportFormat; rate: number | null; overwrite: boolean; mode?: Mode; outputDir?: string }) {
    const s = store.get();
    const inputs = s.exportInputs;
    if (!inputs.length) return notify("Add at least one file to export", "error");
    const ext = opts.format.startsWith("flac") ? "flac" : "wav";
    const custom = activeCustomLayout(s);
    if (custom) {
      const report = checkLayout(custom);
      if (report.errors.length) return notify(report.errors[0], "error");
      if (opts.format.startsWith("flac")) return notify("FLAC cannot carry a custom speaker array. Choose a WAV format.", "error");
    }
    const m = opts.mode ?? s.mode;
    const suffix = custom ? `_array-${custom.speakers.reduce((n, sp) => Math.max(n, sp.output + 1), 0)}ch` : m.kind === "upmix" ? `_${m.layout}` : m.kind === "virtualSurround" ? `_virtual-${m.layout}` : { orbit: "_orbit", binauralOrbit: "_hrtf-orbit", bypass: "_proc", space3d: `_3d-${(m as { target?: string }).target === "headphones" ? "hp" : (m as { target?: string }).target}`, objects: { headphones: "_objects-hp", "5.1": "_objects-5.1", "7.1": "_objects-7.1" }[(m as { target?: string }).target ?? "headphones"] }[m.kind];
    let outputFile: string | null = null;
    let outputDir: string | null = null;
    if (opts.outputDir) {
      outputDir = opts.outputDir;
    } else if (inputs.length === 1) {
      const mix = inputs[0] === STUDIO_MIX;
      const base = mix ? `${(s.studio?.name || "Untitled").replace(/[^\p{L}\p{N}\-_ ()]/gu, "_")} mix` : (inputs[0].split(/[\\/]/).pop() ?? "export").replace(/\.[^.]+$/, "");
      outputFile = await bridge.pickSavePath(`${base}${mix && !custom && m.kind === "bypass" ? "" : suffix}.${ext}`);
      if (!outputFile) return;
    } else {
      outputDir = await bridge.pickFolder();
      if (!outputDir) return;
    }
    store.set({ exportJob: { ...IDLE_EXPORT, state: "running", jobCount: inputs.length } });
    try {
      await bridge.exportBatch({ inputs, outputDir, outputFile, mode: m, params: s.params, format: opts.format, rate: opts.rate, overwrite: opts.overwrite, layout: custom ? layoutToJson(custom) : null, layoutBassManagement: custom ? s.layoutBass : false });
    } catch (e) {
      store.set({ exportJob: { ...IDLE_EXPORT, state: "error", error: msg(e) } });
    }
  },
};
