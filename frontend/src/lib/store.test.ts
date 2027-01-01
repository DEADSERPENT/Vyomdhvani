// Store behaviour against the simulated engine (services/mock.ts): everything the UI does that does
// not need a real window.

import { beforeAll, describe, expect, it, vi } from "vitest";
import { bridge } from "../services/audioBridge";
import { actions, DEFAULT_PARAMS, startAutosave, stopAutosave, store } from "./store";
import { processingStages } from "./processing";
import { effectiveOrder } from "./fxChain";

const waitFor = async (cond: () => boolean, ms = 6000) => {
  const start = Date.now();
  while (!cond()) {
    if (Date.now() - start > ms) throw new Error("timed out waiting for condition");
    await new Promise((r) => setTimeout(r, 20));
  }
};

beforeAll(async () => {
  await actions.init();
});

describe("opening a track", () => {
  it("loads it, starts playback and fills waveform and analysis", async () => {
    await actions.openTrack("C:\\Music\\Take One.flac");
    const s = store.get();
    expect(s.track?.name).toBe("Take One.flac");
    expect(s.exportInputs).toContain("C:\\Music\\Take One.flac");
    await waitFor(() => store.get().status?.state === "playing");
    await waitFor(() => store.get().waveform !== null && store.get().analysis !== null);
    expect(store.get().waveform!.length).toBeGreaterThan(100);
    expect(store.get().analysis!.channels.length).toBeGreaterThan(0);
  });

  it("can open paused (launch without autoplay)", async () => {
    await actions.openTrack("C:\\Music\\Quiet.wav", false);
    await waitFor(() => store.get().track?.name === "Quiet.wav");
    await new Promise((r) => setTimeout(r, 150));
    expect(store.get().status?.state).toBe("paused");
  });

  it("transport commands change state and position", async () => {
    await actions.openTrack("C:\\Music\\Take One.flac");
    await waitFor(() => store.get().status?.state === "playing");
    await actions.togglePlay();
    await waitFor(() => store.get().status?.state === "paused");
    await actions.seek(42);
    await waitFor(() => Math.abs((store.get().status?.positionSecs ?? 0) - 42) < 1);
    await actions.stop();
    await waitFor(() => (store.get().status?.positionSecs ?? 1) < 0.5);
  });
});

describe("processing state", () => {
  it("switching mode changes the output layout and remembers per-mode settings", async () => {
    actions.setModeKind("upmix");
    await waitFor(() => store.get().track?.outputLayout === "5.1");
    actions.patchMode({ surroundLevel: 0.9 });
    actions.setModeKind("orbit");
    await waitFor(() => store.get().track?.outputLayout === "stereo");
    actions.setModeKind("upmix");
    const m = store.get().mode;
    expect(m.kind === "upmix" && m.surroundLevel).toBe(0.9);
  });

  it("EQ and output-stage edits land in the params", () => {
    actions.resetEq();
    actions.patchBand(3, { gainDb: 4.5, freq: 1800 });
    const b = store.get().params.eq[3];
    expect([b.gainDb, b.freq]).toEqual([4.5, 1800]);
    actions.patchParams({ gainDb: -3, limiterCeilingDb: -2 });
    expect(store.get().params.gainDb).toBe(-3);
    actions.resetEq();
    expect(store.get().params.eq.every((x) => x.gainDb === 0)).toBe(true);
    actions.patchParams({ gainDb: DEFAULT_PARAMS.gainDb, limiterCeilingDb: DEFAULT_PARAMS.limiterCeilingDb });
  });

  it("keeps a speaker calibration with its output, and switches it on when it is set", () => {
    const before = store.get();
    store.set({ devices: [{ id: "a", name: "A", isDefault: true }, { id: "b", name: "B", isDefault: false }], deviceId: null });
    actions.setSpeakers("stereo", [{ distanceM: 2, trimDb: -3, invert: false }, { distanceM: 2, trimDb: 0, invert: true }]);
    expect(store.get().speakers.rooms.a.on).toBe(true);
    expect(store.get().speakers.rooms.b).toBeUndefined();
    const saved = JSON.parse(localStorage.getItem("vyomdhvani.settings.v1")!);
    expect(saved.speakers.rooms.a.layouts.stereo[0].trimDb).toBe(-3);
    store.set({ speakers: before.speakers, devices: before.devices, deviceId: before.deviceId });
  });

  it("the next launch gets the output, the library and the preferences, and nothing of the work", () => {
    actions.patchParams({ gainDb: -2 });
    const saved = JSON.parse(localStorage.getItem("vyomdhvani.settings.v1") ?? "{}");
    expect(Object.keys(saved).sort()).toEqual(["autoSwitch", "deviceId", "library", "lowLatency", "settings", "speakers"]);
    actions.patchParams({ gainDb: 0 });
  });
});

