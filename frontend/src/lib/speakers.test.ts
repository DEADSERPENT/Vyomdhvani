import { describe, expect, it } from "vitest";
import { cleanSetup, delaysMs, flatSpeakers, isFlat, matchLevels, outputKey, speakersOf, toEngine, NEW_ROOM } from "./speakers";

const at = (distanceM: number, trimDb = 0) => ({ distanceM, trimDb, invert: false });

describe("speaker calibration", () => {
  it("delays nearer speakers so all arrive with the farthest", () => {
    const d = delaysMs([at(3.43), at(1.715), at(2)]);
    expect(d[0]).toBe(0);
    expect(d[1]).toBeCloseTo(5, 6);
    expect(d[2]).toBeCloseTo(4.169, 3);
    expect(Math.max(...delaysMs([at(0.3), at(10)]))).toBeLessThanOrEqual(30);
  });

  it("matches levels downwards from the quietest, whatever the trims were", () => {
    const out = matchLevels([at(2, -2), at(2), at(2), at(2, -5)], [76, 80, 75, null]);
    // without trims they would read 78, 80 and 75
    expect(out.map((s) => s.trimDb)).toEqual([-3, -5, 0, -5]);
    expect(matchLevels([at(2), at(2)], [80, null]).map((s) => s.trimDb)).toEqual([0, 0]);
  });

  it("is flat until something is set", () => {
    expect(isFlat(flatSpeakers(6))).toBe(true);
    expect(isFlat([at(3), at(3)])).toBe(true);
    expect(isFlat([at(3), at(2)])).toBe(false);
    expect(toEngine([{ ...at(2), invert: true }])[0]).toEqual({ trimDb: 0, delayMs: 0, invert: true });
  });

  it("reads damaged storage safely", () => {
    expect(cleanSetup(null)).toEqual({ rooms: {}, profiles: [] });
    const s = cleanSetup({ rooms: { a: { on: 1, referenceDb: 99, layouts: { stereo: [{ distanceM: 1e9, trimDb: 12 }, null] } }, b: null }, profiles: [{ name: 3 }, { name: "x", layout: "5.1", speakers: [{}] }] });
    expect(s.rooms.a).toEqual({ on: false, referenceDb: 0, layouts: { stereo: [at(10), at(2)] } });
    expect(Object.keys(s.rooms)).toEqual(["a"]);
    expect(s.profiles).toHaveLength(1);
  });

  it("keeps each output's own, and ignores speakers of another layout", () => {
    const devices = [{ id: "one", name: "One", isDefault: false }, { id: "two", name: "Two", isDefault: true }];
    expect(outputKey(null, devices)).toBe("two");
    expect(outputKey("one", devices)).toBe("one");
    expect(speakersOf({ ...NEW_ROOM, layouts: { stereo: [at(1)] } }, "stereo", 2)).toEqual(flatSpeakers(2));
  });
});
