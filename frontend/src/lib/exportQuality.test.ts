import { describe, expect, it } from "vitest";
import { describeExportQuality } from "./exportQuality";

const base = { format: "float32" as const, rateHz: null, track: { codec: "FLAC", bits: 24, sampleRate: 48000 }, activeStages: 0, limiterOn: true, limiterCeilingDb: -1 };

describe("export quality report", () => {
  it("untouched lossless audio in float32 is an exact copy", () => {
    const r = describeExportQuality(base);
    expect(r.verdict).toBe("exact");
    expect(r.headline).toMatch(/Bit-exact/);
    expect(r.lines.join(" ")).toMatch(/No requantisation/);
    expect(r.lines.join(" ")).toMatch(/Sample rate unchanged/);
  });

  it("24-bit audio exported at 24-bit is exact; at 16-bit it is reduced with dither", () => {
    expect(describeExportQuality({ ...base, format: "pcm24" }).verdict).toBe("exact");
    expect(describeExportQuality({ ...base, format: "flac24" }).verdict).toBe("exact");
    const r = describeExportQuality({ ...base, format: "pcm16" });
    expect(r.verdict).toBe("reduced");
    expect(r.headline).toMatch(/16-bit with dither/);
    // 16-bit audio to 16-bit stays exact
    expect(describeExportQuality({ ...base, format: "pcm16", track: { codec: "WAV", bits: 16, sampleRate: 44100 } }).verdict).toBe("exact");
  });

  it("any processing or rate change means a render, not a copy, and the report says what was measured", () => {
    expect(describeExportQuality({ ...base, activeStages: 3 }).verdict).toBe("transparent");
    const up = describeExportQuality({ ...base, rateHz: 96000 });
    expect(up.verdict).toBe("transparent");
    expect(up.lines.join(" ")).toMatch(/48 kHz to 96 kHz.*0\.01 dB to 20 kHz.*adds no content above 48 kHz/);
    const down = describeExportQuality({ ...base, rateHz: 44100 });
    expect(down.lines.join(" ")).toMatch(/48 kHz to 44\.1 kHz.*Content above 22\.1 kHz is removed|Content above 22\.05|Content above 22/);
    // the same rate as the source is not a conversion
    expect(describeExportQuality({ ...base, rateHz: 48000 }).verdict).toBe("exact");
  });

  it("the Studio's mix is exact in 32-bit float and a full resolution render at 24 bits", () => {
    const mix = { ...base, mix: true, track: { codec: "mix", bits: 32, sampleRate: 48000 } };
    expect(describeExportQuality(mix).headline).toBe("Bit-exact copy of the mix");
    expect(describeExportQuality({ ...mix, activeStages: 1 }).verdict).toBe("transparent");
    const r = describeExportQuality({ ...mix, format: "pcm24" });
    expect(r.verdict).toBe("transparent");
    expect(r.lines.join(" ")).toMatch(/only if a peak would clip/);
    expect(describeExportQuality({ ...mix, format: "pcm16" }).verdict).toBe("reduced");
  });

  it("a lossy source is never called exact, and the report says why", () => {
    const r = describeExportQuality({ ...base, track: { codec: "MP3", bits: null, sampleRate: 44100 } });
    expect(r.verdict).not.toBe("exact");
    expect(r.lines.join(" ")).toMatch(/MP3, a lossy format.*cannot restore/);
    expect(describeExportQuality({ ...base, track: { codec: "AAC", bits: null, sampleRate: 44100 }, format: "pcm16" }).verdict).toBe("reduced");
  });

  it("describes the limiter honestly in both states", () => {
    expect(describeExportQuality({ ...base, activeStages: 1 }).lines.join(" ")).toMatch(/only peaks above it are reduced/);
    expect(describeExportQuality(base).lines.join(" ")).toMatch(/limiter is left out/);
    // a ceiling the user chose is kept, and then it is not a copy
    expect(describeExportQuality({ ...base, limiterCeilingDb: -3 }).verdict).toBe("transparent");
    expect(describeExportQuality({ ...base, limiterOn: false }).lines.join(" ")).toMatch(/Limiter off/);
  });

  it("works with no track loaded", () => {
    const r = describeExportQuality({ ...base, track: null, rateHz: 96000 });
    expect(r.lines.length).toBeGreaterThan(2);
  });
});
