import { describe, expect, it } from "vitest";
import {
  addSpeaker, angularSeparationDeg, channelCount, checkLayout, distanceDelays, domeLayout, fromCartesian, layoutFromJson, layoutToJson,
  makeSpeaker, MAX_SPEAKERS, PRESET_NAMES, PRESETS, removeSpeaker, ringLayout, suggestPosition, toCartesian, updateSpeaker, wrapDeg,
} from "./layout";

describe("coordinates", () => {
  it("uses +x right, +y up, -z forward and round-trips", () => {
    const front = toCartesian({ azimuthDeg: 0, elevationDeg: 0, distanceM: 2 });
    expect(front.x).toBeCloseTo(0);
    expect(front.z).toBeCloseTo(-2);
    const right = toCartesian({ azimuthDeg: 90, elevationDeg: 0, distanceM: 1 });
    expect(right.x).toBeCloseTo(1);
    const up = toCartesian({ azimuthDeg: 0, elevationDeg: 90, distanceM: 1 });
    expect(up.y).toBeCloseTo(1);
    for (const az of [-179, -90, -30, 0, 45, 135, 180]) {
      for (const el of [-60, 0, 35, 80]) {
        const p = fromCartesian(toCartesian({ azimuthDeg: az, elevationDeg: el, distanceM: 2.5 }));
        expect(p.azimuthDeg).toBeCloseTo(az, 6);
        expect(p.elevationDeg).toBeCloseTo(el, 6);
        expect(p.distanceM).toBeCloseTo(2.5, 6);
      }
    }
  });

  it("wraps angles to (-180, 180]", () => {
    expect(wrapDeg(190)).toBe(-170);
    expect(wrapDeg(-180)).toBe(180);
    expect(wrapDeg(540)).toBe(180);
    expect(wrapDeg(0)).toBe(0);
  });
});

describe("presets", () => {
  it("covers stereo up to 22.2 with the expected channel counts", () => {
    const counts = Object.fromEntries(PRESET_NAMES.map((n) => [n, PRESETS[n]().speakers.length]));
    expect(counts).toMatchObject({ Stereo: 2, Quad: 4, "5.1": 6, "7.1": 8, "7.1.4": 12, "9.1.6": 16, "22.2": 24, "Cube (8)": 8 });
  });

  it("matches the engine's standard 5.1 and 7.1 placement", () => {
    const l51 = PRESETS["5.1"]().speakers.map((s) => s.azimuthDeg);
    expect(l51).toEqual([-30, 30, 0, 0, -110, 110]);
    const l71 = PRESETS["7.1"]().speakers.map((s) => s.azimuthDeg);
    expect(l71).toEqual([-30, 30, 0, 0, -150, 150, -90, 90]);
  });

  it("gives every preset unique ids, names and sequential outputs, and passes the checks", () => {
    for (const n of PRESET_NAMES) {
      const l = PRESETS[n]();
      expect(new Set(l.speakers.map((s) => s.id)).size).toBe(l.speakers.length);
      expect(new Set(l.speakers.map((s) => s.name)).size).toBe(l.speakers.length);
      expect(l.speakers.map((s) => s.output)).toEqual(l.speakers.map((_, i) => i));
      expect(channelCount(l)).toBe(l.speakers.length);
      const r = checkLayout(l);
      expect(r.errors, n).toEqual([]);
      expect(r.warnings.filter((w) => /same direction/.test(w)), n).toEqual([]);
    }
  });

  it("marks height speakers and subwoofers by role", () => {
    const l = PRESETS["7.1.4"]();
    expect(l.speakers.filter((s) => s.kind === "height")).toHaveLength(4);
    expect(l.speakers.filter((s) => s.kind === "sub")).toHaveLength(1);
  });

  it("builds large arrays with no preset ceiling: rings of any size and a dome", () => {
    expect(ringLayout(64).speakers).toHaveLength(64);
    expect(ringLayout(MAX_SPEAKERS + 50).speakers).toHaveLength(MAX_SPEAKERS);
    expect(checkLayout(ringLayout(64)).errors).toEqual([]);
    const dome = domeLayout();
    expect(dome.speakers).toHaveLength(25);
    expect(dome.speakers.at(-1)?.elevationDeg).toBe(90);
  });
});

