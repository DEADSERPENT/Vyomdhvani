// Recording automation: a control moved while the timeline plays writes its lane, and every control with a lane follows it.
//
// Read follows the lanes. Touch writes from the press to the release and then goes back to what was there. Latch writes on from the
// first move until playback stops. While a hand holds a setting the engine plays the hand and not the lane.
import { bridge } from "../services/audioBridge";
import { autoParams, laneRange, laneY, type AutoParam } from "./automation";
import { actions, notify, store, useStore, type State } from "./store";
import { groupsOf, laneValue, type LanePoint, type StudioDoc } from "./studio";

export type AutoMode = "read" | "touch" | "latch";
export const AUTO_MODES: { id: AutoMode; name: string; hint: string }[] = [
  { id: "read", name: "Read", hint: "Controls follow their automation" },
  { id: "touch", name: "Touch", hint: "Moves are recorded while you hold a control, then it goes back" },
  { id: "latch", name: "Latch", hint: "Moves are recorded from the first touch until playback stops" },
];

const keyOf = (track: string, param: string) => `${track}|${param}`;

/** The fewest points that stay within a share of the travel of every one of `pts` (Ramer, Douglas and Peucker). */
export function thin(pts: LanePoint[], q: AutoParam, by = 0.004): LanePoint[] {
  const keep = new Set([0, pts.length - 1]), todo: [number, number][] = [[0, pts.length - 1]];
  while (todo.length) {
    const [a, b] = todo.pop()!;
    let worst = by, at = -1;
    for (let i = a + 1; i < b; i++) {
      const d = Math.abs(laneY(q, laneValue([pts[a], pts[b]], pts[i].frame, q.log)) - laneY(q, pts[i].value));
      if (d > worst) { worst = d; at = i; }
    }
    if (at > 0) { keep.add(at); todo.push([a, at], [at, b]); }
  }
  return pts.filter((_, i) => keep.has(i));
}

/** Points of a smooth part between two frames: straight pieces, since half of a smooth curve is not a smooth curve. */
function piece(pts: LanePoint[], from: number, to: number, log: boolean): LanePoint[] {
  const n = 12;
  return Array.from({ length: n + 1 }, (_, i) => Math.round(from + ((to - from) * i) / n)).map((frame) => ({ frame, value: laneValue(pts, frame, log), curve: "linear" as const }));
}

/**
 * A lane with one pass written over it. `moves` are the moves from the first touch on, `end` is where the hand let go, `back` the frames
 * it takes to come back. Outside the pass the lane gives what it gave.
 */
export function writePass(old: LanePoint[], q: AutoParam, moves: LanePoint[], end: number, back: number): LanePoint[] {
  const step = q.name === "mute", curve = step ? "step" as const : "linear" as const;
  const start = moves[0].frame;
  const was = (frame: number) => (old.length ? laneValue(old, frame, q.log) : q.value);
  // one value for each frame, and the value held at the end
  const said: LanePoint[] = [];
  for (const m of moves) {
    const p = { frame: Math.min(m.frame, end), value: m.value, curve };
    // held still until the next move, not sliding towards it
    const last = said[said.length - 1];
    if (last && !step && p.frame - last.frame > 4800 && p.value !== last.value) said.push({ ...last, frame: p.frame - 480 });
    if (last && last.frame === p.frame) said[said.length - 1] = p; else said.push(p);
  }
  if (said[said.length - 1].frame < end && !step) said.push({ ...said[said.length - 1], frame: end });
  const body = step ? said.filter((p, i) => i === 0 || p.value !== said[i - 1].value) : thin(said, q);
  const lead = step ? 0 : Math.min(start, 240);
  const before = old.filter((p) => p.frame < start - lead), after = old.filter((p) => p.frame > end + back);
  const out = [...before];
  const a = before[before.length - 1];
  if (a && a.curve === "smooth" && old.some((p) => p.frame > a.frame)) out.splice(-1, 1, ...piece(old, a.frame, start - lead, q.log));
  else if (start > 0 && !step) out.push({ frame: start - lead, value: was(start - lead), curve: "linear" });
  else if (start > 0 && !before.length) out.push({ frame: 0, value: was(0), curve });
  out.push(...body);
  const from = end + back, b = after[0], under = old.filter((p) => p.frame <= from).pop();
  if (b && under?.curve === "smooth") out.push(...piece(old, from, b.frame, q.log).slice(0, -1));
  else out.push({ frame: from, value: was(from), curve: step ? "step" : under?.curve ?? "linear" });
  out.push(...after);
  // a point at the same frame counts once, the later one said
  return out.filter((p, i) => out[i + 1]?.frame !== p.frame).map((p) => ({ ...p, frame: Math.max(0, Math.round(p.frame)) }));
}

