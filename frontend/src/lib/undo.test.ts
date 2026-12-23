// Parameter-edit undo and redo through the real store and the simulated engine.

import { beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { actions, DEFAULT_PARAMS, store } from "./store";
import { bridge } from "../services/audioBridge";

const waitFor = async (cond: () => boolean, ms = 6000) => {
  const start = Date.now();
  while (!cond()) {
    if (Date.now() - start > ms) throw new Error("timed out waiting for condition");
    await new Promise((r) => setTimeout(r, 15));
  }
};

let clock = 1_000_000;
beforeAll(async () => {
  await actions.init();
  await actions.openTrack("C:\\Music\\Take One.flac", false);
  await waitFor(() => store.get().track?.name === "Take One.flac");
});

beforeEach(async () => {
  clock += 60_000; // every test starts well apart from the last, so nothing merges across tests
  vi.spyOn(performance, "now").mockImplementation(() => clock);
  actions.setModeKind("bypass");
  await waitFor(() => store.get().busy === null);
  actions.patchParams({ gainDb: 0, fx: DEFAULT_PARAMS.fx, eq: DEFAULT_PARAMS.eq });
  actions.clearHistory();
});

const tick = (ms: number) => { clock += ms; };

describe("undo and redo of parameter edits", () => {
  it("restores exact values and can redo them", () => {
    actions.patchParams({ gainDb: 3 });
    tick(2000);
    actions.patchFx("comp", { thresholdDb: -30 });
    expect(store.get().undoDepth).toBe(2);
    expect(actions.undo()).toBe(true);
    expect(store.get().params.fx.comp.thresholdDb).toBe(-18);
    expect(store.get().params.gainDb).toBe(3);
    expect(actions.undo()).toBe(true);
    expect(store.get().params.gainDb).toBe(0);
    expect(actions.undo()).toBe(false);
    expect(store.get().redoDepth).toBe(2);
    expect(actions.redo()).toBe(true);
    expect(actions.redo()).toBe(true);
    expect(store.get().params.gainDb).toBe(3);
    expect(store.get().params.fx.comp.thresholdDb).toBe(-30);
    expect(actions.redo()).toBe(false);
  });

  it("a continuous drag is one step", () => {
    actions.gesture(true);
    for (let v = 1; v <= 40; v++) { actions.patchParams({ gainDb: v / 4 }); tick(90); } // ~3.6 s of dragging
    actions.gesture(false);
    expect(store.get().undoDepth).toBe(1);
    actions.undo();
    expect(store.get().params.gainDb).toBe(0);
  });

  it("quick edits of one parameter merge, a pause or another parameter starts a new step", () => {
    actions.patchParams({ gainDb: 1 }); tick(100);
    actions.patchParams({ gainDb: 2 }); tick(100);
    actions.patchParams({ gainDb: 3 });
    expect(store.get().undoDepth).toBe(1);
    tick(5000);
    actions.patchParams({ gainDb: 4 });
    expect(store.get().undoDepth).toBe(2);
    actions.patchParams({ limiterCeilingDb: -3 });
    expect(store.get().undoDepth).toBe(3);
  });

  it("an edit after an undo discards the redo branch", () => {
    actions.patchParams({ gainDb: 3 }); tick(3000);
    actions.undo();
    expect(store.get().redoDepth).toBe(1);
    actions.patchParams({ gainDb: 5 });
    expect(store.get().redoDepth).toBe(0);
    expect(actions.redo()).toBe(false);
  });

  it("undoes a bypass switch, an EQ band edit and an effect-order change", () => {
    actions.setFxStageEnabled("comp", true); tick(2000);
    actions.patchBand(2, { gainDb: 6 }); tick(2000);
    actions.moveFxStage(0, 1);
    const order = [...store.get().params.fx.order];
    actions.undo();
    expect(store.get().params.fx.order).not.toEqual(order);
    actions.undo();
    expect(store.get().params.eq[2].gainDb).toBe(0);
    actions.undo();
    expect(store.get().params.fx.comp.enabled).toBe(false);
  });

  it("does not record telemetry: engine status updates leave the history alone", async () => {
    await actions.openTrack("C:\\Music\\Take One.flac", true);
    await waitFor(() => store.get().status?.state === "playing");
    actions.clearHistory();
    await new Promise((r) => setTimeout(r, 300)); // status arrives about 30 times a second
    expect(store.get().undoDepth).toBe(0);
    await actions.togglePlay();
  });

  it("sends the restored parameters to the engine", async () => {
    const set = vi.spyOn(bridge, "setParams");
    actions.patchParams({ gainDb: 6 });
    tick(3000);
    actions.undo();
    await waitFor(() => set.mock.calls.some((c) => c[0].gainDb === 0));
    expect(set.mock.calls.at(-1)![0].gainDb).toBe(0);
    set.mockRestore();
  });

  it("leaves A/B comparison before undoing, so the original is never edited by mistake", async () => {
    actions.patchParams({ gainDb: 2 }); tick(3000);
    await actions.toggleAb(true);
    await waitFor(() => store.get().ab !== null || store.get().busy === null);
    actions.undo();
    expect(store.get().ab).toBeNull();
    expect(store.get().params.gainDb).toBe(0);
  });
});

describe("spatial mode history and graph rebuilds", () => {
  it("undoes a same-kind tweak without touching the output layout", async () => {
    actions.setModeKind("upmix");
    await waitFor(() => store.get().track?.outputLayout === "5.1");
    actions.clearHistory();
    const setMode = vi.spyOn(bridge, "setMode");
    actions.patchMode({ surroundLevel: 0.9 });
    tick(3000);
    actions.undo();
    await waitFor(() => setMode.mock.calls.length >= 1);
    expect((store.get().mode as { surroundLevel: number }).surroundLevel).toBe(0.45);
    expect(store.get().track?.outputLayout).toBe("5.1");
    expect(store.get().busy).toBeNull();
    setMode.mockRestore();
  });

  it("undoes a change of mode through the rebuild path and shows the busy state while it runs", async () => {
    actions.setModeKind("upmix");
    await waitFor(() => store.get().track?.outputLayout === "5.1");
    expect(store.get().undoDepth).toBeGreaterThan(0);
    actions.undo();
    expect(store.get().mode.kind).toBe("bypass");
    await waitFor(() => store.get().track?.outputLayout === "stereo");
    await waitFor(() => store.get().busy === null);
    actions.redo();
    expect(store.get().mode.kind).toBe("upmix");
    await waitFor(() => store.get().track?.outputLayout === "5.1");
    await waitFor(() => store.get().busy === null);
  });

  it("keeps the remembered per-mode settings in step with an undo", async () => {
    actions.setModeKind("upmix");
    await waitFor(() => store.get().mode.kind === "upmix" && store.get().busy === null);
    actions.clearHistory();
    actions.patchMode({ centreLevel: 0.9 }); tick(3000);
    actions.undo();
    expect((store.get().modeMemory.upmix as { centreLevel: number }).centreLevel).toBe(0.6);
  });
});
