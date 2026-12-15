import { describe, expect, it } from "vitest";
import { assessHealth, peakFraction } from "./health";
import type { EngineHealth } from "../services/types";

const base: EngineHealth = {
  blocks: 10_000, blockMeanUs: 150, blockP50Us: 130, blockP99Us: 500, blockMaxUs: 900, deadlineMisses: 0, underruns: 0, underrunFrames: 0,
  graphSwaps: 2, swapsRejected: 0, retireBacklog: 0, eventsDropped: 0, deviceEvents: 0, threads: [],
};

describe("assessHealth", () => {
  it("says nothing is wrong when nothing is", () => {
    expect(assessHealth(base)).toEqual({ level: "ok", headline: "Rendering on time", notes: [] });
  });
  it("is idle before the engine has rendered, or without data", () => {
    expect(assessHealth(null).level).toBe("idle");
    expect(assessHealth({ ...base, blocks: 0 }).level).toBe("idle");
  });
  it("treats a rare late block as a warning and a pattern of them as a fault", () => {
    expect(assessHealth({ ...base, deadlineMisses: 1, blockMaxUs: 14400 }).level).toBe("warn");
    expect(assessHealth({ ...base, deadlineMisses: 1, blockMaxUs: 14400 }).notes[0]).toContain("14.4 ms");
    expect(assessHealth({ ...base, deadlineMisses: 50 }).level).toBe("bad");
  });
  it("reports underruns, refused graph changes and waiting reclamation in plain words", () => {
    const a = assessHealth({ ...base, underruns: 2, underrunFrames: 480, swapsRejected: 1, retireBacklog: 1, eventsDropped: 3 });
    expect(a.level).toBe("warn");
    expect(a.notes.join(" ")).toMatch(/2 underruns.*480 frames/);
    expect(a.notes.join(" ")).toMatch(/refused/);
    expect(a.notes.join(" ")).toMatch(/Nothing was dropped/);
    expect(a.notes.join(" ")).toMatch(/Totals above are still exact/);
    expect(assessHealth({ ...base, underruns: 11 }).level).toBe("bad");
  });
});

describe("peakFraction", () => {
  it("maps -60 dBFS to empty and 0 dBFS to full, and clamps", () => {
    expect(peakFraction(-120)).toBe(0);
    expect(peakFraction(-60)).toBe(0);
    expect(peakFraction(-30)).toBeCloseTo(0.5);
    expect(peakFraction(0)).toBe(1);
    expect(peakFraction(6)).toBe(1);
    expect(peakFraction(NaN)).toBe(0);
  });
});
