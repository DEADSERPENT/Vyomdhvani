import { describe, expect, it } from "vitest";
import { exportLayout, processingStages } from "./processing";
import { DEFAULT_MODES, DEFAULT_PARAMS, RENDER_PRESETS } from "./store";
import { applyStrip, FACTORY_STRIPS } from "./stripPresets";
import { defaultStrip, type StudioDoc, type StudioOp } from "./studio";
import { studioMock } from "../services/studioMock";
import type { Mode } from "../services/types";

/** The host's limits (crates/session-model/src/strip.rs): a preset outside them would be refused. */
const LIMITS: Record<string, [number, number]> = {
  "gate.thresholdDb": [-90, 0], "gate.rangeDb": [-90, 0], "gate.attackMs": [0.05, 100], "gate.holdMs": [0, 2000], "gate.releaseMs": [5, 4000], "eq.lowCutHz": [20, 1000],
  "comp.thresholdDb": [-60, 0], "comp.ratio": [1, 20], "comp.attackMs": [0.1, 200], "comp.releaseMs": [5, 4000], "comp.kneeDb": [0, 24], "comp.makeupDb": [-24, 24], "limiter.ceilingDb": [-24, 0],
};

describe("channel presets", () => {
  it("the ones that come with the application are whole, in range and all different", () => {
    const keys = JSON.stringify(Object.keys(defaultStrip()));
    for (const p of FACTORY_STRIPS) {
      expect(JSON.stringify(Object.keys(p.strip))).toBe(keys);
      const flat = p.strip as unknown as Record<string, Record<string, number>>;
      for (const [k, [lo, hi]] of Object.entries(LIMITS)) { const [a, b] = k.split("."); expect(flat[a][b], `${p.name} ${k}`).toBeGreaterThanOrEqual(lo); expect(flat[a][b], `${p.name} ${k}`).toBeLessThanOrEqual(hi); }
      expect(p.strip.eq.bands).toHaveLength(4);
      for (const b of p.strip.eq.bands) { expect(b.freq).toBeGreaterThanOrEqual(20); expect(b.freq).toBeLessThanOrEqual(20_000); expect(Math.abs(b.gainDb)).toBeLessThanOrEqual(24); }
    }
    expect(new Set(FACTORY_STRIPS.map((p) => JSON.stringify(p.strip))).size).toBe(FACTORY_STRIPS.length);
    expect(new Set(FACTORY_STRIPS.map((p) => p.name)).size).toBe(FACTORY_STRIPS.length);
  });

  it("the channel keeps its own keys, and the preset is not changed by later edits", () => {
    const now = defaultStrip();
    now.comp.key = "t-1";
    const p = FACTORY_STRIPS[0], before = JSON.stringify(p.strip);
    const s = applyStrip(now, p.strip);
    expect(s.comp.key).toBe("t-1");
    expect(s.comp.ratio).toBe(p.strip.comp.ratio);
    s.eq.bands[0].gainDb = 9;
    expect(JSON.stringify(p.strip)).toBe(before);
  });
});

describe("mixer scenes in the preview host", () => {
  const go = (op: StudioOp) => studioMock("studio_do", { op }) as StudioDoc;
  it("keep the mixer, bring it back in one step, and leave newer tracks alone", () => {
    studioMock("studio_new", {});
    let d = go({ op: "addTrack" });
    const a = d.tracks[0].id;
    go({ op: "setTrack", id: a, gainDb: -6 });
    d = go({ op: "sceneSave" });
    expect(d.scenes).toMatchObject([{ name: "Scene 1", current: true }]);
    go({ op: "setTrack", id: a, gainDb: -12 });
    d = go({ op: "addTrack" });
    const b = d.tracks.find((t) => t.kind === "audio" && t.id !== a)!.id;
    d = go({ op: "setTrack", id: b, gainDb: 3 });
    expect(d.scenes[0].current).toBe(false);
    const steps = d.history.length, at = (x: StudioDoc, id: string) => x.tracks.find((t) => t.id === id)!.gainDb;
    d = go({ op: "sceneRecall", id: d.scenes[0].id });
    expect([at(d, a), at(d, b), d.history.length, d.scenes[0].current]).toEqual([-6, 3, steps + 1, true]);
    expect(go({ op: "sceneRecall", id: d.scenes[0].id }).history.length).toBe(steps + 1);
    d = studioMock("studio_undo", {}) as StudioDoc;
    expect(at(d, a)).toBe(-12);
    expect(go({ op: "sceneRemove", id: d.scenes[0].id }).scenes).toEqual([]);
  });
});

describe("other speaker layouts", () => {
  it("a stereo render of a surround file is stereo and says so", () => {
    const mode = { ...DEFAULT_MODES.upmix, layout: RENDER_PRESETS.stereo.kind } as unknown as Mode;
    expect(exportLayout(mode, 6)).toBe("stereo");
    expect(processingStages(DEFAULT_PARAMS, mode).find((s) => s.id === "spatial")!.detail).toBe("Speaker layout: stereo");
  });
});
