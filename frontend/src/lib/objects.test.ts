import { describe, expect, it } from "vitest";
import { azimuthFromPad, defaultObjects, describePosition, fitObjects, MAX_OBJECTS, objectNames, padPosition, scenePosition, wrapAzimuth } from "./objects";

describe("default arrangements", () => {
  it("match the Rust defaults for every importable channel count", () => {
    expect(defaultObjects(1).map((o) => o.azimuth)).toEqual([0]);
    expect(defaultObjects(2).map((o) => o.azimuth)).toEqual([-30, 30]);
    expect(defaultObjects(6).map((o) => o.azimuth)).toEqual([-30, 30, 0, 0, -110, 110]);
    expect(defaultObjects(8).map((o) => o.azimuth)).toEqual([-30, 30, 0, 0, -150, 150, -90, 90]);
  });
  it("mark channel 4 of a 5.1 or 7.1 bed as the LFE and nothing else", () => {
    for (const n of [6, 8]) expect(defaultObjects(n).map((o) => o.lfe)).toEqual(Array.from({ length: n }, (_, i) => i === 3));
    expect(defaultObjects(2).some((o) => o.lfe)).toBe(false);
  });
  it("name every source", () => {
    for (const n of [1, 2, 6, 8]) expect(objectNames(n)).toHaveLength(n);
    expect(objectNames(6)[3]).toBe("LFE");
  });
});

describe("fitting an arrangement to a file", () => {
  it("keeps a matching one, clamped, and replaces a mismatched one", () => {
    const o = defaultObjects(2);
    o[0] = { ...o[0], azimuth: 540, elevation: 400, gainDb: 99 };
    const fit = fitObjects(o, 2);
    expect(fit[0]).toMatchObject({ azimuth: 180, elevation: 90, gainDb: 12 });
    expect(fitObjects(o, 6)).toEqual(defaultObjects(6));
    expect(fitObjects(undefined, 8)).toEqual(defaultObjects(8));
  });
  it("never exceeds the engine's limit and survives non-finite values", () => {
    expect(fitObjects(undefined, 20)).toHaveLength(MAX_OBJECTS);
    const bad = [{ azimuth: NaN, elevation: Infinity, gainDb: -Infinity, mute: false, lfe: false }];
    const fit = fitObjects(bad, 1)[0];
    expect([fit.azimuth, fit.elevation, fit.gainDb]).toEqual([0, 0, 0]);
  });
});

describe("the placement pad", () => {
  it("puts straight ahead at the top, the rim at the horizon and overhead at the centre", () => {
    expect(padPosition(0, 0)).toEqual({ x: 0, y: -1 });
    const right = padPosition(90, 0);
    expect(right.x).toBeCloseTo(1);
    expect(right.y).toBeCloseTo(0);
    const up = padPosition(30, 90);
    expect(Math.hypot(up.x, up.y)).toBeCloseTo(0);
    expect(Math.hypot(padPosition(40, 45).x, padPosition(40, 45).y)).toBeCloseTo(0.5);
  });
  it("converts a point back to the azimuth it came from", () => {
    for (const az of [-179, -135, -90, -30, 0, 17, 90, 120, 180]) {
      const p = padPosition(az, 0);
      expect(azimuthFromPad(p.x, p.y)).toBeCloseTo(wrapAzimuth(az), 6);
    }
    expect(azimuthFromPad(0, 0)).toBe(0);
  });
  it("wraps angles into -180..180 with 180 for directly behind", () => {
    expect(wrapAzimuth(190)).toBe(-170);
    expect(wrapAzimuth(-190)).toBe(170);
    expect(wrapAzimuth(-180)).toBe(180);
    expect(wrapAzimuth(720)).toBe(0);
  });
});

describe("descriptions and scene positions", () => {
  it("describe a position in words", () => {
    expect(describePosition({ azimuth: 0, elevation: 0, gainDb: 0, mute: false, lfe: false })).toBe("straight ahead");
    expect(describePosition({ azimuth: -30, elevation: 20, gainDb: 0, mute: false, lfe: false })).toBe("30° to the left, 20° up");
    expect(describePosition({ azimuth: 180, elevation: 0, gainDb: 0, mute: false, lfe: false })).toBe("directly behind");
    expect(describePosition({ azimuth: 0, elevation: 0, gainDb: 0, mute: false, lfe: true })).toMatch(/no direction/);
  });
  it("draw a source ahead at negative z, to the right at positive x, and up above ear height", () => {
    const o = { gainDb: 0, mute: false, lfe: false };
    const [x, y, z] = scenePosition({ azimuth: 0, elevation: 0, ...o });
    expect([Math.abs(x) < 1e-9, y, z]).toEqual([true, 1.5, -2.6]);
    expect(scenePosition({ azimuth: 90, elevation: 0, ...o })[0]).toBeCloseTo(2.6);
    expect(scenePosition({ azimuth: 0, elevation: 45, ...o })[1]).toBeGreaterThan(1.5);
  });
});
