// Tiny external store. Components subscribe through selectors, so the 30 Hz status stream only
// re-renders the pieces that read it. Selectors must return stable values (primitives or
// references that only change when the underlying data changes).

import { copy as copySlot, EMPTY_SLOTS, recall as recallSlot, store as slotsStore, swap as swapSlots, type SlotId, type Slots } from "./slots";
import { defaultObjects, fitObjects, type ObjectPos, type ObjectsTarget } from "./objects";
import { friendlyError, isDeviceUnavailable } from "./errors";
import { applyPreset, type EqPreset } from "./eqPresets";
import { cloneFx } from "./fxDefaults";
import { emptyHistory, recordEdit, redoStep, undoStep, type History, type Snapshot } from "./history";
import { mergeItems, sanitiseItems, type LibraryItem } from "./library";
import { formatDiagnostics } from "./diagnostics";
import { defaultSessionName, type AbMatch, SESSION_FORMAT, SESSION_VERSION, sessionFileName, type SessionDoc, type StemImport, type StemSet } from "./session";
import { DEFAULT_ORDER, effectiveOrder, moveStage, stageEnabled, type FxStageKey } from "./fxChain";
import {
  addSpeaker, checkLayout, distanceDelays, domeLayout, layoutFromJson, layoutToJson, PRESETS, removeSpeaker, ringLayout, updateSpeaker,
  type CustomLayout, type LayoutSpeaker,
} from "./layout";
import { useSyncExternalStore } from "react";
import { bridge } from "../services/audioBridge";
import type {
  Analysis, Band, ChannelTestEvent, Device, ExportFormat, ExportProgress, ExportResult, Fx, HrtfStatus, Mode, ModeKind, Params, PresetSummary, HrtfLibraryEntry, Probe, Sofa, Status, SystemVolume, Track, Venue,
} from "../services/types";

export type PageId = "bench" | "library" | "spatial" | "eq" | "dsp" | "mastering" | "devices" | "export" | "guide" | "settings";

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

export const DEFAULT_PARAMS: Params = {
  gainDb: 0, limiterEnabled: true, limiterCeilingDb: -1, bassManagement: false, eq: DEFAULT_BANDS, fx: cloneFx(), eqSolo: null, eqAutoGain: false,
};

export const DEFAULT_MODES = {
  bypass: { kind: "bypass" } as Mode,
  orbit: { kind: "orbit", periodSecs: 20, mix: 0.5, depth: 0.5 } as Mode,
  upmix: { kind: "upmix", centreLevel: 0.6, surroundLevel: 0.45, decorrelation: 0.35, lfe: false, layout: "5.1" } as Mode,
  binauralOrbit: { kind: "binauralOrbit", periodSecs: 20, mix: 0.6, elevationDeg: 0 } as Mode,
  virtualSurround: { kind: "virtualSurround", centreLevel: 0.6, surroundLevel: 0.45, decorrelation: 0.35, layout: "5.1" } as Mode,
  objects: { kind: "objects", target: "headphones", listenerYaw: 0, objects: defaultObjects(2) } as Mode,
};

/**
 * The custom speaker array in effect. Objects mode renders only to the standard 5.1 / 7.1 layouts or headphones, so while it
 * is on no custom array applies: otherwise export (which lets an array replace the mode) would not match playback.
 */
export function activeCustomLayout<L>(s: { layoutActive: boolean; layout: L | null; mode: Mode }): L | null {
  return s.layoutActive && s.layout && s.mode.kind !== "objects" ? s.layout : null;
}

export interface ExportJob {
  state: "idle" | "running" | "done" | "cancelled" | "error";
  fraction: number;
  jobIndex: number;
  jobCount: number;
  file: string;
  results: ExportResult[];
  error?: string;
}

const IDLE_EXPORT: ExportJob = { state: "idle", fraction: 0, jobIndex: 0, jobCount: 0, file: "", results: [] };

