import { describe, expect, it } from "vitest";
import { DEFAULT_BANDS } from "./store";
import { applyPreset, EQ_PRESETS, matchingPreset } from "./eqPresets";

describe("EQ presets", () => {
  it("has ten presets with unique names, one gain per band, all within the engine's ±24 dB limit", () => {
    expect(EQ_PRESETS.length).toBe(10);
    expect(new Set(EQ_PRESETS.map((p) => p.name)).size).toBe(10);
    for (const p of EQ_PRESETS) {
      expect(p.gains.length).toBe(DEFAULT_BANDS.length);
      expect(p.gains.every((g) => Math.abs(g) <= 12)).toBe(true);
    }
  });

  it("applies gains without touching band type, frequency or Q, and is recognised afterwards", () => {
    for (const p of EQ_PRESETS) {
      const bands = applyPreset(DEFAULT_BANDS, p);
      bands.forEach((b, i) => expect([b.kind, b.freq, b.q]).toEqual([DEFAULT_BANDS[i].kind, DEFAULT_BANDS[i].freq, DEFAULT_BANDS[i].q]));
      expect(matchingPreset(bands)?.name).toBe(p.name);
    }
    expect(matchingPreset(DEFAULT_BANDS)).toBeNull();
  });
});
