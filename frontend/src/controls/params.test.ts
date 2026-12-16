import { describe, expect, it } from "vitest";
import { DEFAULT_FX } from "../lib/fxDefaults";
import { formatParam, param, PARAMS, validate } from "./params";
import { fxRs, source } from "./testSources";

const all = Object.values(PARAMS);
const rust = fxRs;

/** The two numbers of the first `.clamp(lo, hi)` that follows `anchor` in the Rust source. */
function rustClamp(anchor: string): [number, number] {
  const at = rust.indexOf(anchor);
  expect(at, `${anchor} not found in fx.rs`).toBeGreaterThanOrEqual(0);
  const m = /\.clamp\((-?[\d.]+),\s*(-?[\d.]+)\)/.exec(rust.slice(at, at + 160));
  expect(m, anchor).not.toBeNull();
  return [parseFloat(m![1]), parseFloat(m![2])];
}

describe("parameter registry", () => {
  it("every parameter is well formed", () => {
    expect(all.length).toBeGreaterThan(40);
    for (const p of all) {
      expect(p.id, p.id).toMatch(/^[a-z]+(\.[A-Za-z]+)+$/);
      expect(PARAMS[p.id]).toBe(p);
      expect(p.min, p.id).toBeLessThan(p.max);
      expect(p.default, p.id).toBeGreaterThanOrEqual(p.min);
      expect(p.default, p.id).toBeLessThanOrEqual(p.max);
      expect(p.step, p.id).toBeGreaterThan(0);
      expect(Number.isInteger(p.decimals) && p.decimals >= 0 && p.decimals <= 3, p.id).toBe(true);
      expect(p.label.length, p.id).toBeGreaterThan(0);
      if (p.taper === "log") expect(p.min, `${p.id} log scale needs a positive minimum`).toBeGreaterThan(0);
    }
  });

  it("covers every numeric effects-rack setting, with the default the engine is checked against", () => {
    for (const [section, values] of Object.entries(DEFAULT_FX)) {
      if (section === "order") continue;
      for (const [key, v] of Object.entries(values as Record<string, unknown>)) {
        if (typeof v !== "number") continue;
        const p = PARAMS[`fx.${section}.${key}`];
        expect(p, `fx.${section}.${key} is missing from the registry`).toBeDefined();
        expect(p.default, p.id).toBe(v);
      }
    }
  });

  it("keeps the UI range inside what the engine accepts", () => {
    const withEngine = all.filter((p) => p.engine);
    expect(withEngine.length).toBeGreaterThan(15);
    for (const p of withEngine) {
      expect(p.min, p.id).toBeGreaterThanOrEqual(p.engine![0]);
      expect(p.max, p.id).toBeLessThanOrEqual(p.engine![1]);
    }
  });

  it("states the same engine bounds as the clamps in the Rust effects code", () => {
    expect(PARAMS["fx.modulation.rateHz"].engine).toEqual(rustClamp("lfo_inc = (s.rate_hz"));
    expect(PARAMS["fx.modulation.depth"].engine).toEqual(rustClamp("self.depth = (s.depth"));
    expect(PARAMS["fx.modulation.feedback"].engine).toEqual(rustClamp("self.feedback = (s.feedback as f64).clamp(-0.9"));
    expect(PARAMS["fx.delay.feedback"].engine).toEqual(rustClamp("self.feedback = (s.feedback as f64).clamp(0.0, 0.95"));
    expect(PARAMS["fx.reverb.decaySecs"].engine).toEqual(rustClamp("let rt60 = (s.decay_secs"));
    expect(PARAMS["fx.reverb.damping"].engine).toEqual(rustClamp("self.damp = 0.4 * (s.damping"));
    expect(PARAMS["fx.reverb.predelayMs"].engine).toEqual(rustClamp("self.predelay = (s.predelay_ms"));
    expect(PARAMS["fx.sat.driveDb"].engine).toEqual(rustClamp("(s.sat.drive_db"));
    expect(PARAMS["fx.width.midDb"].engine).toEqual(rustClamp("(s.width.mid_db"));
    expect(PARAMS["fx.width.sideDb"].engine).toEqual(rustClamp("(s.width.side_db"));
    expect(PARAMS["fx.width.width"].engine).toEqual(rustClamp("(s.width.width"));
  });

  it("states how the engine applies each change", () => {
    expect(param("mode.layout").apply).toBe("rebuild");
    expect(param("mode.objectsTarget").apply).toBe("rebuild");
    for (const p of all.filter((p) => /^(fx|params|eq|object)\./.test(p.id))) expect(p.apply, p.id).toBe("live");
    for (const id of ["fx.comp.thresholdDb", "fx.filters.hpHz", "fx.reverb.mix", "params.gainDb"]) expect(param(id).smoothed, id).toBe(true);
  });
});

describe("validation and formatting", () => {
  it("clamps, and replaces a non-number with the default", () => {
    const p = param("fx.comp.thresholdDb");
    expect(validate(p, -999)).toBe(-60);
    expect(validate(p, 5)).toBe(0);
    expect(validate(p, NaN)).toBe(p.default);
    expect(validate(p, Infinity)).toBe(p.default);
  });

  it("shows engineering units at sensible precision", () => {
    expect(formatParam(param("fx.comp.thresholdDb"), -18)).toBe("-18.0 dB");
    expect(formatParam(param("params.gainDb"), 3)).toBe("+3.0 dB");
    expect(formatParam(param("fx.comp.ratio"), 3)).toBe("3.0 : 1");
    expect(formatParam(param("fx.comp.attackMs"), 10)).toBe("10 ms");
    expect(formatParam(param("fx.comp.attackMs"), 2.5)).toBe("2.5 ms");
    expect(formatParam(param("fx.filters.lpHz"), 16000)).toBe("16.00 kHz");
    expect(formatParam(param("fx.filters.hpHz"), 80)).toBe("80 Hz");
    expect(formatParam(param("fx.reverb.mix"), 0.2)).toBe("20 %");
    expect(formatParam(param("fx.reverb.decaySecs"), 1.8)).toBe("1.80 s");
    expect(formatParam(param("object.azimuth"), 30)).toBe("+30°");
    expect(formatParam(param("object.azimuth"), -30)).toBe("-30°");
  });

  it("every screen takes its controls from the registry, not from numbers typed beside them", () => {
    for (const f of ["pages/Dsp.tsx", "pages/Equalizer.tsx", "pages/SpatialLab.tsx", "components/ObjectsEditor.tsx", "components/Transport.tsx"]) {
      const src = source(`../${f}`);
      expect(src, f).not.toMatch(/<(Knob|Fader|Slider)\b/);
    }
  });
});
