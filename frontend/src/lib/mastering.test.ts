import { describe, expect, it } from "vitest";
import { formatDiagnostics, scrubPaths } from "./diagnostics";
import { DEFAULT_TARGET, findings, fixFor, gainToTarget, overall, TARGETS } from "./mastering";
import type { Analysis } from "../services/types";

const target = (id = DEFAULT_TARGET) => TARGETS.find((t) => t.id === id)!;

const base = (over: Partial<Analysis> = {}): Analysis => ({
  checks: { crestFactorDb: [10, 10], dcOffset: [0, 0], silence: [], leadingSilenceSecs: 0, trailingSilenceSecs: 0, balanceDb: 0, clippedSamples: 0 },
  loudnessSeries: [], frames: 48000 * 180, durationSecs: 180, nonFinite: 0, lrCorrelation: 0.8,
  channels: [], loudness: { integratedLufs: -14, rangeLu: 6, momentaryMaxLufs: -10, shortTermMaxLufs: -12, truePeakDbtp: -2 },
  ...over,
});
const get = (list: ReturnType<typeof findings>, id: string) => list.find((f) => f.id === id)!;

describe("mastering findings", () => {
  it("a clean programme on target has no warnings", () => {
    const f = findings(base(), target());
    expect(overall(f)).toBe("ok");
    expect(get(f, "loudness").status).toBe("ok");
    expect(get(f, "truepeak").status).toBe("ok");
  });

  it("loudness is judged against the chosen target and says which way it is off", () => {
    const loud = findings(base({ loudness: { ...base().loudness, integratedLufs: -9 } }), target());
    expect(get(loud, "loudness").status).toBe("bad");
    expect(get(loud, "loudness").note).toMatch(/louder/);
    const quiet = findings(base({ loudness: { ...base().loudness, integratedLufs: -17 } }), target());
    expect(get(quiet, "loudness").status).toBe("warn");
    expect(get(quiet, "loudness").note).toMatch(/quieter/);
    // the same programme is on target for another service
    expect(get(findings(base({ loudness: { ...base().loudness, integratedLufs: -23 } }), target("ebu")), "loudness").status).toBe("ok");
  });

  it("true peak: over full scale is bad, above the ceiling is a warning", () => {
    const ceil = target().truePeakDbtp;
    expect(get(findings(base({ loudness: { ...base().loudness, truePeakDbtp: 0.4 } }), target()), "truepeak").status).toBe("bad");
    expect(get(findings(base({ loudness: { ...base().loudness, truePeakDbtp: ceil + 0.5 } }), target()), "truepeak").status).toBe("warn");
    expect(get(findings(base({ loudness: { ...base().loudness, truePeakDbtp: -3 } }), target("atsc")), "truepeak").status).toBe("ok");
    expect(get(findings(base({ loudness: { ...base().loudness, truePeakDbtp: -1 } }), target("atsc")), "truepeak").status).toBe("warn");
  });

  it("clipping, DC, balance, correlation and silence each raise their own finding", () => {
    const bad = findings(
      base({ lrCorrelation: -0.4, checks: { crestFactorDb: [4, 5], dcOffset: [0.02, 0], silence: [{ startSecs: 0, endSecs: 3 }, { startSecs: 60, endSecs: 61 }], leadingSilenceSecs: 3, trailingSilenceSecs: 0, balanceDb: -4, clippedSamples: 120 } }),
      target(),
    );
    expect(get(bad, "clipping").status).toBe("bad");
    expect(get(bad, "dc").status).toBe("bad");
    expect(get(bad, "balance").status).toBe("bad");
    expect(get(bad, "balance").note).toMatch(/right channel is louder/);
    expect(get(bad, "correlation").status).toBe("bad");
    expect(get(bad, "crest").status).toBe("warn");
    expect(get(bad, "silence").status).toBe("warn");
    expect(get(bad, "gaps").value).toBe("1");
    expect(overall(bad)).toBe("bad");
  });

  it("a programme too quiet to measure is reported, not guessed", () => {
    const f = findings(base({ loudness: { ...base().loudness, integratedLufs: null, rangeLu: null } }), target());
    expect(get(f, "loudness").status).toBe("info");
    expect(f.some((x) => x.id === "lra")).toBe(false);
    expect(gainToTarget(base({ loudness: { ...base().loudness, integratedLufs: null } }), target())).toBeNull();
  });

  it("the gain to reach a target is the difference in loudness", () => {
    expect(gainToTarget(base(), target("ebu"))).toBeCloseTo(-9, 9);
    expect(gainToTarget(base({ loudness: { ...base().loudness, integratedLufs: -20 } }), target())).toBeCloseTo(6, 9);
    expect(new Set(TARGETS.map((t) => t.id)).size).toBe(TARGETS.length);
  });
});

