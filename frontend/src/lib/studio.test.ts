import { describe, expect, it } from "vitest";
import { barFrames, barTicks, beatFrames, fmtBars, fmtClock, fmtSpan, laneValue, nextClip, overviewBucket, peakRange, silentTake, snapFrame, timeTicks, type StudioDoc } from "./studio";

const doc = (over: Partial<StudioDoc> = {}): StudioDoc => ({
  name: "T", sampleRate: 48_000, tracks: [], groups: [], scenes: [], media: [], tempo: [{ frame: 0, bpm: 120, numerator: 4, denominator: 4 }], markers: [], playlists: [], notes: "", automation: [], loopRange: null, end: 0,
  canUndo: false, canRedo: false, dirty: false, history: [], path: null, missing: [], ...over,
});

describe("the grid", () => {
  it("measures beats and bars from the tempo and the time signature", () => {
    expect(beatFrames(doc())).toBe(24_000);
    expect(barFrames(doc())).toBe(96_000);
    // 6/8 at 96 bpm: an eighth-note beat is half a quarter, six of them make the bar
    const six = doc({ tempo: [{ frame: 0, bpm: 96, numerator: 6, denominator: 8 }] });
    expect(beatFrames(six)).toBeCloseTo(48_000 * 60 / 96 / 2, 6);
    expect(barFrames(six)).toBeCloseTo(beatFrames(six) * 6, 6);
  });

  it("snaps to the nearest line and leaves a position that is on one", () => {
    expect(snapFrame(doc(), 25_000, "beat")).toBe(24_000);
    expect(snapFrame(doc(), 37_000, "beat")).toBe(48_000);
    expect(snapFrame(doc(), 50_000, "bar")).toBe(96_000);
    expect(snapFrame(doc(), 13_000, "half")).toBe(12_000);
    expect(snapFrame(doc(), 48_001, "second")).toBe(48_000);
    expect(snapFrame(doc(), 777, "off")).toBe(777);
    expect(snapFrame(doc(), 24_000, "beat")).toBe(24_000);
    expect(snapFrame(doc(), -50, "beat")).toBe(0);
  });

  it("shows bars, beats and the clock the way the readouts do", () => {
    expect(fmtBars(doc(), 0)).toBe("1.1.000");
    expect(fmtBars(doc(), 96_000)).toBe("2.1.000");
    expect(fmtBars(doc(), 96_000 + 24_000 * 2 + 12_000)).toBe("2.3.500");
    expect(fmtClock(0, 48_000)).toBe("0:00.000");
    expect(fmtClock(48_000 * 92 + 24_000, 48_000)).toBe("1:32.500");
    expect(fmtClock(48_000 * 3725, 48_000)).toBe("1:02:05.000");
    expect(fmtSpan(24_000, 48_000)).toBe("500 ms");
    expect(fmtSpan(48_000 * 2.5, 48_000)).toBe("2.5 s");
    expect(fmtSpan(48_000 * 72, 48_000)).toBe("1 min 12 s");
  });
});

describe("the ruler", () => {
  it("labels every bar when there is room and thins the labels when zoomed out", () => {
    const d = doc();
    const near = barTicks(d, 0, 96_000 * 4, 100 / 96_000); // a bar is 100 px
    expect(near.filter((t) => t.major).map((t) => t.label)).toEqual(["1", "2", "3", "4", "5"]);
    expect(near.some((t) => !t.major)).toBe(true);
    const far = barTicks(d, 0, 96_000 * 16, 10 / 96_000); // a bar is 10 px: label every 8th
    const labelled = far.filter((t) => t.label).map((t) => t.label);
    expect(labelled).toEqual(["1", "9", "17"]);
    expect(far.every((t) => t.major), "no beat lines at this zoom").toBe(true);
  });

  it("picks second steps that keep the labels apart", () => {
    const t = timeTicks(48_000, 0, 48_000 * 30, 100 / 48_000); // 100 px per second
    expect(t.map((x) => x.label).slice(0, 3)).toEqual(["0:00", "0:01", "0:02"]);
    const wide = timeTicks(48_000, 0, 48_000 * 600, 1 / 48_000); // 1 px per second
    expect(wide[1].frame - wide[0].frame).toBe(48_000 * 120);
  });
});

describe("waveform data", () => {
  it("sizes the overview so long files stay bounded and short ones stay fine", () => {
    expect(overviewBucket(48_000 * 10)).toBe(128);
    expect(overviewBucket(48_000 * 60 * 6)).toBe(Math.ceil(48_000 * 60 * 6 / 65_536));
  });

  it("finds the extremes of the part of a file in view", () => {
    const o = { bucket: 100, data: Float32Array.from([-0.1, 0.2, -0.5, 0.3, -0.2, 0.9, -0.05, 0.05]) };
    expect(peakRange(o, 0, 100)).toEqual([expect.closeTo(-0.1), expect.closeTo(0.2)]);
    expect(peakRange(o, 100, 300)).toEqual([expect.closeTo(-0.5), expect.closeTo(0.9)]);
    expect(peakRange(o, 5000, 6000)).toEqual([0, 0]);
  });
});

describe("clips on a track", () => {
  it("finds the clip a crossfade joins to", () => {
    const c = (id: string, start: number) => ({ id, media: "m", start, offset: 0, length: 100, gainDb: 0, fadeIn: 0, fadeOut: 0, mute: false });
    const track = { id: "t", name: "T", kind: "audio" as const, channels: 2, gainDb: 0, pan: 0, mute: false, solo: false, colour: null, output: null, sends: [], clips: [c("b", 500), c("a", 100), c("d", 900)] };
    expect(nextClip(track, track.clips[1])?.id).toBe("b");
    expect(nextClip(track, track.clips[2])).toBeNull();
  });
});

describe("automation lanes", () => {
  const pts = [
    { frame: 100, value: -10, curve: "linear" as const },
    { frame: 200, value: 0, curve: "step" as const },
    { frame: 300, value: 6, curve: "smooth" as const },
  ];
  it("holds the first and last values and reads between points like the engine", () => {
    expect(laneValue([], 50)).toBe(0);
    expect(laneValue(pts, 0)).toBe(-10);
    expect(laneValue(pts, 150)).toBeCloseTo(-5, 9);
    expect(laneValue(pts, 250)).toBe(0);
    expect(laneValue(pts, 9999)).toBe(6);
  });
});

describe("recording", () => {
  it("tells an input that gives nothing from one that is quiet", () => {
    const take = (track: string, silentMs: number) => ({ track, peak: 0, dropped: 0, silentMs, error: null });
    expect(silentTake([take("a", 40), take("b", 1900)])).toBeUndefined();
    expect(silentTake([take("a", 40), take("b", 2100)])?.track).toBe("b");
  });
});
