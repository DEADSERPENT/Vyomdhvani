import { describe, expect, it } from "vitest";
import rust from "../../../crates/session-model/src/space.rs?raw";
import { autoParams, laneRange } from "./automation";
import { drawn, heard, LISTENER, listenerAt, OF_LISTENER, OF_PLACE, orbit, PLACE, placeAt, spin, wayOf } from "./space";
import type { StudioDoc, StudioTrack } from "./studio";

const track = (over: Partial<StudioTrack> = {}): StudioTrack => ({ id: "t", name: "T", kind: "audio", channels: 2, gainDb: 0, pan: 0, mute: false, solo: false, colour: null, output: null, sends: [], clips: [], place: { ...PLACE }, ...over });
const doc = (t: StudioTrack, lanes: { track: string; param: string; points: unknown[] }[] = []) => ({ sampleRate: 48_000, tracks: [t], end: 480_000, loopRange: null, automation: lanes.map((l) => ({ target: { track: l.track, param: l.param }, points: l.points })) }) as unknown as StudioDoc;

describe("the room", () => {
  it("has the host's numbers and ranges", () => {
    const num = (v: string) => (v === "FAR" ? 100 : v === "-FAR" ? -100 : Number(v));
    const host = [...rust.matchAll(/Move \{\s*name: "([^"]+)",\s*min: ([-\w.]+),\s*max: ([-\w.]+),/g)].map(([, name, a, b]) => ({ name, min: num(a), max: num(b) }));
    expect(host).toHaveLength(13);
    expect([...OF_PLACE, ...OF_LISTENER].map(({ name, min, max }) => ({ name, min, max }))).toEqual(host);
    const set = /impl Default for Place[\s\S]*?Self \{([\s\S]*?)\}/.exec(rust)![1];
    for (const [k, v] of Object.entries(PLACE)) expect(set).toMatch(new RegExp(`${k.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`)}: ${typeof v === "number" ? v.toFixed(1) : v}`));
  });

  it("is heard as the host hears it", () => {
    const at = (x: number, y: number, z: number, l = {}) => heard({ ...PLACE, x, y, z }, { ...LISTENER, ...l });
    expect(at(3, 0, 0)).toMatchObject({ azimuth: 90, elevation: 0, distance: 3 });
    expect(at(0, 1, 1).elevation).toBeCloseTo(45);
    expect(at(0, 2, 0, { yaw: 90 }).azimuth).toBeCloseTo(-90);
    expect(at(0, 2, 0, { pitch: 90 }).elevation).toBeCloseTo(-90);
    expect(at(0, 0, 1, { roll: 90 }).azimuth).toBeCloseTo(-90);
    expect(heard({ ...PLACE, headLocked: true }, { ...LISTENER, yaw: 90 }).azimuth).toBe(0);
  });

  it("can be automated only for what is in it, and pan only for what is not", () => {
    const names = (t: StudioTrack) => autoParams(doc(t), t).map((q) => q.name);
    expect(names(track())).toContain("space.x");
    expect(names(track())).not.toContain("pan");
    expect(names(track({ place: null }))).toContain("pan");
    expect(laneRange(track({ place: null }), "space.x")).toBeNull();
    expect(laneRange(track({ kind: "master", place: null }), "listener.yaw")).toEqual([-3600, 3600]);
  });

  it("orbits at the distance it has, as often as asked, and keeps what is outside the stretch", () => {
    const t = track({ place: { ...PLACE, x: 3, y: 0 } });
    const before = { frame: 0, value: 3, curve: "linear" }, after = { frame: 470_000, value: -7, curve: "linear" };
    const d = doc(t, [{ track: "t", param: "space.x", points: [before, after] }]);
    const flat = doc(t, orbit(doc(t), t, 48_000, 240_000, { secs: 4, clockwise: true, rise: 1 }));
    for (let f = 48_000; f <= 240_000; f += 7_000) { const p = placeAt(flat, t, f); expect(Math.hypot(p.x, p.y)).toBeCloseTo(3, 1); }
    // from the right, clockwise, a quarter of a turn on it is behind
    expect(placeAt(flat, t, 96_000).y).toBeCloseTo(-3, 2);
    expect(placeAt(flat, t, 240_000)).toMatchObject({ z: 1 });
    expect(placeAt(flat, t, 240_000).x).toBeCloseTo(3, 3);
    const kept = orbit(d, t, 48_000, 240_000, { secs: 4, clockwise: false, rise: 0 })[0].points;
    expect(kept[0]).toEqual(before);
    expect(kept[kept.length - 1]).toEqual(after);
    expect(wayOf(flat, t).length).toBeGreaterThan(40);
    expect(wayOf(doc(t), t)).toEqual([]);
  });

  it("turns the whole room for as long as the work is, and leaves what stays with the head", () => {
    const t = track({ place: { ...PLACE, x: 0, y: 2 } }), m = track({ id: "master", kind: "master", place: null });
    const base = doc(t);
    base.tracks.push(m);
    const long = 48_000 * 600, lanes = spin(base, 0, long, { secs: 8, clockwise: true });
    const d = { ...base, automation: lanes.map(({ track, param, points }) => ({ target: { track, param }, points })) };
    for (const l of lanes[0].points) expect(Math.abs(l.value)).toBeLessThanOrEqual(3600);
    const az = (secs: number, place = PLACE) => heard(place, listenerAt(d, secs * 48_000)).azimuth;
    // clockwise: from the front to the right, and the same in every turn
    for (const turn of [0, 1, 40, 74]) { expect(az(turn * 8 + 2)).toBeCloseTo(90, 1); expect(az(turn * 8 + 6)).toBeCloseTo(-90, 1); }
    expect(az(2, { ...PLACE, headLocked: true })).toBe(0);
    for (const l of lanes) l.points.forEach((q, i) => { if (i) expect(q.frame).toBeGreaterThan(l.points[i - 1].frame); });
  });

  it("follows a line drawn by hand, in few points and in order", () => {
    const t = track(), hand = Array.from({ length: 200 }, (_, i) => ({ at: 1000 + i * 8, x: i / 50, y: i < 100 ? 0 : (i - 100) / 50 }));
    const lanes = drawn(doc(t), t, 0, 96_000, hand);
    expect(lanes[0].points.length).toBeLessThan(6);
    const d = doc(t, lanes);
    for (let i = 0; i < 200; i += 9) { const p = placeAt(d, t, (96_000 * i) / 199); expect(Math.abs(p.x - hand[i].x)).toBeLessThan(0.03); expect(Math.abs(p.y - hand[i].y)).toBeLessThan(0.03); }
    for (const l of lanes) l.points.forEach((q, i) => { if (i) expect(q.frame).toBeGreaterThan(l.points[i - 1].frame); });
    // pen down and up with the events all at one moment
    expect(() => drawn(doc(t), t, 0, 96_000, hand.slice(0, 5).map((h) => ({ ...h, at: 5 })))).not.toThrow();
  });
});
