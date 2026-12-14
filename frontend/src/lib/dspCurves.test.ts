import { describe, expect, it } from "vitest";
import { compressorOutDb, filterResponseDb, logFreqs, saturationOut } from "./dspCurves";
import { DEFAULT_FX } from "./fxDefaults";

const comp = (over: Partial<typeof DEFAULT_FX.comp> = {}) => ({ ...DEFAULT_FX.comp, enabled: true, thresholdDb: -20, ratio: 4, kneeDb: 0, makeupDb: 0, ...over });

describe("compressor curve", () => {
  it("is unity below the threshold and follows the ratio above it", () => {
    expect(compressorOutDb(-40, comp())).toBe(-40);
    expect(compressorOutDb(-20, comp())).toBeCloseTo(-20, 9);
    // 10 dB over a 4:1 compressor: 2.5 dB over comes out
    expect(compressorOutDb(-10, comp())).toBeCloseTo(-17.5, 9);
    expect(compressorOutDb(0, comp({ ratio: 1000 }))).toBeCloseTo(-20, 1);
  });

  it("matches the engine's test case: 1 kHz at -10 dB, threshold -20, 4:1, hard knee, is reduced by 7.5 dB", () => {
    expect(compressorOutDb(-10, comp()) - -10).toBeCloseTo(-7.5, 9);
  });

  it("a soft knee starts bending before the threshold and is continuous", () => {
    const k = comp({ kneeDb: 12 });
    expect(compressorOutDb(-27, k)).toBe(-27); // below the knee
    expect(compressorOutDb(-20, k)).toBeLessThan(-20); // reduced at the threshold itself
    let prev = compressorOutDb(-60, k);
    for (let x = -59.5; x <= 0; x += 0.5) {
      const y = compressorOutDb(x, k);
      expect(Math.abs(y - prev)).toBeLessThan(1); // no jumps
      prev = y;
    }
    expect(compressorOutDb(-10, k)).toBeCloseTo(compressorOutDb(-10, comp()), 9); // past the knee it is the hard-knee line
  });

  it("make-up gain lifts the whole curve", () => {
    expect(compressorOutDb(-40, comp({ makeupDb: 6 }))).toBe(-34);
  });
});

describe("saturation curve", () => {
  const sat = (driveDb: number, mix = 1) => ({ ...DEFAULT_FX.sat, enabled: true, driveDb, mix });

  it("is unity for small signals, odd-symmetric and limited to 1/drive", () => {
    expect(saturationOut(0.001, sat(18)) / 0.001).toBeCloseTo(1, 3);
    for (const x of [0.1, 0.4, 0.9]) expect(saturationOut(-x, sat(12))).toBeCloseTo(-saturationOut(x, sat(12)), 12);
    expect(saturationOut(1, sat(24))).toBeCloseTo(Math.tanh(10 ** (24 / 20)) / 10 ** (24 / 20), 9);
    expect(Math.abs(saturationOut(1, sat(30)))).toBeLessThan(0.05);
  });

  it("mix 0 is the dry signal and drive 0 is a straight line", () => {
    expect(saturationOut(0.7, sat(24, 0))).toBe(0.7);
    expect(saturationOut(0.5, sat(0))).toBeCloseTo(Math.tanh(0.5), 12);
  });
});

describe("filter curve", () => {
  const f = (over: Partial<typeof DEFAULT_FX.filters>) => ({ ...DEFAULT_FX.filters, ...over });

  it("is flat when both filters are off", () => {
    for (const hz of logFreqs(20)) expect(filterResponseDb(hz, 48000, f({}))).toBe(0);
  });

  it("a Butterworth low-pass is 3 dB down at its corner and falls 12 dB per octave", () => {
    const lp = f({ lpEnabled: true, lpHz: 1000 });
    expect(filterResponseDb(1000, 48000, lp)).toBeCloseTo(-3.01, 1);
    expect(filterResponseDb(50, 48000, lp)).toBeCloseTo(0, 2);
    const octave = filterResponseDb(4000, 48000, lp) - filterResponseDb(8000, 48000, lp);
    expect(octave).toBeGreaterThan(11);
    expect(octave).toBeLessThan(13.5);
  });

  it("a high-pass mirrors it, and both together make a band", () => {
    const hp = f({ hpEnabled: true, hpHz: 200 });
    expect(filterResponseDb(200, 48000, hp)).toBeCloseTo(-3.01, 1);
    expect(filterResponseDb(5000, 48000, hp)).toBeCloseTo(0, 2);
    const band = f({ hpEnabled: true, hpHz: 200, lpEnabled: true, lpHz: 4000 });
    expect(filterResponseDb(900, 48000, band)).toBeGreaterThan(-0.5);
    expect(filterResponseDb(30, 48000, band)).toBeLessThan(-30);
    expect(filterResponseDb(18000, 48000, band)).toBeLessThan(-30);
  });
});

describe("log frequency grid", () => {
  it("spans 20 Hz to 20 kHz", () => {
    const g = logFreqs(64);
    expect(g[0]).toBeCloseTo(20, 9);
    expect(g[63]).toBeCloseTo(20000, 6);
    expect(g.every((v, i) => i === 0 || v > g[i - 1])).toBe(true);
  });
});
