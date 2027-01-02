// Where tracks are in the room, and the listener. Metres as one faces the front: x to the right, y ahead, z up. The names, ranges and
// maths are the host's (`session-model/src/space.rs`); a test compares them.
import { laneValue, type LanePoint, type StudioDoc, type StudioTrack } from "./studio";

export interface Place { x: number; y: number; z: number; size: number; spread: number; facing: number; directivity: number; rolloff: number; doppler: number; air: boolean; headLocked: boolean }
/** Where the listener is, or with `places` where everything is, kept under a name. */
export interface Standing { id: string; name: string; listener: Listener; places?: Record<string, [number, number, number]> }
export interface Listener { x: number; y: number; z: number; yaw: number; pitch: number; roll: number }

export const PLACE: Place = { x: 0, y: 2, z: 0, size: 0, spread: 0, facing: 180, directivity: 0, rolloff: 1, doppler: 0, air: true, headLocked: false };
export const LISTENER: Listener = { x: 0, y: 0, z: 0, yaw: 0, pitch: 0, roll: 0 };
export const MASTER = "master";

const sign = (v: number) => (v < 0 ? "−" : "");
export const metres = (v: number) => `${sign(Number(v.toFixed(1)))}${Math.abs(v).toFixed(1)} m`;
export const degrees = (v: number) => `${sign(Math.round(v))}${Math.abs(Math.round(v))}°`;
const percent = (v: number) => `${Math.round(v * 100)}%`;

/** `min` and `max` are the host's; `low` and `high` are what a knob and a lane show of it. */
export interface SpaceParam { name: string; label: string; min: number; max: number; low: number; high: number; step: number; format: (v: number) => string }
const p = (name: string, label: string, min: number, max: number, step: number, format: (v: number) => string, low = min, high = max): SpaceParam => ({ name, label, min, max, low, high, step, format });

export const OF_PLACE: SpaceParam[] = [
  p("space.x", "Across", -100, 100, 0.01, metres, -10, 10),
  p("space.y", "Ahead", -100, 100, 0.01, metres, -10, 10),
  p("space.z", "Height", -100, 100, 0.01, metres, -10, 10),
  p("space.size", "Size", 0, 50, 0.1, metres, 0, 10),
  p("space.spread", "Spread", 0, 1, 0.01, percent),
  p("space.facing", "Facing", -3600, 3600, 1, degrees, -360, 360),
  p("space.directivity", "Directivity", 0, 1, 0.01, percent),
];
export const OF_LISTENER: SpaceParam[] = [
  p("listener.x", "Across", -100, 100, 0.01, metres, -10, 10),
  p("listener.y", "Ahead", -100, 100, 0.01, metres, -10, 10),
  p("listener.z", "Height", -100, 100, 0.01, metres, -10, 10),
  p("listener.yaw", "Turn", -3600, 3600, 1, degrees, -360, 360),
  p("listener.pitch", "Look up", -90, 90, 1, degrees),
  p("listener.roll", "Lean", -180, 180, 1, degrees),
];

const laneOf = (doc: StudioDoc, track: string, param: string) => doc.automation.find((l) => l.target.track === track && l.target.param === param && l.points.length);
const at = (doc: StudioDoc, rides: Record<string, number>, track: string, param: string, frame: number, still: number) => {
  const held = rides[`${track}|${param}`], lane = laneOf(doc, track, param);
  return held ?? (lane ? laneValue(lane.points, frame) : still);
};

/** A place as its lanes, or a hand on it, have it at a frame. */
export function placeAt(doc: StudioDoc, t: StudioTrack, frame: number, rides: Record<string, number> = {}): Place {
  const out = { ...PLACE, ...t.place };
  for (const q of OF_PLACE) { const k = q.name.slice(6) as "x"; out[k] = at(doc, rides, t.id, q.name, frame, out[k]); }
  return out;
}
const masterOf = (doc: StudioDoc) => doc.tracks.find((t) => t.kind === "master")?.id ?? MASTER;
export function listenerAt(doc: StudioDoc, frame: number, rides: Record<string, number> = {}): Listener {
  const out = { ...LISTENER, ...doc.listener };
  for (const q of OF_LISTENER) { const k = q.name.slice(9) as "x"; out[k] = at(doc, rides, masterOf(doc), q.name, frame, out[k]); }
  return out;
}

/** The direction and distance a listener hears a place from. */
export function heard(o: Place, l: Listener): { azimuth: number; elevation: number; distance: number } {
  let v = [o.x, o.y, o.z];
  if (!o.headLocked) {
    v = [o.x - l.x, o.y - l.y, o.z - l.z];
    const turn = (a: number, b: number, deg: number) => { const s = Math.sin((deg * Math.PI) / 180), c = Math.cos((deg * Math.PI) / 180); return [a * c - b * s, a * s + b * c]; };
    [v[0], v[1]] = turn(v[0], v[1], l.yaw);
    [v[2], v[1]] = turn(v[2], v[1], l.pitch);
    [v[0], v[2]] = turn(v[0], v[2], l.roll);
  }
  const level = Math.hypot(v[0], v[1]), distance = Math.hypot(level, v[2]), deg = 180 / Math.PI;
  return { azimuth: level < 1e-9 ? 0 : Math.atan2(v[0], v[1]) * deg, elevation: distance < 1e-9 ? 0 : Math.atan2(v[2], level) * deg, distance };
}