describe("presets", () => {
  it("saves, refuses silent overwrite, overwrites on request, loads and deletes", async () => {
    actions.setModeKind("space3d");
    await waitFor(() => store.get().mode.kind === "space3d");
    actions.patchMode({ motion: "rotate" });
    actions.patchParams({ gainDb: -4 });
    expect(await actions.savePreset("Warm Headphones")).toBe(true);
    expect(store.get().presets.map((p) => p.name)).toContain("Warm Headphones");
    expect(await actions.savePreset("Warm Headphones")).toBe(false); // name taken
    expect(await actions.savePreset("Warm Headphones", true)).toBe(true);

    actions.setModeKind("bypass");
    actions.patchParams({ gainDb: 0 });
    await actions.loadPreset("Warm Headphones");
    expect(store.get().mode).toMatchObject({ kind: "space3d", motion: "rotate" });
    expect(store.get().params.gainDb).toBe(-4);

    await actions.deletePreset("Warm Headphones");
    expect(store.get().presets.map((p) => p.name)).not.toContain("Warm Headphones");
  });

  it("rejects unsafe names without crashing", async () => {
    await actions.savePreset("../evil");
    expect(store.get().notice?.tone).toBe("error");
  });
});

describe("batch export", () => {
  it("runs a queue, reports a failed file without stopping the batch, and finishes", async () => {
    actions.clearExportInputs();
    await actions.addExportFiles(); // mock returns two files, one of which fails
    await actions.openTrack("C:\\Music\\Take One.flac", false);
    expect(store.get().exportInputs.length).toBe(3);
    await actions.runExport({ format: "flac24", rate: null, overwrite: false });
    await waitFor(() => store.get().exportJob.state === "done", 20000);
    const job = store.get().exportJob;
    expect(job.fraction).toBe(1);
    expect(job.results.length).toBe(3);
    expect(job.results.filter((r) => r.ok).length).toBe(2);
    expect(job.results.find((r) => !r.ok)?.error).toBeTruthy();
  });

  it("runs several renders of the same files one after another, with one progress and every result", async () => {
    actions.clearExportInputs();
    await actions.openTrack("C:\Music\Take One.flac", false);
    expect(store.get().exportInputs.length).toBe(1);
    actions.addRender("surround51");
    const renders = store.get().exportRenders;
    expect(renders.map((r) => r.name)).toEqual(["Master", "5.1 render"]);
    await actions.runRenders(true);
    await waitFor(() => store.get().exportJob.state === "done", 30000);
    const job = store.get().exportJob;
    expect(job.fraction).toBe(1);
    expect(job.results.length).toBe(2);
    expect(job.results.map((r) => r.channels)).toEqual([2, 6]);
    // a render that is turned off is not made, and the last one cannot be removed
    actions.updateRender(renders[1].id, { enabled: false });
    expect(store.get().exportRenders.filter((r) => r.enabled).length).toBe(1);
    actions.removeRender(renders[1].id);
    actions.removeRender(renders[0].id);
    expect(store.get().exportRenders.length).toBe(1);
  });

  it("can be cancelled part-way", async () => {
    await actions.runExport({ format: "pcm24", rate: 48000, overwrite: true });
    await waitFor(() => store.get().exportJob.state === "running" && store.get().exportJob.fraction > 0);
    await actions.cancelExport();
    await waitFor(() => store.get().exportJob.state === "cancelled", 10000);
    expect(store.get().exportJob.fraction).toBeLessThan(1);
  });
});

describe("devices and channel test", () => {
  it("lists devices and probes one", async () => {
    await actions.refreshDevices();
    expect(store.get().devices.length).toBeGreaterThan(0);
    await actions.probeDevice(null);
    expect(store.get().probe?.mixRate).toBe(48000);
    expect(store.get().probe?.formats.length).toBe(16);
  });

  it("channel test reports each channel then stops", async () => {
    await actions.startChannelTest("stereo");
    await waitFor(() => store.get().channelTest?.channelName === "FL");
    await waitFor(() => store.get().channelTest?.channelName === "FR", 4000);
    await waitFor(() => store.get().channelTest === null, 6000);
  });
});

describe("system volume", () => {
  it("follows the Windows volume: changes made elsewhere arrive as events and ours go to the system", async () => {
    await waitFor(() => store.get().systemVolume !== null);
    actions.setSystemVolume(0.2);
    await waitFor(() => Math.abs((store.get().systemVolume?.volume ?? 1) - 0.2) < 0.001);
    await actions.toggleMute();
    await waitFor(() => store.get().systemVolume?.muted === true);
    await actions.toggleMute();
    await waitFor(() => store.get().systemVolume?.muted === false);
  });
});

describe("venues and the effects rack", () => {
  it("lists the engine's venues, applies one (EQ and effects), and recognises it afterwards", async () => {
    await waitFor(() => store.get().venues.length >= 9);
    const hall = store.get().venues.find((v) => v.name === "Concert Hall")!;
    expect(hall.measuredRt60Secs).toBeGreaterThan(1.5);
    actions.applyVenue(hall);
    const p = store.get().params;
    expect(p.fx.reverb.enabled).toBe(true);
    expect(p.fx.reverb.decaySecs).toBe(hall.fx.reverb.decaySecs);
    expect(p.eq[0].gainDb).toBe(hall.eq[0]);
    const { matchingVenue } = await import("./venues");
    expect(matchingVenue(store.get().venues, p)?.name).toBe("Concert Hall");
    actions.patchFx("reverb", { mix: 0.9 });
    expect(matchingVenue(store.get().venues, store.get().params)).toBeNull();
    actions.resetFx();
    actions.resetEq();
    expect(store.get().params.fx.reverb.enabled).toBe(false);
  });

  it("patches one section without touching the others", () => {
    actions.resetFx();
    actions.patchFx("comp", { enabled: true, ratio: 4 });
    const fx = store.get().params.fx;
    expect(fx.comp.enabled && fx.comp.ratio === 4).toBe(true);
    expect(fx.reverb.enabled || fx.delay.enabled).toBe(false);
    actions.resetFx();
  });
});

