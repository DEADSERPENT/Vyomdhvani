import { describe, expect, it } from "vitest";
import { heard, migrateMode, MONITOR_OFF, SCENES, SPACE_DEFAULT, spaceParts, stereoImage, UPMIX_DEFAULT, withListenOn } from "./spatial";
import type { Mode } from "../services/types";

describe("saved modes from before", () => {
  it("turns both orbit modes into 3D with Rotate, keeping the period", () => {
    expect(migrateMode({ kind: "orbit", periodSecs: 12, mix: 0.5, depth: 0.5 })).toMatchObject({ kind: "space3d", motion: "rotate", turnSecs: 12, height: 0 });
    expect(migrateMode({ kind: "binauralOrbit", periodSecs: 30, mix: 0.6, elevationDeg: 70 })).toMatchObject({ kind: "space3d", motion: "rotate", turnSecs: 30, height: 45 });
  });
  it("gives an older upmix the newer controls without changing its own", () => {
    const old = { kind: "upmix", centreLevel: 0.2, surroundLevel: 0.9, decorrelation: 0.1, lfe: true, layout: "7.1" } as unknown as Mode;
    expect(migrateMode(old)).toMatchObject({ centreLevel: 0.2, lfe: true, layout: "7.1", rearDelayMs: 12, rearHighCutHz: 7500, frontWidth: 1 });
  });
});

describe("3D parts", () => {
  it("has seven parts, nine in the dome, at the engine's angles", () => {
    expect(spaceParts(SPACE_DEFAULT)).toHaveLength(7);
    expect(spaceParts({ ...SPACE_DEFAULT, scene: "dome", ...SCENES.dome })).toHaveLength(9);
    expect(spaceParts(SPACE_DEFAULT).map((p) => p.azimuth)).toEqual([0, -50, 50, -90, 90, -140, 140]);
  });
});

describe("listening", () => {
  it("moves the upmix between speakers and headphones and keeps the knobs", () => {
    const hp = withListenOn({ ...UPMIX_DEFAULT, surroundLevel: 0.8, layout: "7.1" }, "headphones");
    expect(hp).toMatchObject({ kind: "virtualSurround", surroundLevel: 0.8, layout: "7.1" });
    expect(hp).not.toHaveProperty("lfe");
    expect(withListenOn(hp, "speakers")).toMatchObject({ kind: "upmix", surroundLevel: 0.8, lfe: false });
  });
  it("applies solo before mute", () => {
    expect(heard(MONITOR_OFF, 3)).toBe(true);
    expect(heard({ check: "off", solo: 0b10, mute: 0 }, 0)).toBe(false);
    expect(heard({ check: "off", solo: 0b10, mute: 0b10 }, 1)).toBe(false);
  });
});

describe("the stereo image", () => {
  const wave = Array.from({ length: 512 }, (_, i) => Math.sin(i / 7));
  it("reads mono as no width and no loss", () => {
    expect(stereoImage(wave, wave)).toEqual({ widthPct: 0, monoLossDb: 0, monoSafe: true });
  });
  it("flags material that cancels in mono", () => {
    expect(stereoImage(wave, wave.map((v) => -v))?.monoSafe).toBe(false);
  });
  it("says nothing about silence", () => {
    expect(stereoImage([0, 0], [0, 0])).toBeNull();
  });
});