export interface State {
  page: PageId;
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
  params: Params;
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
  venues: Venue[];
  devices: Device[];
  deviceId: string | null; // null = system default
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

function persist(s: State) {
  try {
    localStorage.setItem(
      LS,
      JSON.stringify({ params: s.ab ? s.ab.saved : s.params, mode: s.mode, modeMemory: s.modeMemory, deviceId: s.deviceId, lowLatency: s.lowLatency, autoSwitch: s.autoSwitch, layout: s.layout, layoutActive: s.layoutActive, layoutBass: s.layoutBass, queue: s.queue, library: s.library, settings: s.settings }),
    );
  } catch {
    /* storage unavailable: settings simply do not persist */
  }
}

const saved = loadSaved();

let state: State = {
  page: "bench",
  guideTopic: "overview",
  queue: (saved as { queue?: string[] }).queue ?? [],
  queueIndex: -1,
  layout: (saved as { layout?: CustomLayout | null }).layout ?? null,
  layoutActive: (saved as { layoutActive?: boolean }).layoutActive ?? false,
  layoutBass: (saved as { layoutBass?: boolean }).layoutBass ?? false,
  layoutSelected: null,
  layoutPast: [],
  layoutFuture: [],
  status: null,
  track: null,
  mode: saved.mode ?? DEFAULT_MODES.bypass,
  modeMemory: { ...DEFAULT_MODES, ...(saved.modeMemory ?? {}) },
  params: { ...DEFAULT_PARAMS, ...(saved.params ?? {}) },
  systemVolume: null,
  waveform: null,
  analysis: null,
  analyzing: false,
  hrtf: null,
  sofa: null,
  hrtfLibrary: [],
  presets: [],
  venues: [],
  devices: [],
  deviceId: saved.deviceId ?? null,
  deviceProblem: null,
  lowLatency: saved.lowLatency ?? false,
  autoSwitch: saved.autoSwitch ?? true,
  probe: null,
  probing: false,
  channelTest: null,
  channelTestLayout: null,
  channelCheck: { layout: "stereo", playing: null, asking: null, results: {} },
  exportJob: IDLE_EXPORT,
  exportInputs: [],
  library: sanitiseItems((saved as { library?: unknown }).library),
  libraryBusy: false,
  settings: { reduceMotion: (["system", "on", "off"] as const).includes((saved as { settings?: { reduceMotion?: ReduceMotion } }).settings?.reduceMotion as ReduceMotion) ? (saved as { settings: { reduceMotion: ReduceMotion } }).settings.reduceMotion : "system" },
  diagnostics: { state: "idle", text: "" },
  ab: null,
  slots: EMPTY_SLOTS,
  undoDepth: 0,
  redoDepth: 0,
  stems: { state: "idle", sets: [] },
  busy: null,
  notice: null,
  dragOver: false,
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

let noticeTimer: number | undefined;
function notify(text: string, tone: "info" | "error" = "info") {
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

function applyTrack(t: Track | null | undefined) {
  if (t) store.set({ track: t });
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
  undoAny() {
    const s = store.get();
    if (s.page === "spatial" && s.layoutActive && s.layoutPast.length > 0) actions.layoutUndo();
    else actions.undo();
  },
  redoAny() {
    const s = store.get();
    if (s.page === "spatial" && s.layoutActive && s.layoutFuture.length > 0) actions.layoutRedo();
    else actions.redo();
  },
  setPage: (page: PageId) => store.set({ page }),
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

  async saveSession() {
    const doc = actions.sessionSnapshot();
    const path = await bridge.pickSessionSave(sessionFileName(doc.name));
    if (!path) return;
    await guarded("Could not save the session", async () => {
      await bridge.sessionSave(path, JSON.stringify(doc));
      notify(`Session saved: ${path.split(/[\\/]/).pop()}`);
    });
  },

  /** Open a session: settings, speaker array and queue are restored; playback is left stopped. */
  async openSession() {
    const path = await bridge.pickSessionOpen();
    if (!path) return;
    await guarded("Could not open that session", async () => {
      const { session, missing } = await bridge.sessionLoad(path);
      const s = store.get();
      store.set({ mode: session.mode, modeMemory: { ...s.modeMemory, [session.mode.kind]: session.mode } });
      pushMode(session.mode);
      actions.patchParams(session.params);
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
      notify(missing.length ? `Session opened. ${missing.length} file${missing.length === 1 ? " is" : "s are"} missing from disk.` : `Session opened: ${session.name || path.split(/[\\/]/).pop()}`, missing.length ? "error" : "info");
    });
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
      store.set({ status });
      if (status?.finished && !prev?.finished && store.get().queueIndex + 1 < store.get().queue.length) void actions.queueNext();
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
      store.set({
        exportJob: {
          state: p.state, fraction: p.fraction, jobIndex: p.jobIndex, jobCount: p.jobCount, file: p.file, results: p.results,
        },
      });
      if (p.state === "done") notify(`Export finished: ${p.results.filter((r) => r.ok).length} of ${p.jobCount} file(s) written.`);
      if (p.state === "cancelled") notify("Export cancelled.");
    });
    await bridge.onDeviceFollowFailed((m) => notify(`Could not follow the new default output: ${m}`, "error"));
    await bridge.onFileDrop(
      (paths) => paths[0] && void actions.openTrack(paths[0]),
      (over) => store.set({ dragOver: over }),
    );
    void guarded(null, async () => store.set({ hrtf: await bridge.hrtfStatus(), sofa: await bridge.hrtfCurrent(), hrtfLibrary: await bridge.hrtfLibrary() }));
    // Restore persisted processing state into the engine before any track loads.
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
    void actions.refreshPresets();
    void guarded(null, async () => store.set({ venues: await bridge.listVenues() }));
    void guarded(null, async () => store.set({ systemVolume: await bridge.getSystemVolume() }));
    // "Open with Vyomdhvani": load the file the app was launched with.
    const launch = await guarded(null, () => bridge.takeLaunchFile());
    if (launch) void actions.openTrack(launch.path, launch.autoplay);
  },

  async openTrack(path?: string, autoplay = true) {
    const chosen = path ?? (await bridge.pickAudioFile());
    if (!chosen) return;
    const track = await guarded("Loading", () => bridge.loadTrack(chosen));
    if (!track) return;
    actions.exitAb();
    store.set({ track, waveform: null, analysis: null, analyzing: true });
    actions.queueTouch(track.path);
    if (!store.get().exportInputs.includes(track.path)) store.set({ exportInputs: [track.path, ...store.get().exportInputs] });
    void bridge
      .waveform(track.path, 1400)
      .then((w) => store.set({ waveform: Float32Array.from(w) }))
      .catch((e) => notify(`Waveform: ${msg(e)}`, "error"));
    void bridge
      .analyzeFile(track.path)
      .then((analysis) => store.set({ analysis, analyzing: false }))
      .catch((e) => {
        store.set({ analyzing: false });
        notify(`Analysis: ${msg(e)}`, "error");
      });
    if (autoplay) await guarded(null, () => bridge.play());
  },

  async togglePlay() {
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

  setModeKind(kind: ModeKind) {
    actions.exitAb();
    let mode = store.get().modeMemory[kind];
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
    recorded(() => {
      const s = store.get();
      const mode = { ...s.mode, ...patch } as Mode;
      store.set({ mode, modeMemory: { ...s.modeMemory, [mode.kind]: mode } });
      persist(store.get());
      pushMode(mode);
    });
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
    const eq = store.get().params.eq.map((b, i) => (i === index ? { ...b, ...patch } : b));
    actions.patchParams({ eq });
  },

  /** Listen to only what one band acts on (a band-pass at its frequency and Q). Null ends the solo. */
  setEqSolo(index: number | null) {
    const now = store.get().params.eqSolo ?? null;
    actions.patchParams({ eqSolo: now === index ? null : index });
  },

  setEqAutoGain: (on: boolean) => actions.patchParams({ eqAutoGain: on }),

  applyEqPreset(preset: EqPreset) {
    actions.patchParams({ eq: applyPreset(store.get().params.eq, preset) });
  },

  patchFx<K extends keyof Fx>(section: K, patch: Partial<Fx[K]>) {
    const fx = store.get().params.fx;
    actions.patchParams({ fx: { ...fx, [section]: { ...fx[section], ...patch } } });
  },

  resetFx: () => actions.patchParams({ fx: cloneFx() }),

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
    actions.patchParams({ eq: applyPreset(store.get().params.eq, { gains: v.eq }), fx: cloneFx(v.fx), gainDb: v.gainDb });
  },

  resetEq: () => actions.patchParams({ eq: DEFAULT_BANDS.map((b) => ({ ...b })) }),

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
    notify(`Preset "${name.trim()}" saved`);
    await actions.refreshPresets();
    return true;
  },