// ---------------------------------------------------------------------------------------------- following

const playingNow = (s: State) => s.track?.path === "Timeline" && s.status?.state === "playing";
export const playheadOf = (s: State) => (s.track?.path === "Timeline" && s.status ? Math.round(s.status.positionSecs * (s.studio?.sampleRate ?? 48_000)) : s.studioCursor);
const laneOf = (doc: StudioDoc | null, track: string, param: string) => doc?.automation.find((l) => l.target.track === track && l.target.param === param);
const LOG = /^fx\.(gate\.(attack|release)|eq\.(lowCut|\d\.(freq|q))|comp\.(attack|release)|reverb\.decay|limiter\.release)$/;

/** What a control shows: the hand on it, else its lane at the playhead, else where it is set. */
export function useAuto(track: string, param: string, value: number, log = LOG.test(param)): number {
  return useStore((s) => {
    const held = s.rides[keyOf(track, param)];
    if (held !== undefined) return held;
    const l = laneOf(s.studio, track, param);
    return l?.points.length ? Math.round(laneValue(l.points, playheadOf(s), log) * 1e3) / 1e3 : value;
  });
}
/** What automation has the levels of a track's sends at now, by bus; a send without a lane is not in it. */
export function useSendLevels(track: string): Record<string, number> {
  const said = useStore((s) => JSON.stringify(Object.fromEntries((s.studio?.automation ?? []).filter((l) => l.target.track === track && l.target.param.startsWith("send.") && l.points.length)
    .map((l) => [l.target.param.slice(5), s.rides[keyOf(track, l.target.param)] ?? Math.round(laneValue(l.points, playheadOf(s)) * 10) / 10]))));
  return JSON.parse(said) as Record<string, number>;
}
export const useHasLane = (track: string, param: string) => useStore((s) => !!laneOf(s.studio, track, param)?.points.length);

// ---------------------------------------------------------------------------------------------- recording

interface Pass { track: string; param: string; q: AutoParam; moves: LanePoint[]; last: number; latched: boolean; single: boolean; at: number }
const passes = new Map<string, Pass>();
let down = false, timer = 0, told = 0;

const setRides = () => store.set({ rides: Object.fromEntries([...passes].map(([k, p]) => [k, p.moves[p.moves.length - 1].value])) });

function begin(s: State, track: string, param: string, value: number, frame: number): Pass | null {
  const t = s.studio?.tracks.find((x) => x.id === track);
  const q = t && autoParams(s.studio!, t).find((x) => x.name === param);
  if (!q) return null;
  const playing = playingNow(s);
  return { track, param, q, moves: [{ frame, value, curve: "linear" }], last: frame, latched: playing && (s.autoMode === "latch" || param === "mute"), single: !playing, at: performance.now() };
}

async function finish(which: Pass[]) {
  const doc = store.get().studio;
  if (!which.length || !doc) return;
  for (const p of which) passes.delete(keyOf(p.track, p.param));
  const lanes = which.map((p) => {
    const old = laneOf(doc, p.track, p.param)?.points ?? [];
    const last = p.moves[p.moves.length - 1];
    // with the timeline stopped a move sets the point at the playhead
    const points = p.single
      ? [...old.filter((x) => x.frame !== last.frame), { frame: last.frame, value: last.value, curve: old.filter((x) => x.frame <= last.frame).pop()?.curve ?? (p.param === "mute" ? "step" as const : "linear" as const) }].sort((a, b) => a.frame - b.frame)
      : writePass(old, p.q, p.moves, Math.max(p.last, last.frame), p.param === "mute" ? 1 : Math.round(doc.sampleRate * 0.1));
    return { track: p.track, param: p.param, points };
  });
  await actions.studioOp({ op: "lanes", lanes });
  // the lane has it now, so the engine can go back to reading; a control taken up again meanwhile stays held
  await Promise.all(which.filter((p) => !passes.has(keyOf(p.track, p.param))).map((p) => bridge.studioRide(p.track, p.param, null).catch(() => {})));
  setRides();
}