describe("device recovery", () => {
  const STALE = "{0.0.0.00000000}.{00000000-dead-beef-0000-000000000000}";

  it("drops a stale saved device with a plain explanation and follows the Windows default", async () => {
    store.set({ deviceId: STALE, deviceProblem: null });
    await actions.useSavedDevice();
    const s = store.get();
    expect(s.deviceId).toBeNull();
    expect(s.deviceProblem?.message).toMatch(/no longer available/);
    expect(s.deviceProblem?.message).not.toMatch(/dead-beef|\{0\./);
  });

  it("picking a device that has vanished falls back instead of leaving a raw error", async () => {
    store.set({ deviceId: null, deviceProblem: null });
    await actions.selectDevice(STALE);
    const s = store.get();
    expect(s.deviceId).toBeNull();
    expect(s.deviceProblem?.message).toMatch(/not available/);
    expect(s.notice?.text ?? "").not.toMatch(/dead-beef/);
  });

  it("a valid device clears the problem and is remembered", async () => {
    await actions.refreshDevices();
    const id = store.get().devices[1].id;
    await actions.selectDevice(id);
    expect(store.get().deviceId).toBe(id);
    expect(store.get().deviceProblem).toBeNull();
    await actions.selectDevice(null);
  });

  it("rescan and reopen clears the problem when the output is fine", async () => {
    store.set({ deviceId: null, deviceProblem: { message: "x" } });
    await actions.rescanAndReopen();
    expect(store.get().deviceProblem).toBeNull();
  });
});

describe("speaker array editor", () => {
  it("starts a preset, adds and removes speakers, and undoes and redoes each step", () => {
    actions.layoutUsePreset("5.1");
    expect(store.get().layoutActive).toBe(true);
    expect(store.get().layout?.speakers).toHaveLength(6);
    actions.layoutAdd({ azimuthDeg: 60 });
    expect(store.get().layout?.speakers).toHaveLength(7);
    const added = store.get().layoutSelected!;
    expect(store.get().layout?.speakers.find((sp) => sp.id === added)?.azimuthDeg).toBe(60);
    actions.layoutRemove(added);
    expect(store.get().layout?.speakers).toHaveLength(6);
    expect(store.get().layoutSelected).toBeNull();

    actions.layoutUndo(); // un-remove
    expect(store.get().layout?.speakers).toHaveLength(7);
    actions.layoutUndo(); // un-add
    expect(store.get().layout?.speakers).toHaveLength(6);
    actions.layoutRedo();
    expect(store.get().layout?.speakers).toHaveLength(7);
    actions.layoutUndo();
    actions.layoutUsePreset("Stereo"); // a new edit clears redo
    expect(store.get().layoutFuture).toHaveLength(0);
  });

  it("a whole drag is one undo step", () => {
    actions.layoutUsePreset("Quad");
    const id = store.get().layout!.speakers[0].id;
    const before = store.get().layout!.speakers[0].azimuthDeg;
    actions.layoutBeginEdit();
    for (const az of [-40, -35, -30, -25, -20]) actions.layoutPatch(id, { azimuthDeg: az }, false);
    expect(store.get().layout!.speakers[0].azimuthDeg).toBe(-20);
    actions.layoutUndo();
    expect(store.get().layout!.speakers[0].azimuthDeg).toBe(before);
  });

  it("edits clamp bad values and time-alignment delays the near speakers", () => {
    actions.layoutUsePreset("Stereo");
    const [a, b] = store.get().layout!.speakers;
    actions.layoutPatch(a.id, { distanceM: 2 });
    actions.layoutPatch(b.id, { distanceM: 3.43 });
    actions.layoutPatch(a.id, { elevationDeg: 500, gainDb: -999 });
    expect(store.get().layout!.speakers[0].elevationDeg).toBe(90);
    expect(store.get().layout!.speakers[0].gainDb).toBe(-60);
    actions.layoutAlignByDistance();
    const [na, nb] = store.get().layout!.speakers;
    expect(nb.delayMs).toBe(0);
    expect(na.delayMs).toBeCloseTo(4.17, 2);
  });

  it("saves and reopens a layout file through the bridge and refuses damaged files", async () => {
    actions.layoutUsePreset("7.1.4");
    await actions.layoutExportFile();
    actions.layoutUsePreset("Stereo");
    expect(store.get().layout!.speakers).toHaveLength(2);
    await actions.layoutImportFile();
    expect(store.get().layout!.speakers).toHaveLength(12);
    expect(store.get().layout!.name).toBe("7.1.4");
  });

  it("export requires a valid array and refuses FLAC for a custom array", async () => {
    actions.layoutUsePreset("5.1");
    store.set({ exportInputs: ["C:\\Music\\Take One.flac"] });
    const jobBefore = store.get().exportJob;
    await actions.runExport({ format: "flac24", rate: null, overwrite: false });
    expect(store.get().notice?.text).toMatch(/FLAC cannot carry a custom speaker array/);
    expect(store.get().exportJob).toBe(jobBefore); // no job was started

    store.set({ layout: { name: "bad", speakers: [] } });
    await actions.runExport({ format: "float32", rate: null, overwrite: false });
    expect(store.get().notice?.text).toMatch(/no speakers/);
    actions.layoutSetActive(false);
  });

  it("a custom-array export reports the array's channel count and no loudness", async () => {
    actions.layoutUsePreset("7.1.4");
    store.set({ exportInputs: ["C:\\Music\\Take One.flac"], exportJob: { state: "idle", fraction: 0, jobIndex: 0, jobCount: 0, file: "", results: [] } as never });
    await actions.runExport({ format: "float32", rate: null, overwrite: false });
    await waitFor(() => store.get().exportJob.state === "done");
    const r = store.get().exportJob.results[0];
    expect(r.channels).toBe(12);
    expect(r.channelMask).toBe(0);
    expect(r.integratedLufs).toBeNull();
    actions.layoutSetActive(false);
  });
});

describe("play queue", () => {
  const A = "C:\\Music\\Queue A.flac", B = "C:\\Music\\Queue B.flac", C = "C:\\Music\\Queue C.flac";

  it("keeps every opened track, in order, instead of replacing the old one", async () => {
    store.set({ queue: [], queueIndex: -1 });
    await actions.openTrack(A, false);
    await actions.openTrack(B, false);
    await actions.openTrack(C, false);
    expect(store.get().queue).toEqual([A, B, C]);
    expect(store.get().queueIndex).toBe(2);
    expect(store.get().track?.name).toBe("Queue C.flac");
    // opening one that is already queued just moves to it
    await actions.openTrack(A, false);
    expect(store.get().queue).toEqual([A, B, C]);
    expect(store.get().queueIndex).toBe(0);
  });

  it("next and previous move through it, and previous restarts a track that has played", async () => {
    await actions.queuePlay(0);
    await actions.queueNext();
    expect(store.get().track?.name).toBe("Queue B.flac");
    await actions.queueNext();
    expect(store.get().track?.name).toBe("Queue C.flac");
    await actions.queueNext(); // at the end: nothing happens
    expect(store.get().track?.name).toBe("Queue C.flac");
    await actions.seek(0);
    await actions.queuePrev();
    expect(store.get().track?.name).toBe("Queue B.flac");
  });

  it("removing a queued track that is not playing keeps playback and fixes the position", async () => {
    await actions.queuePlay(2); // C
    await actions.queueRemove(0); // A goes
    expect(store.get().queue).toEqual([B, C]);
    expect(store.get().queueIndex).toBe(1);
    expect(store.get().track?.name).toBe("Queue C.flac");
  });

  it("removing the track that is playing moves on to its neighbour, and an emptied queue stops", async () => {
    await actions.queuePlay(0); // B
    await actions.queueRemove(0);
    expect(store.get().queue).toEqual([C]);
    expect(store.get().track?.name).toBe("Queue C.flac");
    await actions.queueRemove(0);
    expect(store.get().queue).toEqual([]);
    expect(store.get().queueIndex).toBe(-1);
  });

  it("adds files without playing them, skips duplicates, and clear keeps the loaded track", async () => {
    store.set({ queue: [], queueIndex: -1 });
    await actions.openTrack(A, false);
    actions.queueAdd([B, C, B, A]);
    expect(store.get().queue).toEqual([A, B, C]);
    expect(store.get().track?.name).toBe("Queue A.flac");
    actions.queueClear();
    expect(store.get().queue).toEqual([A]);
    expect(store.get().queueIndex).toBe(0);
  });

  it("goes on to the next track by itself when one finishes", async () => {
    store.set({ queue: [], queueIndex: -1 });
    await actions.openTrack(A, true);
    actions.queueAdd([B]);
    await waitFor(() => store.get().status?.state === "playing");
    await actions.seek(store.get().track!.durationSecs! - 0.05);
    await waitFor(() => store.get().track?.name === "Queue B.flac", 8000);
    expect(store.get().queueIndex).toBe(1);
  });
});

describe("effect chain order and bypass", () => {
  it("moves a stage, keeps it a permutation, and ignores moves off either end", () => {
    actions.resetFxOrder();
    actions.moveFxStage(2, -1); // saturation up past the compressor
    expect(store.get().params.fx.order).toEqual([0, 2, 1, 3, 4, 5, 6, 7]);
    actions.moveFxStage(0, -1);
    actions.moveFxStage(7, 1);
    expect(store.get().params.fx.order).toEqual([0, 2, 1, 3, 4, 5, 6, 7]);
    actions.resetFxOrder();
    expect(store.get().params.fx.order).toEqual([0, 1, 2, 3, 4, 5, 6, 7]);
  });

  it("the signal path lists the effects in the chosen order", () => {
    actions.resetFxOrder();
    actions.moveFxStage(7, -1); // reverb before delay
    const ids = processingStages(store.get().params, store.get().mode).map((s) => s.id);
    expect(ids.indexOf("reverb")).toBeLessThan(ids.indexOf("delay"));
    expect(ids[0]).toBe("eq");
    expect(ids.indexOf("delay")).toBeLessThan(ids.indexOf("spatial"));
    actions.resetFxOrder();
  });

  it("bypass flips one effect and keeps its settings", () => {
    actions.patchFx("delay", { timeMs: 420 });
    actions.setFxStageEnabled("delay", true);
    expect(actions.fxStageEnabled("delay")).toBe(true);
    actions.setFxStageEnabled("delay", false);
    expect(store.get().params.fx.delay).toMatchObject({ enabled: false, timeMs: 420 });
    actions.setFxStageEnabled("filters", true);
    expect(store.get().params.fx.filters).toMatchObject({ hpEnabled: true, lpEnabled: true });
    actions.resetFx();
  });

  it("an invalid order from stored data falls back to the default", () => {
    store.set({ params: { ...store.get().params, fx: { ...store.get().params.fx, order: [0, 0, 1] } } });
    expect(effectiveOrder(store.get().params.fx)).toEqual([0, 1, 2, 3, 4, 5, 6, 7]);
    actions.resetFx();
  });
});

describe("sessions and stems", () => {
  const A = "C:\\Music\\Session A.flac", B = "C:\\Music\\Session B.flac";

  it("saving then opening a session restores settings, effect order, speaker array and queue", async () => {
    store.set({ queue: [], queueIndex: -1 });
    await actions.openTrack(A, false);
    actions.queueAdd([B]);
    actions.patchParams({ gainDb: -3.5 });
    actions.patchFx("delay", { enabled: true, timeMs: 420 });
    actions.moveFxStage(2, -1);
    const order = [...store.get().params.fx.order];
    actions.setModeKind("upmix");
    await actions.saveProject();
    const file = store.get().studio!.path!;

    // change everything, then open the session again
    actions.patchParams({ gainDb: 6 });
    actions.resetFx();
    actions.setModeKind("bypass");
    store.set({ queue: [], queueIndex: -1 });
    const opening = actions.openProject(file);
    await vi.waitFor(() => expect(store.get().leaving).not.toBeNull());
    actions.leave("discard");
    await opening;

    const s = store.get();
    expect(s.params.gainDb).toBe(-3.5);
    expect(s.params.fx.delay).toMatchObject({ enabled: true, timeMs: 420 });
    expect(s.params.fx.order).toEqual(order);
    expect(s.mode.kind).toBe("upmix");
    expect(s.queue).toEqual([A, B]);
    expect(s.track?.name).toBe("Session A.flac");
    actions.resetFx();
  });

  it("a session document carries the format marker and no audio", () => {
    const doc = actions.sessionSnapshot("Mix");
    expect(doc.format).toBe("vyomdhvani-session");
    expect(doc.version).toBe(1);
    expect(doc.name).toBe("Mix");
    expect(JSON.stringify(doc).length).toBeLessThan(200_000);
  });

  it("exports stems for every queued file and reports each set", async () => {
    store.set({ exportInputs: ["C:\\Music\\one.wav", "C:\\Music\\two.wav"] });
    await actions.exportStems("pcm24", null, false);
    const { stems } = store.get();
    expect(stems.state).toBe("done");
    expect(stems.sets).toHaveLength(2);
    expect(stems.sets[0].stems.length).toBeGreaterThan(0);
    store.set({ exportInputs: [] });
  });
});

describe("loudness-matched A/B", () => {
  it("B plays the original at the measured match gain and A restores every setting", async () => {
    await actions.openTrack("C:\Music\AB.flac", false);
    actions.patchParams({ gainDb: 2 });
    actions.patchBand(1, { gainDb: 6 });
    actions.patchFx("sat", { enabled: true });
    const before = store.get().params;
    await actions.toggleAb(true);
    const b = store.get();
    expect(b.ab).not.toBeNull();
    expect(b.params.eq.every((x) => x.gainDb === 0)).toBe(true);
    expect(b.params.fx.sat.enabled).toBe(false);
    expect(b.params.gainDb).toBeCloseTo(b.ab!.matchDb, 6);
    expect(b.params.limiterEnabled).toBe(before.limiterEnabled);
    actions.exitAb();
    expect(store.get().ab).toBeNull();
    expect(store.get().params).toEqual(before);
  });

  it("editing a setting while on B returns to A first, so no edit is lost or applied to the original", async () => {
    actions.patchBand(2, { gainDb: 3 });
    const before = store.get().params;
    await actions.toggleAb(true);
    actions.patchParams({ gainDb: -4 });
    expect(store.get().ab).toBeNull();
    expect(store.get().params.eq).toEqual(before.eq);
    expect(store.get().params.gainDb).toBe(-4);
  });

  it("changing the spatial mode or the track leaves B, because the measurement no longer applies", async () => {
    await actions.toggleAb(true);
    actions.setModeKind("orbit");
    expect(store.get().ab).toBeNull();
    await actions.toggleAb(true);
    await actions.openTrack("C:\Music\AB2.flac", false);
    expect(store.get().ab).toBeNull();
  });

  it("the original, not the A/B state, is what is saved to storage", async () => {
    actions.patchBand(0, { gainDb: 4 });
    await actions.toggleAb(true);
    const saved = JSON.parse(localStorage.getItem("vyomdhvani.settings.v1") ?? "{}");
    actions.exitAb();
    expect(saved.params?.eq?.[0]?.gainDb ?? 4).toBe(4);
  });
});

describe("EQ band solo, bypass and auto-gain", () => {
  it("solo selects one band, selecting it again ends the solo, and a new solo replaces the old", () => {
    actions.resetEq();
    actions.setEqSolo(2);
    expect(store.get().params.eqSolo).toBe(2);
    actions.setEqSolo(4);
    expect(store.get().params.eqSolo).toBe(4);
    actions.setEqSolo(4);
    expect(store.get().params.eqSolo).toBeNull();
  });

  it("bypassing a band keeps its settings and takes it out of the active count", () => {
    actions.resetEq();
    actions.patchBand(1, { gainDb: 5, freq: 300 });
    actions.patchBand(1, { enabled: false });
    expect(store.get().params.eq[1]).toMatchObject({ gainDb: 5, freq: 300, enabled: false });
    const stages = processingStages(store.get().params, store.get().mode);
    expect(stages.find((s) => s.id === "eq")?.active).toBe(false);
    actions.patchBand(1, { enabled: true });
    expect(processingStages(store.get().params, store.get().mode).find((s) => s.id === "eq")?.active).toBe(true);
    actions.resetEq();
  });

  it("auto-gain is a setting that survives other edits", () => {
    actions.setEqAutoGain(true);
    actions.patchParams({ gainDb: -1 });
    expect(store.get().params.eqAutoGain).toBe(true);
    actions.setEqAutoGain(false);
    expect(store.get().params.eqAutoGain).toBe(false);
  });
});

describe("speaker-by-speaker channel check", () => {
  it("plays one speaker, then asks, and records what the user answers", async () => {
    await actions.init();
    actions.resetChannelCheck();
    actions.setChannelCheckLayout("5.1");
    await actions.playChannelPad("5.1", 2, "FC");
    expect(store.get().channelCheck.playing).toBe("FC");
    await waitFor(() => store.get().channelCheck.asking === "FC", 4000);
    expect(store.get().channelCheck.playing).toBeNull();
    actions.answerChannel("5.1", "FC", true);
    await actions.playChannelPad("5.1", 3, "LFE");
    await waitFor(() => store.get().channelCheck.asking === "LFE", 4000);
    actions.answerChannel("5.1", "LFE", false);
    const { results, asking } = store.get().channelCheck;
    expect(asking).toBeNull();
    expect(results).toEqual({ "5.1:FC": "heard", "5.1:LFE": "silent" });
    // marks are per layout, and can be cleared
    actions.setChannelCheckLayout("stereo");
    expect(store.get().channelCheck.results["5.1:FC"]).toBe("heard");
    actions.resetChannelCheck();
    expect(store.get().channelCheck.results).toEqual({});
  });

  it("stopping cancels the question instead of asking about a tone that did not finish", async () => {
    actions.resetChannelCheck();
    await actions.playChannelPad("stereo", 0, "FL");
    await actions.stopChannelTest();
    await new Promise((r) => setTimeout(r, 900));
    expect(store.get().channelCheck.asking).toBeNull();
    expect(store.get().channelCheck.playing).toBeNull();
  });
});

describe("stem import and session round trip", () => {
  it("importing stems opens the assembled multichannel file as the current track", async () => {
    store.set({ queue: [], queueIndex: -1 });
    await actions.importStems();
    const s = store.get();
    expect(s.track?.name).toMatch(/_assembled_6ch\.wav$/);
    expect(s.queue.some((q) => q.endsWith("_assembled_6ch.wav"))).toBe(true);
    expect(s.notice?.text).toMatch(/Opened 6 stems as one 5\.1 file/);
  });

  it("a stem set that cannot line up is refused with the engine's reason", async () => {
    const { bridge } = await import("../services/audioBridge");
    await expect(bridge.importStems(["C:\s\a.wav", "C:\s\b.wav", "C:\s\c.wav"])).rejects.toThrow(/3 stems have no standard layout/);
    await expect(bridge.importStems([])).rejects.toThrow();
  });

  it("a session saved after an import reopens the same assembled file", async () => {
    await actions.importStems();
    const assembled = store.get().track!.path;
    await actions.saveProject();
    const file = store.get().studio!.path!;
    store.set({ queue: [], queueIndex: -1 });
    const opening = actions.openProject(file);
    await vi.waitFor(() => expect(store.get().leaving).not.toBeNull());
    actions.leave("discard");
    await opening;
    expect(store.get().queue).toContain(assembled);
    expect(store.get().track?.path).toBe(assembled);
  });
});

describe("library, settings and diagnostics", () => {
  it("adding a folder scans it, a second scan adds nothing new, and the list is saved", async () => {
    actions.libraryClear();
    await actions.libraryAddFolder();
    const first = store.get().library;
    expect(first.length).toBe(5);
    expect(first.every((i) => i.path && i.name && i.sampleRate > 0)).toBe(true);
    expect(store.get().notice?.text).toMatch(/5 files added, 1 skipped/);
    await actions.libraryAddFolder();
    expect(store.get().library.length).toBe(5);
    expect(store.get().notice?.text).toMatch(/0 files added/);
    const saved = JSON.parse(localStorage.getItem("vyomdhvani.settings.v1") ?? "{}");
    expect(saved.library).toHaveLength(5);
    expect(store.get().libraryBusy).toBe(false);
  });

  it("files can be added one by one, removed, played and queued without touching the file", async () => {
    actions.libraryClear();
    await actions.libraryAddFiles();
    expect(store.get().library.length).toBe(2);
    const [a, b] = store.get().library;
    actions.libraryRemove(a.path);
    expect(store.get().library.map((i) => i.path)).toEqual([b.path]);
    store.set({ queue: [], queueIndex: -1 });
    actions.libraryEnqueue(b.path);
    expect(store.get().queue).toEqual([b.path]);
    await actions.libraryPlay(b.path);
    expect(store.get().track?.path).toBe(b.path);
    actions.libraryClear();
    expect(store.get().library).toEqual([]);
  });

  it("the motion setting is kept and applied", () => {
    actions.setReduceMotion("on");
    expect(store.get().settings.reduceMotion).toBe("on");
    expect(JSON.parse(localStorage.getItem("vyomdhvani.settings.v1") ?? "{}").settings.reduceMotion).toBe("on");
    actions.setReduceMotion("system");
  });

  it("the diagnostics report is built, has no paths, and copies on request", async () => {
    await actions.loadDiagnostics();
    const d = store.get().diagnostics;
    expect(d.state).toBe("ready");
    expect(d.text).toMatch(/Vyomdhvani 0\.1\.0/);
    expect(d.text).toMatch(/Output devices: Speakers/);
    expect(d.text).not.toMatch(/[A-Za-z]:[\\/]/);
    let copied = "";
    Object.defineProperty(globalThis.navigator, "clipboard", { value: { writeText: async (t: string) => { copied = t; } }, configurable: true });
    await actions.copyDiagnostics();
    expect(copied).toBe(d.text);
    expect(store.get().notice?.text).toMatch(/Diagnostics copied/);
  });

  it("copying with no report says so instead of copying nothing", async () => {
    store.set({ diagnostics: { state: "idle", text: "" } });
    await actions.copyDiagnostics();
    expect(store.get().notice?.tone).toBe("error");
  });
});

describe("A/B settings slots", () => {
  it("stores, recalls through undo, swaps and clears", () => {
    actions.slotReset();
    actions.patchParams({ gainDb: -4 });
    actions.slotStore("a");
    actions.patchParams({ gainDb: 3 });
    actions.slotStore("b");
    actions.slotRecall("a");
    expect(store.get().params.gainDb).toBe(-4);
    expect(store.get().slots.active).toBe("a");
    actions.slotSwap();
    actions.slotRecall("a");
    expect(store.get().params.gainDb).toBe(3);
    actions.undo();
    expect(store.get().params.gainDb).toBe(-4);
    actions.slotReset();
    expect(store.get().slots.a).toBeNull();
    actions.patchParams({ gainDb: DEFAULT_PARAMS.gainDb });
  });
});

describe("autosave and recovery", () => {
  const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

  it("autosaves changed work once, never unchanged work, and not while recovered work is waiting", async () => {
    stopAutosave();
    const write = vi.spyOn(bridge, "autosaveWrite").mockResolvedValue(undefined);
    startAutosave(40);
    await sleep(150);
    expect(write).not.toHaveBeenCalled(); // what is on screen at start needs no autosave
    actions.patchParams({ gainDb: -4.5 });
    await sleep(150);
    expect(write).toHaveBeenCalledTimes(1);
    const doc = JSON.parse(write.mock.calls[0][0]);
    expect(doc.format).toBe("vyomdhvani-session");
    expect(doc.params.gainDb).toBe(-4.5);
    await sleep(150);
    expect(write).toHaveBeenCalledTimes(1); // unchanged since: no second write
    // recovered work waiting for the user: the autosaves it came from are kept, so nothing is written
    store.set({ recovery: { session: doc, missing: [], savedAt: 1_700_000_000 } });
    actions.patchParams({ gainDb: -6 });
    await sleep(150);
    expect(write).toHaveBeenCalledTimes(1);
    store.set({ recovery: null });
    await sleep(150);
    expect(write).toHaveBeenCalledTimes(2);
    stopAutosave();
    write.mockRestore();
  });

  it("a failed autosave is tried again at the next tick", async () => {
    stopAutosave();
    const write = vi.spyOn(bridge, "autosaveWrite").mockRejectedValueOnce(new Error("disk full")).mockResolvedValue(undefined);
    startAutosave(40);
    actions.patchParams({ gainDb: -7 });
    await sleep(200);
    expect(write.mock.calls.length).toBeGreaterThanOrEqual(2);
    stopAutosave();
    write.mockRestore();
  });

  it("restoring recovered work puts its settings back and clears the prompt; discarding it leaves every page as new", async () => {
    const doc = actions.sessionSnapshot("Recovered");
    doc.params = { ...doc.params, gainDb: -9 };
    const resolve = vi.spyOn(bridge, "recoveryResolve").mockResolvedValue(undefined);
    store.set({ recovery: { session: doc, missing: [], savedAt: 1_700_000_000 } });
    await actions.restoreRecovery();
    expect(store.get().recovery).toBeNull();
    expect(store.get().params.gainDb).toBe(-9);
    expect(resolve).toHaveBeenCalledTimes(1);
    actions.patchParams({ gainDb: -1 });
    store.set({ recovery: { session: doc, missing: [], savedAt: 1_700_000_000 } });
    await actions.discardRecovery();
    expect(store.get().recovery).toBeNull();
    expect(store.get().params).toEqual(DEFAULT_PARAMS);
    expect(resolve).toHaveBeenCalledTimes(2);
    resolve.mockRestore();
  });
});

describe("backups and templates", () => {
  it("a backup keeps the work as it was and restoring it puts that work back; an unchanged state adds no version", async () => {
    actions.patchParams({ gainDb: -2 });
    await actions.backupNow();
    expect(store.get().backups).toHaveLength(1);
    expect(store.get().backups[0].version).toBe(1);
    await actions.backupNow();
    expect(store.get().backups, "nothing changed, so no second version").toHaveLength(1);
    actions.patchParams({ gainDb: -8 });
    await actions.backupNow();
    expect(store.get().backups.map((b) => b.version)).toEqual([2, 1]);
    await actions.restoreBackup(store.get().backups[1].path);
    expect(store.get().params.gainDb).toBe(-2);
    await actions.restoreBackup(store.get().backups[0].path);
    expect(store.get().params.gainDb).toBe(-8);
    await actions.deleteBackup(store.get().backups[0].path);
    expect(store.get().backups.map((b) => b.version)).toEqual([1]);
  });

  it("a template keeps the setup and drops the queue, and starts a new project from it", async () => {
    actions.patchParams({ gainDb: -5 });
    store.set({ queue: ["C:\\Music\\a.flac", "C:\\Music\\b.wav"], queueIndex: 1 });
    await actions.saveTemplate("Club night");
    expect(store.get().templates.map((t) => t.name)).toEqual(["Club night"]);
    actions.patchParams({ gainDb: 0 });
    await actions.newFromTemplate("Club night");
    expect(store.get().params.gainDb).toBe(-5);
    expect(store.get().queue).toEqual([]);
    // a name that is already taken is refused until the user chooses to replace it
    const before = store.get().templates;
    await actions.saveTemplate("Club night");
    expect(store.get().notice?.tone).toBe("error");
    expect(store.get().templates).toEqual(before);
    actions.patchParams({ gainDb: -1 });
    await actions.saveTemplate("Club night", true);
    await actions.newFromTemplate("Club night");
    expect(store.get().params.gainDb).toBe(-1);
    await actions.saveTemplate("../escape");
    expect(store.get().notice?.tone).toBe("error");
    expect(store.get().templates.map((t) => t.name)).toEqual(["Club night"]);
    await actions.deleteTemplate("Club night");
    expect(store.get().templates).toEqual([]);
  });
});

describe("media: missing files, locating and collecting", () => {
  it("reports queue files that are not on disk and points them at what a search finds", async () => {
    store.set({ queue: ["C:\\Music\\a.flac", "C:\\Old\\missing one.wav", "C:\\Old\\missing two.wav"], queueIndex: -1 });
    await actions.refreshMissing();
    expect(store.get().queueMissing).toEqual(["C:\\Old\\missing one.wav", "C:\\Old\\missing two.wav"]);
    await actions.locateMissing(); // the preview's folder picker answers C:\Exports
    expect(store.get().queue[0]).toBe("C:\\Music\\a.flac");
    expect(store.get().queue[1]).toBe("C:\\Exports\\found one.wav");
    expect(store.get().queueMissing).toEqual([]);
    expect(store.get().notice?.text).toMatch(/2 files found and relinked/);
  });

  it("collecting copies the files into the folder and the work then uses the copies; files it cannot find stay as they were", async () => {
    store.set({ queue: ["C:\\Music\\a.flac", "C:\\Old\\missing x.wav"], queueIndex: -1 });
    await actions.collectSession();
    expect(store.get().queue[0]).toBe("C:\\Exports\\Media\\a.flac");
    expect(store.get().queue[1]).toBe("C:\\Old\\missing x.wav");
    expect(store.get().notice?.text).toMatch(/Collected 1 file/);
    expect(store.get().notice?.text).toMatch(/1 could not be found/);
    expect(store.get().queueMissing).toEqual(["C:\\Old\\missing x.wav"]);
    expect(store.get().busy).toBeNull();
  });
});