  async loadPreset(name: string) {
    const file = await guarded("Loading preset", () => bridge.loadPreset(name));
    if (!file) return;
    const s = store.get();
    recorded(() => store.set({ mode: file.mode, modeMemory: { ...s.modeMemory, [file.mode.kind]: file.mode }, params: file.params }), `preset:${file.name}`);
    persist(store.get());
    // a slider nudge just before may still have a trailing send queued; it would land after the preset and undo it
    pushParams.cancel();
    pushMode.cancel();
    await serial(async () => {
      await bridge.setParams(file.params);
      applyTrack(await bridge.setMode(file.mode));
    });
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
  removeExportInput: (path: string) => store.set({ exportInputs: store.get().exportInputs.filter((p) => p !== path) }),
  clearExportInputs: () => store.set({ exportInputs: [] }),
  cancelExport: () => guarded(null, () => bridge.cancelExport()),

  /** Export every queued input. One input asks for a file name; several ask for a folder. */
  async runExport(opts: { format: ExportFormat; rate: number | null; overwrite: boolean }) {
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
    const m = s.mode;
    const suffix = custom ? `_array-${custom.speakers.reduce((n, sp) => Math.max(n, sp.output + 1), 0)}ch` : m.kind === "upmix" ? `_${m.layout}` : m.kind === "virtualSurround" ? `_virtual-${m.layout}` : { orbit: "_orbit", binauralOrbit: "_hrtf-orbit", bypass: "_proc", objects: { headphones: "_objects-hp", "5.1": "_objects-5.1", "7.1": "_objects-7.1" }[(m as { target?: string }).target ?? "headphones"] }[m.kind];
    let outputFile: string | null = null;
    let outputDir: string | null = null;
    if (inputs.length === 1) {
      const base = (inputs[0].split(/[\\/]/).pop() ?? "export").replace(/\.[^.]+$/, "");
      outputFile = await bridge.pickSavePath(`${base}${suffix}.${ext}`);
      if (!outputFile) return;
    } else {
      outputDir = await bridge.pickFolder();
      if (!outputDir) return;
    }
    store.set({ exportJob: { ...IDLE_EXPORT, state: "running", jobCount: inputs.length } });
    try {
      await bridge.exportBatch({ inputs, outputDir, outputFile, mode: s.mode, params: s.params, format: opts.format, rate: opts.rate, overwrite: opts.overwrite, layout: custom ? layoutToJson(custom) : null, layoutBassManagement: custom ? s.layoutBass : false });
    } catch (e) {
      store.set({ exportJob: { ...IDLE_EXPORT, state: "error", error: msg(e) } });
    }
  },
};