/** Where something stands at each of its points, for drawing the way it goes; empty when it does not move. */
export function wayOf(doc: StudioDoc, t: StudioTrack): { frame: number; x: number; y: number; z: number }[] {
  const lanes = ["x", "y", "z"].map((k) => laneOf(doc, t.id, `space.${k}`)).filter((l) => !!l);
  if (!lanes.length) return [];
  const frames = [...new Set(lanes.flatMap((l) => l.points.map((q) => q.frame)))].sort((a, b) => a - b);
  const out: { frame: number; x: number; y: number; z: number }[] = [];
  frames.forEach((f, i) => {
    // between points that are far apart a smooth lane bends
    const next = frames[i + 1], n = next === undefined ? 1 : Math.min(8, Math.max(1, Math.round(400 / frames.length)));
    for (let k = 0; k < n; k++) { const frame = next === undefined ? f : Math.round(f + ((next - f) * k) / n); const q = placeAt(doc, t, frame); out.push({ frame, x: q.x, y: q.y, z: q.z }); }
  });
  return out;
}

export type PathLanes = { track: string; param: string; points: LanePoint[] }[];

/** New points over a range; what a lane has outside it stays. */
function over(doc: StudioDoc, track: string, param: string, points: { frame: number; value: number }[]): LanePoint[] {
  const old = laneOf(doc, track, param)?.points ?? [], from = points[0].frame, to = points[points.length - 1].frame;
  const line = points.map((q) => ({ frame: Math.round(q.frame), value: Math.round(q.value * 1e4) / 1e4, curve: "linear" as const }));
  return [...old.filter((q) => q.frame < from), ...line, ...old.filter((q) => q.frame > to)];
}

export interface Orbit { secs: number; clockwise: boolean; rise: number }
/** Round the middle from where it stands, at the distance it has, over a range. `rise` is how much higher it ends. */
export function orbit(doc: StudioDoc, t: StudioTrack, from: number, to: number, o: Orbit): PathLanes {
  const s = placeAt(doc, t, from), r = Math.max(0.5, Math.hypot(s.x, s.y)), a0 = Math.atan2(s.x, s.y);
  const turns = (to - from) / (o.secs * doc.sampleRate), n = Math.max(2, Math.min(4000, Math.ceil(turns * 48)));
  const pts = Array.from({ length: n + 1 }, (_, i) => ({ frame: from + ((to - from) * i) / n, a: a0 + (o.clockwise ? 1 : -1) * turns * 2 * Math.PI * (i / n), up: s.z + (o.rise * i) / n }));
  const lanes: PathLanes = [
    { track: t.id, param: "space.x", points: over(doc, t.id, "space.x", pts.map((q) => ({ frame: q.frame, value: r * Math.sin(q.a) }))) },
    { track: t.id, param: "space.y", points: over(doc, t.id, "space.y", pts.map((q) => ({ frame: q.frame, value: r * Math.cos(q.a) }))) },
  ];
  if (o.rise) lanes.push({ track: t.id, param: "space.z", points: over(doc, t.id, "space.z", [{ frame: from, value: s.z }, { frame: to, value: s.z + o.rise }]) });
  return lanes;
}

/** The whole room turns around the listener over a range, which is the listener turning the other way. What stays with the head does not. */
export function spin(doc: StudioDoc, from: number, to: number, o: Omit<Orbit, "rise">): PathLanes {
  const turn = o.secs * doc.sampleRate, way = o.clockwise ? -360 : 360, still = listenerAt(doc, from).yaw;
  const pts = [{ frame: from, value: still }];
  // each turn begins at its first angle again, so that it can go on for as long as the work does
  for (let f = from + turn; f < to - 1; f += turn) pts.push({ frame: f - 1, value: still + way * (1 - 1 / turn) }, { frame: f, value: still });
  const last = pts[pts.length - 1].frame;
  pts.push({ frame: to, value: still + (way * (to - last)) / turn });
  return [{ track: masterOf(doc), param: "listener.yaw", points: over(doc, masterOf(doc), "listener.yaw", pts) }];
}

/** A line drawn by hand, walked over a range as it was drawn: slowly where the hand was slow. Few points, never more than 2 cm off. */
export function drawn(doc: StudioDoc, t: StudioTrack, from: number, to: number, hand: { at: number; x: number; y: number }[]): PathLanes {
  const span = Math.max(1, hand[hand.length - 1].at - hand[0].at);
  const pts = hand.map((h) => ({ at: (h.at - hand[0].at) / span, x: h.x, y: h.y })).filter((h, i, all) => i === 0 || h.at > all[i - 1].at);
  const keep = new Set([0, pts.length - 1]), todo: [number, number][] = [[0, pts.length - 1]];
  while (todo.length) {
    const [a, b] = todo.pop()!;
    let worst = 0.02, at = -1;
    for (let i = a + 1; i < b; i++) {
      const k = (pts[i].at - pts[a].at) / (pts[b].at - pts[a].at);
      const d = Math.hypot(pts[a].x + (pts[b].x - pts[a].x) * k - pts[i].x, pts[a].y + (pts[b].y - pts[a].y) * k - pts[i].y);
      if (d > worst) { worst = d; at = i; }
    }
    if (at > 0) { keep.add(at); todo.push([a, at], [at, b]); }
  }
  const line = pts.filter((_, i) => keep.has(i)).map((h) => ({ frame: Math.round(from + (to - from) * h.at), x: h.x, y: h.y })).filter((h, i, all) => i === 0 || h.frame > all[i - 1].frame);
  return (["x", "y"] as const).map((k) => ({ track: t.id, param: `space.${k}`, points: over(doc, t.id, `space.${k}`, line.map((h) => ({ frame: h.frame, value: h[k] }))) }));
}

/** The stretch a path is made for: the loop range when there is one, else the whole work. */
export const stretchOf = (doc: StudioDoc): [number, number] => doc.loopRange ?? [0, Math.max(doc.end, doc.sampleRate)];
