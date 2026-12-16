import { describe, expect, it } from "vitest";
import { describeLevels } from "./levels";
import { DEFAULT_PARAMS } from "./store";
import type { Status } from "../services/types";

const status = (o: Partial<Status>): Status =>
  ({ state: "playing", peaksDb: [-6, -8], inputPeakDb: -9, gainReductionDb: 0, compressorReductionDb: 0, rmsDb: [-15, -17], clippedSamples: 0, ...o }) as Status;

describe("describeLevels", () => {
  it("reports input, output and headroom to the limiter ceiling", () => {
    const l = describeLevels(status({}), DEFAULT_PARAMS);
    expect(l.state).toBe("ok");
    expect(l.inputDb).toBe(-9);
    expect(l.outputDb).toBe(-6);
    expect(l.headroomDb).toBeCloseTo(5); // ceiling -1 dB, peak -6 dB
    expect(l.message).toMatch(/headroom to the limiter ceiling/);
  });

  it("says when the limiter is working, so it is not just a protective switch", () => {
    const l = describeLevels(status({ gainReductionDb: 3.2, peaksDb: [-1.1, -1.2] }), DEFAULT_PARAMS);
    expect(l.state).toBe("limiting");
    expect(l.message).toBe("Limiter is reducing gain by 3.2 dB");
  });

  it("raises a clip warning with the limiter off and measures headroom to full scale", () => {
    const params = { ...DEFAULT_PARAMS, limiterEnabled: false };
    const l = describeLevels(status({ clippedSamples: 40, peaksDb: [0, -3] }), params);
    expect(l.state).toBe("clip");
    expect(l.message).toMatch(/limiter is off/);
    expect(l.headroomDb).toBe(0);
  });

  it("is idle when nothing is playing", () => {
    expect(describeLevels(null, DEFAULT_PARAMS).state).toBe("idle");
    expect(describeLevels(status({ state: "stopped" }), DEFAULT_PARAMS).state).toBe("idle");
  });
});