describe("editing", () => {
  it("adds speakers on the next free output with unique names, up to the limit", () => {
    let l = PRESETS["5.1"]();
    l = addSpeaker(l, { azimuthDeg: 60 });
    expect(l.speakers).toHaveLength(7);
    expect(l.speakers[6].output).toBe(6);
    expect(new Set(l.speakers.map((s) => s.name)).size).toBe(7);
    let big = ringLayout(MAX_SPEAKERS);
    big = addSpeaker(big);
    expect(big.speakers).toHaveLength(MAX_SPEAKERS);
  });

  it("removes and updates speakers, clamping and wrapping bad values", () => {
    let l = PRESETS["Stereo"]();
    const id = l.speakers[0].id;
    l = updateSpeaker(l, id, { azimuthDeg: 200, elevationDeg: 120, distanceM: -5, output: 3.7, gainDb: 99, delayMs: -4 });
    const s = l.speakers[0];
    expect(s.azimuthDeg).toBe(-160);
    expect(s.elevationDeg).toBe(90);
    expect(s.distanceM).toBe(0.1);
    expect(s.output).toBe(3);
    expect(s.gainDb).toBe(24);
    expect(s.delayMs).toBe(0);
    l = updateSpeaker(l, id, { azimuthDeg: NaN });
    expect(l.speakers[0].azimuthDeg).toBe(-160); // a NaN edit is ignored
    expect(removeSpeaker(l, id).speakers).toHaveLength(1);
  });

  it("counts output channels from the highest output index, so gaps are allowed", () => {
    const l = { name: "x", speakers: [makeSpeaker({ name: "A", output: 0 }), makeSpeaker({ name: "B", output: 9 })] };
    expect(channelCount(l)).toBe(10);
  });

  it("time-aligns by distance: nearer speakers wait for farther ones", () => {
    const l = {
      name: "x",
      speakers: [makeSpeaker({ id: "a", name: "A", output: 0, distanceM: 2 }), makeSpeaker({ id: "b", name: "B", output: 1, distanceM: 3.43 })],
    };
    const d = distanceDelays(l);
    expect(d.b).toBeCloseTo(0);
    expect(d.a).toBeCloseTo(((3.43 - 2) / 343) * 1000, 6); // 4.17 ms
  });
});

describe("checkLayout", () => {
  it("rejects an empty layout and non-finite values", () => {
    expect(checkLayout({ name: "x", speakers: [] }).errors.join(" ")).toMatch(/no speakers/);
    const bad = { name: "x", speakers: [{ ...makeSpeaker({ name: "A", output: 0 }), azimuthDeg: NaN }] };
    expect(checkLayout(bad).errors.join(" ")).toMatch(/not a number/);
  });

  it("warns about shared outputs, coincident speakers, a missing front and too few channels on the device", () => {
    const l = {
      name: "x",
      speakers: [
        makeSpeaker({ name: "A", output: 0, azimuthDeg: 120 }),
        makeSpeaker({ name: "B", output: 0, azimuthDeg: 120.4 }),
        makeSpeaker({ name: "C", output: 5, azimuthDeg: -120 }),
      ],
    };
    const w = checkLayout(l, 2).warnings.join(" | ");
    expect(w).toMatch(/Output 1 feeds 2 speakers/);
    expect(w).toMatch(/same direction/);
    expect(w).toMatch(/No speaker in front/);
    expect(w).toMatch(/needs 6 output channels; the selected device offers 2/);
  });

  it("measures angular separation", () => {
    expect(angularSeparationDeg({ azimuthDeg: 0, elevationDeg: 0, distanceM: 1 }, { azimuthDeg: 90, elevationDeg: 0, distanceM: 5 })).toBeCloseTo(90);
    expect(angularSeparationDeg({ azimuthDeg: 0, elevationDeg: 0, distanceM: 1 }, { azimuthDeg: 180, elevationDeg: 0, distanceM: 1 })).toBeCloseTo(180);
    expect(angularSeparationDeg({ azimuthDeg: 0, elevationDeg: 90, distanceM: 1 }, { azimuthDeg: 120, elevationDeg: 90, distanceM: 1 })).toBeCloseTo(0, 5);
  });
});

