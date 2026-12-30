// A clean start: what a launch begins with, and what New, Open, Discard, Save and closing the window leave behind.

import { beforeAll, beforeEach, expect, it, vi } from "vitest";

// what an earlier version saved, with a whole piece of work in it
vi.hoisted(() => {
  localStorage.setItem("vyomdhvani.settings.v1", JSON.stringify({
    params: { gainDb: -11 }, mode: { kind: "upmix" }, modeMemory: {}, layoutActive: true, layoutBass: true, queue: ["C:\\Music\\old.wav"],
    deviceId: "my-interface", lowLatency: true, autoSwitch: false, settings: { reduceMotion: "on" },
  }));
});

import { bridge } from "../services/audioBridge";
import { studioMockReset } from "../services/studioMock";
import { actions, DEFAULT_PARAMS, remember, remembered, store, type LeaveAnswer } from "./store";

const WORK = ["queue", "queueIndex", "layout", "layoutActive", "layoutBass", "layoutPast", "track", "waveform", "analysis", "mode", "modeMemory", "params", "monitor", "listenOn", "modeAb", "ab", "slots",
  "loop", "exportRenders", "exportRender", "exportInputs", "stems", "studioSel", "studioCursor", "studioMarker", "studioTrack", "armed", "foldedFolders", "undoDepth", "redoDepth"] as const;
const work = () => JSON.parse(JSON.stringify(Object.fromEntries(WORK.map((k) => [k, store.get()[k]]))));
const atLaunch = work();
const launched = { deviceId: store.get().deviceId, lowLatency: store.get().lowLatency, autoSwitch: store.get().autoSwitch, motion: store.get().settings.reduceMotion };
const until = (f: () => boolean) => vi.waitFor(() => expect(f()).toBe(true), { timeout: 3000 });

beforeAll(async () => { await actions.init(); });
beforeEach(async () => { studioMockReset(); await actions.studioNew(); });

/** Something on every page. */
async function busy() {
  await actions.openTrack("C:\\Music\\song.wav", false);
  actions.setModeKind("space3d");
  actions.patchParams({ gainDb: -6 });
  actions.toggleLoop();
  actions.setMonitor({ mute: 1 });
  actions.addRender("stereo");
  store.set({ layoutActive: true, layoutBass: true });
  remember("studio.view", "routing");
  await actions.studioImport(["C:\\Audio\\Vox.wav"]);
  await until(() => store.get().analysis !== null && store.get().waveform !== null);
  expect(work()).not.toEqual(atLaunch);
}
/** Do something that asks about the unsaved work, and answer. */
async function answered(run: () => Promise<unknown>, a: LeaveAnswer) {
  const p = run();
  await until(() => store.get().leaving !== null);
  actions.leave(a);
  await p;
  expect(store.get().leaving).toBeNull();
}
const isFresh = () => {
  expect(work()).toEqual(atLaunch);
  expect(remembered("studio.view", "arrange")).toBe("arrange");
};

it("a launch takes the output and the preferences from the last one, and nothing of its work", () => {
  expect(launched).toEqual({ deviceId: "my-interface", lowLatency: true, autoSwitch: false, motion: "on" });
  expect(atLaunch.params).toEqual(JSON.parse(JSON.stringify(DEFAULT_PARAMS)));
  expect(atLaunch.mode).toEqual({ kind: "bypass" });
  expect(atLaunch.queue).toEqual([]);
  expect(atLaunch.layoutActive).toBe(false);
});

it("New session, discarding: every page and the engine are as at launch", async () => {
  await busy();
  const unload = vi.spyOn(bridge, "unloadTrack"), params = vi.spyOn(bridge, "setParams"), mode = vi.spyOn(bridge, "setMode"), before = store.get().workspace;
  await answered(actions.studioNew, "discard");
  isFresh();
  expect(store.get().studio?.tracks.map((t) => t.kind)).toEqual(["master"]);
  expect(store.get().workspace).toBe(before + 1);
  expect(unload).toHaveBeenCalledTimes(1);
  // nothing older reaches the engine afterwards
  await new Promise((r) => setTimeout(r, 200));
  expect(params.mock.lastCall![0]).toEqual(DEFAULT_PARAMS);
  expect(mode.mock.lastCall![0]).toEqual({ kind: "bypass" });
  vi.restoreAllMocks();
});

it("New session, saving: the file is written first, then every page is as at launch", async () => {
  await busy();
  const save = vi.spyOn(bridge, "projectSave");
  await answered(actions.studioNew, "save");
  expect(save).toHaveBeenCalledTimes(1);
  isFresh();
  vi.restoreAllMocks();
});

it("Cancel, or no file chosen to save to, changes nothing", async () => {
  await busy();
  const was = work();
  await answered(actions.studioNew, "cancel");
  expect(work()).toEqual(was);
  vi.spyOn(bridge, "pickProjectSave").mockResolvedValue(null);
  await answered(actions.studioNew, "save");
  expect(work()).toEqual(was);
  expect(store.get().studio?.tracks).toHaveLength(2);
  vi.restoreAllMocks();
});

it("saved work is not asked about, and saving alone changes no page", async () => {
  await busy();
  const was = work();
  expect(await actions.saveProject()).toBe(true);
  expect(work()).toEqual(was);
  await actions.studioNew();
  isFresh();
});

it("closing the window asks, and closes only after Save or Discard", async () => {
  const leave = vi.spyOn(bridge, "leaveApp"), fresh = vi.spyOn(bridge, "studioNew");
  await busy();
  await answered(actions.closeApp, "cancel");
  expect(leave).not.toHaveBeenCalled();
  // a second press of the close button while it is being asked does not ask twice
  const first = actions.closeApp();
  await until(() => store.get().leaving !== null);
  await actions.closeApp();
  expect(leave).not.toHaveBeenCalled();
  actions.leave("discard");
  await first;
  expect(fresh).toHaveBeenCalledTimes(1);
  expect(leave).toHaveBeenCalledTimes(1);
  vi.restoreAllMocks();
});

it("opening another session leaves nothing of the last one on any page", async () => {
  await busy();
  await bridge.studioNew();
  const { path } = await bridge.projectSave("C:\\Demo\\Other.vyom", JSON.stringify({ ...actions.sessionSnapshot(), mode: { kind: "bypass" }, params: DEFAULT_PARAMS, queue: [], queueIndex: -1, positionSecs: 0, hrtf: null, layout: null }), "");
  await busy();
  await answered(() => actions.openProject(path!), "discard");
  store.set({ page: "bench" });
  isFresh();
  expect(store.get().studio?.path).toBeTruthy();
});

it("discarding the Studio work found at start also lets its unfinished recording go", async () => {
  const recover = vi.spyOn(bridge, "recordRecover");
  store.set({ studioRecovery: { name: "x", tracks: 1, clips: 1, savedAt: 1, path: null, missing: 0 } });
  await actions.resolveStudioRecovery(false);
  expect(recover.mock.calls).toEqual([[true]]);
  vi.restoreAllMocks();
});