function tick() {
  const s = store.get(), frame = playheadOf(s), now = performance.now();
  const done: Pass[] = [];
  for (const p of passes.values()) {
    if (p.single) { if (!down && now - p.at > 400) done.push(p); continue; }
    if (!playingNow(s)) { done.push(p); continue; }
    // the playhead went back: a loop came round or a jump was made. What was written ends there and the hand writes on
    if (frame < p.last - 2400) {
      const value = p.moves[p.moves.length - 1].value;
      done.push(p);
      if (p.latched || down) queueMicrotask(() => { const n = begin(store.get(), p.track, p.param, value, frame); if (n) { passes.set(keyOf(p.track, p.param), n); setRides(); run(); } });
      continue;
    }
    p.last = frame;
    if (!p.latched && !down && now - p.at > 400) done.push(p);
  }
  void finish(done);
  if (!passes.size) { window.clearInterval(timer); timer = 0; }
}
const run = () => { if (!timer) timer = window.setInterval(tick, 40); };

/** Follow the hand in a window: a control is held from its press to its release. */
export const ride = {
  listen(win: Window): () => void {
    const press = () => { down = true; };
    const up = () => { down = false; void finish([...passes.values()].filter((p) => !p.latched)); };
    win.addEventListener("pointerdown", press, true);
    win.addEventListener("pointerup", up, true);
    win.addEventListener("pointercancel", up, true);
    return () => { win.removeEventListener("pointerdown", press, true); win.removeEventListener("pointerup", up, true); win.removeEventListener("pointercancel", up, true); };
  },
};
if (typeof window !== "undefined") ride.listen(window);

function move(s: State, track: string, param: string, value: number) {
  const k = keyOf(track, param), frame = playheadOf(s);
  let p = passes.get(k);
  if (p) { p.moves.push({ frame: Math.max(frame, p.last), value, curve: "linear" }); p.at = performance.now(); }
  else { p = begin(s, track, param, value, frame) ?? undefined; if (!p) return; passes.set(k, p); }
  void bridge.studioRide(track, param, value).catch(() => {});
  run();
}

const LINK: Record<string, "level" | "pan" | "mute"> = { gain: "level", pan: "pan", mute: "mute" };
/**
 * A control was moved. True when automation takes the move: it is being recorded, or the control follows a lane. False when it is an
 * ordinary change of the setting.
 */
export function steer(track: string, param: string, value: number): boolean {
  const s = store.get(), lane = !!laneOf(s.studio, track, param)?.points.length;
  const writing = s.autoMode !== "read" && playingNow(s);
  if (!writing && !lane) return false;
  if (s.autoMode === "read") {
    if (performance.now() - told > 4000) { told = performance.now(); notify("This control follows its automation. Choose Touch or Latch to record moves."); }
    return true;
  }
  const doc = s.studio!, t = doc.tracks.find((x) => x.id === track);
  if (!t || !laneRange(t, param)) return false;
  const now = (id: string) => {
    const held = s.rides[keyOf(id, param)], x = doc.tracks.find((y) => y.id === id), l = laneOf(doc, id, param);
    return held ?? (l?.points.length ? laneValue(l.points, playheadOf(s)) : param === "gain" ? x?.gainDb : x?.pan) ?? 0;
  };
  // linked channels write along: level and pan by as much, the rest the same
  const mates = new Set(groupsOf(doc, track).filter(({ g }) => g.kind === "link" && g.links[LINK[param] ?? "strip"] && !param.startsWith("send.")).flatMap(({ g }) => g.members));
  mates.delete(track);
  const by = param === "gain" || param === "pan" ? value - now(track) : null;
  for (const id of mates) {
    const v = by === null ? value : now(id) + by;
    move(s, id, param, param === "pan" ? Math.max(-1, Math.min(1, v)) : param === "gain" ? Math.max(-150, Math.min(24, v)) : v);
  }
  move(s, track, param, value);
  setRides();
  return true;
}
