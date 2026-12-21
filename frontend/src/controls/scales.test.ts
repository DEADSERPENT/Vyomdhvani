import { describe, expect, it } from "vitest";
import { ballistic, dragValue, faderDb, faderPos, faderScale, fmtPan, fromNorm, meterPos, nudge, panSnap, snap, toNorm, vuIntegrate } from "./scales";

describe("taper", () => {
  it("round-trips linear and log", () => {
    for (const r of [{ min: -24, max: 24 }, { min: 20, max: 20000, taper: "log" as const }]) {
      for (const n of [0, 0.25, 0.5, 0.9, 1]) expect(toNorm(fromNorm(n, r), r)).toBeCloseTo(n, 9);
    }
  });
  it("puts 632 Hz near the middle of a 20 Hz to 20 kHz log scale", () => {
    expect(toNorm(632.45, { min: 20, max: 20000, taper: "log" })).toBeCloseTo(0.5, 3);
  });
  it("clamps out-of-range values", () => {
    expect(toNorm(99, { min: 0, max: 1 })).toBe(1);
    expect(fromNorm(-3, { min: 0, max: 1 })).toBe(0);
  });
});

describe("snap and nudge", () => {
  it("snaps without float dust", () => { expect(snap(0.30000000000000004, 0, 0.1)).toBe(0.3); expect(snap(7.04, 0, 0.5)).toBe(7); });
  it("steps by the step, fine by a tenth, coarse by a tenth of travel", () => {
    const r = { min: 0, max: 10 };
    expect(nudge(5, 1, r, 0.5)).toBe(5.5);
    expect(nudge(5, 1, r, 0.5, "fine")).toBe(5.05);
    expect(nudge(5, 1, r, 0.5, "coarse")).toBe(6);
    expect(nudge(10, 1, r, 0.5)).toBe(10);
  });
  it("moves a log parameter by equal ratios", () => {
    const r = { min: 20, max: 20000, taper: "log" as const };
    const a = nudge(100, 1, r, 1), b = nudge(1000, 1, r, 1);
    expect(b / 1000).toBeCloseTo(a / 100, 6);
  });
});

describe("drag", () => {
  const r = { min: 0, max: 100 };
  it("a full span of travel sweeps the range, fine is eight times slower", () => {
    expect(dragValue(0, 180, r, false)).toBeCloseTo(100, 6);
    expect(dragValue(0, 180, r, true)).toBeCloseTo(12.5, 6);
    expect(dragValue(0.5, -90, r, false)).toBeCloseTo(0, 6);
  });
});

describe("fader law", () => {
  it("0 dB sits at 86.7 % of travel with the 6 dB headroom above", () => {
    expect(faderPos(0)).toBeCloseTo(0.867, 6);
    expect(faderPos(6)).toBe(1);
    expect(faderPos(-90)).toBe(0);
    expect(faderPos(-Infinity)).toBe(0);
  });
  it("is monotonic and invertible", () => {
    let prev = -1;
    for (let db = -90; db <= 6; db += 1) { const p = faderPos(db); expect(p).toBeGreaterThanOrEqual(prev); prev = p; }
    for (const db of [-80, -60, -45, -20, -10, -3, 0, 4]) expect(faderDb(faderPos(db))).toBeCloseTo(db, 6);
  });
  it("a trim range is plain linear dB with ticks", () => {
    const s = faderScale(-24, 24);
    expect(s.pos(0)).toBeCloseTo(0.5, 9);
    expect(s.db(1)).toBe(24);
    expect(s.ticks).toContain(0);
  });
  it("a console range never exceeds its own maximum", () => {
    const s = faderScale(-90, 0);
    expect(s.pos(0)).toBeCloseTo(1, 9);
    expect(s.db(1)).toBeCloseTo(0, 6);
  });
});

describe("meters", () => {
  it("maps dBFS onto the scale", () => { expect(meterPos(0)).toBe(1); expect(meterPos(-60)).toBe(0); expect(meterPos(-30)).toBeCloseTo(0.5, 9); expect(meterPos(NaN)).toBe(0); });
  it("rises instantly and falls at the set rate", () => {
    expect(ballistic(-40, -10, 0.016, 22)).toBe(-10);
    expect(ballistic(-10, -60, 0.5, 22)).toBeCloseTo(-21, 6);
  });
  it("VU needle reaches 99 % of a steady level in about 300 ms", () => {
    let db = -120;
    for (let t = 0; t < 0.3; t += 0.001) db = vuIntegrate(db, -10, 0.001, 0.065);
    expect(Math.pow(10, db / 20) / Math.pow(10, -10 / 20)).toBeGreaterThan(0.98);
  });
});

describe("pan", () => {
  it("detents to centre and labels sides", () => {
    expect(panSnap(0.02)).toBe(0); expect(panSnap(-0.5)).toBe(-0.5); expect(panSnap(2)).toBe(1);
    expect(fmtPan(0)).toBe("C"); expect(fmtPan(-0.5)).toBe("L 50"); expect(fmtPan(1)).toBe("R 100");
  });
});
