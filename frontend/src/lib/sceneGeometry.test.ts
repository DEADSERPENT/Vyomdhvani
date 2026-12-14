import { describe, expect, it } from "vitest";
import {
  azimuthOf, angleTicks, customSpeakerInfo, EAR_HEIGHT_M, levelFromDb, polar, seeded, speakerInfo, SPEAKER_RADIUS_M, yawToFaceOrigin,
} from "./sceneGeometry";

describe("speaker placement matches the engine's spatial model", () => {
  it("uses the BS.775 angles for 5.1 and 7.1 (same as crates/audio-spatial)", () => {
    expect(["FL", "FR", "FC", "BL", "BR"].map((n) => azimuthOf(n, "5.1"))).toEqual([-30, 30, 0, -110, 110]);
    expect(["FL", "FR", "FC", "BL", "BR", "SL", "SR"].map((n) => azimuthOf(n, "7.1"))).toEqual([-30, 30, 0, -150, 150, -90, 90]);
  });

  it("puts the front centre straight ahead (-z) and the right side on +x", () => {
    const [fx, , fz] = speakerInfo("FC", "5.1").position;
    expect(fx).toBeCloseTo(0);
    expect(fz).toBeCloseTo(-SPEAKER_RADIUS_M);
    const [rx, , rz] = polar(90, 2);
    expect(rx).toBeCloseTo(2);
    expect(rz).toBeCloseTo(0);
  });

  it("reports distance, a small downward elevation toward the ears, and the Windows mask bit", () => {
    const fl = speakerInfo("FL", "5.1");
    expect(fl.distanceM).toBe(SPEAKER_RADIUS_M);
    expect(fl.elevationDeg).toBeLessThan(0);
    expect(fl.elevationDeg).toBeGreaterThan(-20);
    expect(fl.maskBit).toBe(0x1);
    expect(speakerInfo("SR", "7.1").maskBit).toBe(0x400);
  });

  it("treats the LFE as directionless, placed near the listener for show", () => {
    const lfe = speakerInfo("LFE", "5.1");
    expect(lfe.directional).toBe(false);
    expect(lfe.distanceM).toBeLessThan(SPEAKER_RADIUS_M);
    expect(lfe.maskBit).toBe(0x8);
  });

  it("turns each speaker to face the listener", () => {
    // A speaker straight ahead (z = -3) faces +z toward the origin: yaw 0.
    expect(yawToFaceOrigin([0, 1, -3])).toBeCloseTo(0);
    // A speaker on the right (x = +3) must face -x: model front +z rotated by -90 degrees.
    expect(yawToFaceOrigin([3, 1, 0])).toBeCloseTo(-Math.PI / 2);
    // Directly behind (z = +3) faces -z: yaw 180 degrees.
    expect(Math.abs(yawToFaceOrigin([0, 1, 3]))).toBeCloseTo(Math.PI);
  });
});

describe("levelFromDb", () => {
  it("maps -54 dB to 0 and 0 dB to 1 and clamps", () => {
    expect(levelFromDb(-54)).toBe(0);
    expect(levelFromDb(0)).toBe(1);
    expect(levelFromDb(-27)).toBeCloseTo(0.5);
    expect(levelFromDb(-120)).toBe(0);
    expect(levelFromDb(6)).toBe(1);
  });
});

describe("helpers", () => {
  it("seeded generator is deterministic and in [0, 1)", () => {
    const a = seeded(5), b = seeded(5);
    for (let i = 0; i < 20; i++) {
      const v = a();
      expect(v).toBe(b());
      expect(v).toBeGreaterThanOrEqual(0);
      expect(v).toBeLessThan(1);
    }
  });

  it("makes angle ticks every 30 degrees", () => {
    expect(angleTicks()).toHaveLength(12);
    expect(angleTicks(90)).toEqual([0, 90, 180, 270]);
  });
});

describe("customSpeakerInfo", () => {
  it("places a custom speaker relative to the ears, like the standard speakers", () => {
    const fl = customSpeakerInfo({ name: "FL", azimuthDeg: -30, elevationDeg: 0, distanceM: 3, kind: "full", output: 0 });
    const std = speakerInfo("FL", "5.1");
    expect(fl.position[0]).toBeCloseTo(std.position[0], 6);
    expect(fl.position[2]).toBeCloseTo(std.position[2], 6);
    expect(fl.position[1]).toBeCloseTo(EAR_HEIGHT_M, 6); // ear height for a zero-elevation speaker
    const top = customSpeakerInfo({ name: "T", azimuthDeg: 0, elevationDeg: 90, distanceM: 2, kind: "height", output: 3 });
    expect(top.position[1]).toBeCloseTo(EAR_HEIGHT_M + 2, 6);
    expect(top.output).toBe(3);
  });

  it("marks subwoofers as directionless", () => {
    const s = customSpeakerInfo({ name: "SUB", azimuthDeg: 0, elevationDeg: 0, distanceM: 1.5, kind: "sub", output: 11 });
    expect(s.directional).toBe(false);
    expect(s.role).toBe("Subwoofer");
    expect(s.position[1]).toBeCloseTo(0.28, 6); // subwoofers sit on the floor
  });
});