describe("diagnostics text", () => {
  it("removes paths wherever they appear", () => {
    expect(scrubPaths(String.raw`opened C:\Users\Alice\Music\Secret.flac and \\server\share\x.wav ok`)).toBe("opened <path> and <path> ok");
    expect(scrubPaths("no paths: 48000 Hz")).toBe("no paths: 48000 Hz");
  });

  it("formats every field and scrubs again", () => {
    const text = formatDiagnostics({
      appVersion: "0.1.0", os: "Windows 11", arch: "x86_64", cpuThreads: 16, devices: ["Speakers"],
      engine: { state: "playing", underruns: 0, bufferedMs: 490, latencyFrames: 215, stream: String.raw`Speakers | C:\Users\Bob\a.wav`, error: null },
      logLines: [String.raw`loaded D:\Private\song.mp3 fine`],
    });
    expect(text).toContain("Vyomdhvani 0.1.0");
    expect(text).toContain("Engine: playing, underruns 0, buffer 490 ms, latency 215 frames, Speakers | <path>");
    expect(text).not.toMatch(/Bob|Private|song\.mp3/);
    expect(formatDiagnostics({ appVersion: "0.1.0", os: "W", arch: "x", cpuThreads: 1, devices: [], engine: null, logLines: [] })).toMatch(/Output devices: none[\s\S]*no track loaded/);
  });
});

describe("one-press fixes", () => {
  const params = { gainDb: 0, limiterEnabled: true, limiterCeilingDb: -1 };
  const fix = (a: Analysis, id: string, t = target(), p = params) => fixFor(get(findings(a, t), id), a, t, p);

  it("sets the gain that brings the source to the target, and notes when it is already set", () => {
    const loud = base({ loudness: { ...base().loudness, integratedLufs: -11.8 } });
    const f = fix(loud, "loudness")!;
    expect(f.label).toBe("Set gain to −2.2 dB");
    expect(f.patch.gainDb).toBe(-2.2);
    expect(f.applied).toBe(false);
    expect(fix(loud, "loudness", target(), { ...params, gainDb: -2.2 })!.applied).toBe(true);
    // a programme on target has nothing to fix, and one too quiet to measure has no gain to give
    expect(fix(base(), "loudness")).toBeNull();
  });

  it("keeps the gain inside what the control can do", () => {
    const f = fix(base({ loudness: { ...base().loudness, integratedLufs: -60 } }), "loudness")!;
    expect(f.patch.gainDb).toBe(24);
  });

  it("puts the limiter ceiling at the target's when the true peak is over it", () => {
    const hot = base({ loudness: { ...base().loudness, truePeakDbtp: -0.2 } });
    const f = fix(hot, "truepeak", target("atsc"), { ...params, limiterEnabled: false })!;
    expect(f.patch).toEqual({ limiterEnabled: true, limiterCeilingDb: -2 });
    expect(f.applied).toBe(false);
    expect(fix(hot, "truepeak", target("atsc"), { ...params, limiterCeilingDb: -2 })!.applied).toBe(true);
  });

  it("offers nothing for findings that are not about level", () => {
    const clipped = base({ checks: { ...base().checks, clippedSamples: 50 } });
    expect(fix(clipped, "clipping")).toBeNull();
  });
});
