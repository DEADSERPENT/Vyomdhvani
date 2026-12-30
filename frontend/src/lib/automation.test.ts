import { describe, expect, it } from "vitest";
import rust from "../../../crates/session-model/src/automation.rs?raw";
import { autoParams, laneV, laneY, STRIP_PARAMS } from "./automation";
import { defaultStrip, laneValue, type StudioDoc, type StudioTrack } from "./studio";

const track = (over: Partial<StudioTrack>): StudioTrack => ({ id: "t", name: "T", kind: "audio", channels: 2, gainDb: 0, pan: 0, mute: false, solo: false, colour: null, output: null, sends: [], clips: [], ...over });
const doc = (...tracks: StudioTrack[]) => ({ tracks }) as unknown as StudioDoc;

describe("what can be automated", () => {
  it("is the list the host has, with the same ranges", () => {
    const host = [...rust.matchAll(/^ {4}(lin|log)\(\s*("[^"]+"|INPUT|BALANCE),\s*(-?[\d.]+),\s*(-?[\d.]+)/gm)].map(([, k, n, lo, hi]) => ({ name: n === "INPUT" ? "fx.input" : n === "BALANCE" ? "fx.balance" : n.slice(1, -1), min: Number(lo), max: Number(hi), log: k === "log" }));
    expect(host.length).toBeGreaterThan(30);
    expect(STRIP_PARAMS.map(({ name, min, max, log }) => ({ name, min, max, log }))).toEqual(host);
  });

  it("follows the channel: its sends, its kind, and what is switched off", () => {
    const strip = defaultStrip();
    strip.eq.enabled = true;
    const t = track({ sends: [{ target: "b", gainDb: -6, preFader: false }], strip });
    const list = autoParams(doc(t, track({ id: "b", name: "Verb", kind: "bus" })), t);
    expect(list.find((q) => q.name === "send.b")).toMatchObject({ label: "Send to Verb", value: -6 });
    expect(list.find((q) => q.name === "fx.eq.2.gain")?.off).toBe(false);
    expect(list.find((q) => q.name === "fx.eq.lowCut")?.off).toBe(true);
    expect(list.find((q) => q.name === "fx.comp.mix")?.off).toBe(true);
    expect(list.some((q) => q.name === "fx.eq.1.q")).toBe(false);
    const master = track({ kind: "master" });
    expect(autoParams(doc(master), master).filter((q) => q.group === "Channel").map((q) => q.name)).toEqual(["gain"]);
  });

  it("goes from value to place in the lane and back", () => {
    const t = track({});
    for (const q of autoParams(doc(t), t)) {
      expect(laneY(q, q.min)).toBeCloseTo(0, 9);
      expect(laneY(q, q.max)).toBeCloseTo(1, 9);
      for (const y of [0, 0.3, 0.8, 1]) { const v = laneV(q, y); expect(Math.abs(laneV(q, laneY(q, v)) - v)).toBeLessThanOrEqual(q.step + 1e-9); expect(v).toBeGreaterThanOrEqual(q.min); expect(v).toBeLessThanOrEqual(q.max); }
    }
  });

  it("sweeps a frequency by octaves", () => {
    const pts = [{ frame: 0, value: 100, curve: "linear" as const }, { frame: 1000, value: 1600, curve: "linear" as const }];
    expect(laneValue(pts, 500, true)).toBeCloseTo(400, 6);
    expect(laneValue(pts, 500)).toBeCloseTo(850, 6);
  });
});
