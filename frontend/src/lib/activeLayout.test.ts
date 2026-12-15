import { describe, expect, it } from "vitest";
import { DEFAULT_MODES, activeCustomLayout } from "./store";

describe("which custom speaker array is in effect", () => {
  const layout = { name: "x" };
  it("is the array when it is switched on and the mode is not objects", () => {
    for (const k of ["bypass", "orbit", "upmix", "binauralOrbit", "virtualSurround"] as const) {
      expect(activeCustomLayout({ layoutActive: true, layout, mode: DEFAULT_MODES[k] })).toBe(layout);
    }
  });
  it("is none in objects mode, so export cannot use an array that playback ignores", () => {
    expect(activeCustomLayout({ layoutActive: true, layout, mode: DEFAULT_MODES.objects })).toBeNull();
  });
  it("is none when switched off or when there is no array", () => {
    expect(activeCustomLayout({ layoutActive: false, layout, mode: DEFAULT_MODES.upmix })).toBeNull();
    expect(activeCustomLayout({ layoutActive: true, layout: null, mode: DEFAULT_MODES.upmix })).toBeNull();
  });
});