describe("layout files", () => {
  it("round-trips a layout exactly", () => {
    const l = PRESETS["9.1.6"]();
    expect(layoutFromJson(layoutToJson(l))).toEqual(l);
  });

  it("rejects the wrong format, newer versions and damaged JSON with readable errors", () => {
    expect(() => layoutFromJson("not json")).toThrow(/not JSON/);
    expect(() => layoutFromJson(JSON.stringify({ format: "other", version: 1 }))).toThrow(/not a Vyomdhvani/);
    expect(() => layoutFromJson(JSON.stringify({ format: "vyomdhvani-speaker-layout", version: 99, layout: {} }))).toThrow(/newer version/);
    expect(() => layoutFromJson(JSON.stringify({ format: "vyomdhvani-speaker-layout", version: 1, layout: {} }))).toThrow(/no speakers/);
  });

  it("sanitises hostile or sloppy files: unknown fields dropped, bad numbers defaulted, duplicate ids renamed", () => {
    const text = JSON.stringify({
      format: "vyomdhvani-speaker-layout", version: 1,
      layout: {
        name: "  Studio B  ",
        speakers: [
          { id: "a", name: "L", azimuthDeg: "left", elevationDeg: 1e9, distanceM: 0, output: -4, kind: "weird", gainDb: 500, evil: "<script>" },
          { id: "a", name: "", azimuthDeg: 30 },
          null,
        ],
      },
    });
    const l = layoutFromJson(text);
    expect(l.name).toBe("Studio B");
    expect(l.speakers).toHaveLength(3);
    const [a, b] = l.speakers;
    expect(a.azimuthDeg).toBe(0);
    expect(a.elevationDeg).toBe(90);
    expect(a.distanceM).toBe(0.1);
    expect(a.output).toBe(0);
    expect(a.kind).toBe("full");
    expect(a.gainDb).toBe(24);
    expect("evil" in a).toBe(false);
    expect(new Set(l.speakers.map((s) => s.id)).size).toBe(3);
    expect(b.name).toBe("S2");
  });

  it("refuses an absurdly large layout", () => {
    const many = Array.from({ length: MAX_SPEAKERS + 1 }, (_, i) => ({ name: `S${i}`, output: i }));
    expect(() => layoutFromJson(JSON.stringify({ format: "vyomdhvani-speaker-layout", version: 1, layout: { name: "x", speakers: many } }))).toThrow(/more than/);
  });
});

describe("suggestPosition", () => {
  it("fills the widest gap on the ear plane", () => {
    const l = { name: "x", speakers: [makeSpeaker({ name: "A", output: 0, azimuthDeg: 0 }), makeSpeaker({ name: "B", output: 1, azimuthDeg: 90 })] };
    // gaps: 0 to 90 is 90 degrees; 90 around to 360 (=0) is 270 degrees, centred on 225 = -135
    expect(suggestPosition(l).azimuthDeg).toBe(-135);
  });

  it("splits a lone speaker's circle, ignores subs and heights, and handles an empty layout", () => {
    const solo = { name: "x", speakers: [makeSpeaker({ name: "A", output: 0, azimuthDeg: 30 })] };
    expect(suggestPosition(solo).azimuthDeg).toBe(-150);
    const withSub = { name: "x", speakers: [makeSpeaker({ name: "S", output: 0, azimuthDeg: 0, kind: "sub" }), makeSpeaker({ name: "T", output: 1, azimuthDeg: 90, elevationDeg: 45 })] };
    expect(suggestPosition(withSub).azimuthDeg).toBe(0);
    expect(suggestPosition({ name: "x", speakers: [] })).toEqual({ azimuthDeg: 0, elevationDeg: 0, distanceM: 3 });
  });

  it("a full ring keeps getting new speakers placed between existing ones", () => {
    let l = PRESETS["Quad"]();
    for (let i = 0; i < 4; i++) l = addSpeaker(l, suggestPosition(l));
    const az = l.speakers.map((s) => s.azimuthDeg).sort((a, b) => a - b);
    for (let i = 0; i < az.length; i++) expect(Math.abs(az[(i + 1) % az.length] - az[i] + (i + 1 === az.length ? 360 : 0))).toBeLessThanOrEqual(50);
  });
});
