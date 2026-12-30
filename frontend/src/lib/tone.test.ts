import { describe, expect, it } from "vitest";
import { defaultStrip } from "./studio";
import { hzText, levelOut, noteOf, withMatch, withMove, type ToneMove } from "./tone";

const dip = (hz: number, gainDb = -3): ToneMove => ({ what: "tooMuch", hz, gainDb, q: 1.234 });

describe("a suggestion on a strip", () => {
  it("takes the free band nearest to it and leaves the ones in use alone", () => {
    const a = withMove(undefined, dip(2600))!;
    expect(a.eq.enabled).toBe(true);
    expect(a.eq.bands[2]).toEqual({ shape: "bell", freq: 2600, gainDb: -3, q: 1.23 });
    const b = withMove(a, dip(2700))!;
    expect(b.eq.bands[2]).toEqual(a.eq.bands[2]);
    expect(b.eq.bands[3]).toMatchObject({ shape: "bell", freq: 2700 });
    const full = withMove(withMove(b, dip(100))!, dip(400));
    expect(withMove(full!, dip(1000))).toBeNull();
  });
  it("sets the low cut, and does not wake what was set while the EQ was off", () => {
    const s = defaultStrip();
    expect(withMove(s, { what: "rumble", hz: 41.7, gainDb: 0, q: 0.7 })!.eq).toMatchObject({ enabled: true, lowCut: true, lowCutHz: 42 });
    s.eq.bands[0].gainDb = 9;
    expect(withMove(s, dip(5000))!.eq.bands[0].gainDb).toBe(0);
  });
});

describe("a match", () => {
  it("goes into a curve EQ of its own, and a second one refines it", () => {
    const flat = Array(31).fill(0) as number[];
    const a = withMatch(undefined, flat.map((_, i) => (i === 4 ? 6 : 0)), "Song");
    expect(a.rack).toHaveLength(1);
    expect(a.rack![0]).toMatchObject({ kind: "curveEq", preset: "Like Song", values: { b5: 6 } });
    const b = withMatch(a, flat.map((_, i) => (i === 4 ? -2 : i === 5 ? 30 : 0)), "Song");
    expect(b.rack).toHaveLength(1);
    expect(b.rack![0].values).toEqual({ b5: 4, b6: 18 });
    expect(b.rack![0].id).toBe(a.rack![0].id);
  });
});

it("levels two sounds out by their power, and names frequencies", () => {
  expect(levelOut([-20, -20], [-30, -30])).toBeCloseTo(10);
  expect([hzText(82.4), hzText(1000), hzText(12_500), noteOf(440), noteOf(261.6)]).toEqual(["82 Hz", "1 kHz", "12.5 kHz", "A4", "C4"]);
});
