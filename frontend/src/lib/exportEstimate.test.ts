import { describe, expect, it } from "vitest";
import { estimateMb } from "../pages/Export";
import { matchingVenue } from "./venues";
import { cloneFx } from "./fxDefaults";
import { DEFAULT_PARAMS } from "./store";
import type { Venue } from "../services/types";

describe("export size estimate", () => {
  it("counts the channels of a custom array, not two", () => {
    const stereo = estimateMb("pcm24", 48000, "stereo", 60);
    expect(estimateMb("pcm24", 48000, "24-channel array", 60)).toBeCloseTo(stereo * 12, 6);
    expect(estimateMb("pcm24", 48000, "5.1", 60)).toBeCloseTo(stereo * 3, 6);
    expect(estimateMb("pcm24", 48000, "7.1", 60)).toBeCloseTo(stereo * 4, 6);
    expect(estimateMb("pcm24", 48000, "mono", 60)).toBeCloseTo(stereo / 2, 6);
  });
  it("scales with bit depth", () => {
    expect(estimateMb("float32", 48000, "stereo", 10) / estimateMb("pcm16", 48000, "stereo", 10)).toBeCloseTo(2, 6);
  });
});

describe("venues that set an output gain", () => {
  const venue: Venue = { name: "V", description: "", measuredRt60Secs: 1, eq: [0, 0, 0, 0, 0, 0, 0], fx: cloneFx(), gainDb: 2, bestOn: "" };
  it("is recognised only while that gain is in place", () => {
    const withGain = { ...DEFAULT_PARAMS, eq: DEFAULT_PARAMS.eq.map((b) => ({ ...b })), fx: cloneFx(), gainDb: 2 };
    expect(matchingVenue([venue], withGain)?.name).toBe("V");
    expect(matchingVenue([venue], { ...withGain, gainDb: 0 })).toBeNull();
  });
});
