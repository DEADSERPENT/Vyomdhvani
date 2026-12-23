import { describe, expect, it } from "vitest";
import { describeSignalPath } from "./signalPath";
import type { Device, Mode, Status, Track } from "../services/types";

const track = (o: Partial<Track> = {}): Track => ({
  path: "C:\\a.flac", name: "a.flac", codec: "FLAC", sampleRate: 44100, channels: 2, layout: "stereo", bits: 16, durationSecs: 10,
  outputRate: 48000, outputLayout: "stereo", ...o,
});
const dev = (id: string, name: string, isDefault = false): Device => ({ id, name, isDefault });
const devices = [dev("a", "Realtek Speakers", true), dev("b", "USB DAC")];
const status = (o: Partial<Status> = {}): Status => ({ state: "playing", deviceLost: false, error: null, ...o }) as Status;

describe("describeSignalPath", () => {
  it("separates input, processing, device and output", () => {
    const p = describeSignalPath({ track: track(), status: status(), mode: { kind: "bypass" }, devices, deviceId: null });
    expect(p.input).toBe("stereo · 44.1 kHz");
    expect(p.processing).toBe("Original: stereo → stereo");
    expect(p.device).toBe("Realtek Speakers (Windows default)");
    expect(p.output).toBe("stereo · 2 ch · 48 kHz");
    expect(p.engine).toBe("playing");
    expect(p.warning).toBeNull();
  });

  it("reports the rendered layout and channel count for an upmix", () => {
    const mode: Mode = { kind: "upmix", rearDelayMs: 12, rearHighCutHz: 7500, frontWidth: 1, profile: "clean", centreLevel: 1, surroundLevel: 1, decorrelation: 0.5, lfe: false, layout: "7.1" };
    const p = describeSignalPath({ track: track({ outputLayout: "7.1" }), status: status(), mode, devices, deviceId: "b" });
    expect(p.processing).toBe("Speaker upmix: stereo → 7.1");
    expect(p.output).toContain("8 ch");
    expect(p.device).toBe("USB DAC");
  });

  it("does not present a requested upmix as active when the output is stereo", () => {
    const mode: Mode = { kind: "upmix", rearDelayMs: 12, rearHighCutHz: 7500, frontWidth: 1, profile: "clean", centreLevel: 1, surroundLevel: 1, decorrelation: 0.5, lfe: false, layout: "5.1" };
    const p = describeSignalPath({ track: track({ outputLayout: "stereo" }), status: status(), mode, devices, deviceId: null });
    expect(p.warning).toMatch(/5\.1 upmix requested, but the output is stereo/);
  });

  it("flags a lost device and a pinned device that is no longer listed", () => {
    const lost = describeSignalPath({ track: track(), status: status({ deviceLost: true }), mode: { kind: "bypass" }, devices, deviceId: "b" });
    expect(lost.engine).toBe("stalled");
    expect(lost.warning).toMatch(/removed or reset/);
    const gone = describeSignalPath({ track: track(), status: status(), mode: { kind: "bypass" }, devices, deviceId: "zzz" });
    expect(gone.device).toBe("Selected device unavailable");
  });

  it("is honest with nothing loaded", () => {
    const p = describeSignalPath({ track: null, status: null, mode: { kind: "bypass" }, devices, deviceId: null });
    expect(p.engine).toBe("idle");
    expect(p.input).toBe("No track");
    expect(p.output).toBe("—");
  });
});
