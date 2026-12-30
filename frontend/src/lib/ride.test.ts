import { describe, expect, it } from "vitest";
import { autoParams } from "./automation";
import { thin, writePass } from "./ride";
import { defaultStrip, laneValue, type LanePoint, type StudioDoc, type StudioTrack } from "./studio";

const t = { id: "t", name: "T", kind: "audio", channels: 2, gainDb: -3, pan: 0, mute: false, solo: false, colour: null, output: null, sends: [], clips: [], strip: defaultStrip() } as StudioTrack;
const all = autoParams({ tracks: [t] } as unknown as StudioDoc, t);
const gain = all.find((q) => q.name === "gain")!, mute = all.find((q) => q.name === "mute")!, freq = all.find((q) => q.name === "fx.eq.2.freq")!;
const p = (frame: number, value: number, curve: LanePoint["curve"] = "linear"): LanePoint => ({ frame, value, curve });
const at = (l: LanePoint[], f: number, log = false) => laneValue(l, f, log);
const sorted = (l: LanePoint[]) => l.every((x, i) => i === 0 || x.frame > l[i - 1].frame);

describe("recording automation", () => {
  it("keeps a straight move to its two ends and a bend to three points", () => {
    const line = Array.from({ length: 100 }, (_, i) => p(i * 480, -20 + i * 0.1));
    expect(thin(line, gain)).toHaveLength(2);
    const bend = line.map((x, i) => (i > 50 ? { ...x, value: -15 - (i - 50) * 0.1 } : x));
    expect(thin(bend, gain).map((x) => x.frame)).toEqual([0, 50 * 480, 99 * 480]);
    // whatever is left out stays within the share asked for
    const wave = Array.from({ length: 400 }, (_, i) => p(i * 480, -20 + 10 * Math.sin(i / 20)));
    const few = thin(wave, gain);
    expect(few.length).toBeLessThan(60);
    for (const x of wave) expect(Math.abs(at(few, x.frame) - x.value)).toBeLessThanOrEqual(0.004 * 72 + 1e-9);
  });

  it("writes the first pass around where the control stood", () => {
    const got = writePass([], gain, [p(48_000, -10), p(72_000, -20)], 96_000, 4800);
    expect(sorted(got)).toBe(true);
    expect([at(got, 0), at(got, 47_000), at(got, 48_000), at(got, 72_000), at(got, 96_000), at(got, 100_800), at(got, 500_000)]).toEqual([-3, -3, -10, -20, -20, -3, -3]);
    expect(at(got, 60_000)).toBeCloseTo(-10, 1); // held, not sliding for half a second
  });

  it("leaves everything outside the pass as it was, whatever its curves", () => {
    for (const [q, log, a, b] of [[gain, false, -30, 0], [freq, true, 100, 8000]] as const) for (const curve of ["linear", "smooth", "step"] as const) {
      const old = [p(10_000, a, curve), p(200_000, b, curve), p(300_000, a)];
      const got = writePass(old, q, [p(80_000, b), p(100_000, a)], 120_000, 4800);
      expect(sorted(got)).toBe(true);
      const span = log ? 1 : 30;
      for (let f = 0; f < 320_000; f += 997) {
        if (f > 79_000 && f < 125_000) continue;
        const [x, y] = [at(got, f, log), at(old, f, log)];
        expect(Math.abs(log ? Math.log2(x / y) : x - y), `${curve} at ${f}`).toBeLessThan(span * 0.02);
      }
      expect(at(got, 80_000, log)).toBeCloseTo(b, 5);
      expect(at(got, 120_000, log)).toBeCloseTo(a, 5);
    }
  });

  it("writes mute as steps", () => {
    const got = writePass([], mute, [p(1000, 1), p(5000, 0), p(9000, 1)], 20_000, 1);
    expect([0, 999, 1000, 4999, 5000, 9000, 20_000, 20_001].map((f) => at(got, f))).toEqual([0, 0, 1, 1, 0, 1, 1, 0]);
    expect(got.every((x) => x.curve === "step")).toBe(true);
  });

  it("can start and end at the very beginning", () => {
    const got = writePass([p(0, -6)], gain, [p(0, 0)], 0, 4800);
    expect(sorted(got)).toBe(true);
    expect([at(got, 0), at(got, 4800)]).toEqual([0, -6]);
  });
});
