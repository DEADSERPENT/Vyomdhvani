import { describe, expect, it } from "vitest";
import { exportLayout, processingStages } from "./processing";
import { DEFAULT_MODES, DEFAULT_PARAMS } from "./store";
import { cloneFx } from "./fxDefaults";

const params = () => ({ ...DEFAULT_PARAMS, eq: DEFAULT_PARAMS.eq.map((b) => ({ ...b })), fx: cloneFx(DEFAULT_PARAMS.fx) });

describe("processingStages", () => {
  it("lists the whole graph in engine order, so nothing the export applies is hidden", () => {
    const ids = processingStages(params(), DEFAULT_MODES.bypass).map((s) => s.id);
    expect(ids).toEqual(["eq", "filters", "comp", "sat", "width", "crossfeed", "mod", "delay", "reverb", "spatial", "bass", "gain", "limiter"]);
  });

  it("marks only what changes the signal as active", () => {
    const p = params();
    const stages = processingStages(p, DEFAULT_MODES.bypass);
    expect(stages.filter((s) => s.active).map((s) => s.id)).toEqual(["limiter"]);

    p.fx.comp.enabled = true;
    p.fx.reverb.enabled = true;
    p.eq[2].gainDb = 3;
    p.gainDb = 2.5;
    const active = processingStages(p, DEFAULT_MODES.upmix).filter((s) => s.active).map((s) => s.id);
    expect(active).toEqual(["eq", "comp", "reverb", "spatial", "gain", "limiter"]);
  });

  it("describes each active effect with its settings", () => {
    const p = params();
    p.fx.delay.enabled = true;
    p.fx.delay.timeMs = 420;
    p.fx.filters.hpEnabled = true;
    const by = Object.fromEntries(processingStages(p, DEFAULT_MODES.bypass).map((s) => [s.id, s.detail]));
    expect(by.delay).toContain("420 ms");
    expect(by.filters).toContain("high-pass");
    expect(by.limiter).toContain("dBTP");
  });
});

describe("exportLayout", () => {
  it("follows the mode, including 7.1 (it was once hard-coded to 5.1)", () => {
    expect(exportLayout({ ...DEFAULT_MODES.upmix, kind: "upmix", layout: "7.1" } as never, 2)).toBe("7.1");
    expect(exportLayout({ ...DEFAULT_MODES.upmix, kind: "upmix", layout: "5.1" } as never, 2)).toBe("5.1");
    expect(exportLayout(DEFAULT_MODES.binauralOrbit, 2)).toBe("stereo");
    expect(exportLayout(DEFAULT_MODES.bypass, 6)).toBe("5.1");
    expect(exportLayout(DEFAULT_MODES.bypass, 2)).toBe("stereo");
  });
});
