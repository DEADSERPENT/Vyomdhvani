// The production studio (M2): the shapes the application sends, and the pure helpers the timeline is drawn and edited with.
// Times are frames at the session rate. Nothing here talks to the engine.

export interface StudioClip {
  id: string;
  media: string;
  start: number;
  offset: number;
  length: number;
  gainDb: number;
  fadeIn: number;
  fadeOut: number;
  mute: boolean;
  /** Played backwards: the clip starts at the end of its part of the audio. */
  reversed?: boolean;
}

export interface StudioTrack {
  id: string;
  name: string;
  kind: "audio" | "bus" | "master";
  channels: number;
  gainDb: number;
  pan: number;
  mute: boolean;
  solo: boolean;
  colour: string | null;
  /** The bus this track goes to; null is the master. */
  output: string | null;
  /** The bus whose folder this track is in; the audio still goes where its output says. */
  folder?: string | null;
  sends: StudioSend[];
  /** What happens before the fader; left out while it is at its defaults. */
  strip?: StudioStrip;
  /** Set while the track is frozen: it plays its worked-out sound and cannot be changed. */
  frozen?: string | null;
  /** Where it is in the room. Without one it is in the stereo field, where its pan has it. */
  place?: Place | null;
  clips: StudioClip[];
}

import type { RackInsert } from "./effects";
import type { Listener, Place, Standing } from "./space";
import type { Modulator } from "./modulation";
import { patternSecs, type Recipe } from "./instruments";

export interface StripBand { shape: "bell" | "lowShelf" | "highShelf"; freq: number; gainDb: number; q: number }

/** A channel strip, in the order the signal takes. The `key` of the gate and the compressor is the channel they answer to; null is the strip's own signal. */
export interface StudioStrip {
  inputGainDb: number;
  balance: number;
  gate: { enabled: boolean; thresholdDb: number; rangeDb: number; attackMs: number; holdMs: number; releaseMs: number; key: string | null };
  eq: { enabled: boolean; lowCut: boolean; lowCutHz: number; bands: StripBand[] };
  comp: { enabled: boolean; thresholdDb: number; ratio: number; attackMs: number; releaseMs: number; kneeDb: number; makeupDb: number; mix: number; key: string | null };
  /** Effects between the compressor and the delay, in the order the signal takes. Not there when there are none. */
  rack?: RackInsert[];
  delay: { enabled: boolean; timeMs: number; feedback: number; pingPong: boolean; mix: number };
  reverb: { enabled: boolean; decaySecs: number; damping: number; predelayMs: number; early: number; mix: number };
  limiter: { enabled: boolean; ceilingDb: number; releaseMs: number };
  /** What moves settings of this strip by itself. Not there when there is nothing. */
  mods?: Modulator[];
  /** The preset the strip came from. */
  preset?: string | null;
}

/** The same defaults as the host's `Strip`. */
export const defaultStrip = (): StudioStrip => ({
  inputGainDb: 0,
  balance: 0,
  gate: { enabled: false, thresholdDb: -50, rangeDb: -40, attackMs: 1, holdMs: 50, releaseMs: 150, key: null },
  eq: {
    enabled: false, lowCut: false, lowCutHz: 80,
    bands: [
      { shape: "lowShelf", freq: 100, gainDb: 0, q: 0.7 }, { shape: "bell", freq: 400, gainDb: 0, q: 1 },
      { shape: "bell", freq: 2500, gainDb: 0, q: 1 }, { shape: "highShelf", freq: 8000, gainDb: 0, q: 0.7 },
    ],
  },
  comp: { enabled: false, thresholdDb: -18, ratio: 3, attackMs: 10, releaseMs: 120, kneeDb: 6, makeupDb: 0, mix: 1, key: null },
  delay: { enabled: false, timeMs: 375, feedback: 0.35, pingPong: false, mix: 0.25 },
  reverb: { enabled: false, decaySecs: 1.8, damping: 0.5, predelayMs: 20, early: 0.5, mix: 0.25 },
  limiter: { enabled: false, ceilingDb: -1, releaseMs: 100 },
});

/** Switch a section of a strip. A delay or reverb first switched on on a bus gives only its effect: the tracks bring the dry sound. */
export const switchSection = (s: StudioStrip, id: "gate" | "eq" | "comp" | "delay" | "reverb" | "limiter", on: boolean, bus: boolean): StudioStrip => {
  const first = on && bus && (id === "delay" || id === "reverb") && JSON.stringify(s[id]) === JSON.stringify(defaultStrip()[id]);
  return { ...s, [id]: { ...s[id], enabled: on, ...(first ? { mix: 1 } : {}) } };
};

/** Drop the last bits a drag leaves behind, so a value put back to its default is the default. */
export const cleanStrip = (s: StudioStrip): StudioStrip => JSON.parse(JSON.stringify(s), (_, v) => (typeof v === "number" ? Math.round(v * 1e4) / 1e4 : v));

/** A channel and every channel its signal ends up in, by outputs, sends and keys. Feeding it from any of those would be a loop. */
export function reachedFrom(doc: StudioDoc, id: string): Set<string> {
  const reached = new Set([id]);
  for (let size = 0; size !== reached.size; ) {
    size = reached.size;
    for (const t of doc.tracks) {
      if (reached.has(t.id)) { if (t.output) reached.add(t.output); for (const s of t.sends) reached.add(s.target); }
      if ([t.strip?.gate.key, t.strip?.comp.key, ...(t.strip?.rack ?? []).map((x) => x.key)].some((k) => k && reached.has(k))) reached.add(t.id);
    }
  }
  return reached;
}

/** The channels that can key a strip's gate or compressor: every track and bus the strip's own signal does not end up in. */
export function keySources(doc: StudioDoc, id: string): StudioTrack[] {
  const reached = reachedFrom(doc, id);
  return doc.tracks.filter((t) => t.kind !== "master" && !reached.has(t.id));
}

/** The buses a channel can go to or send to without feeding back into itself. */
export const busesFor = (doc: StudioDoc, id: string): StudioTrack[] => doc.tracks.filter((t) => t.kind === "bus" && !reachedFrom(doc, t.id).has(id));

/** An effect a new bus comes with; it returns only the effect. */
export type BusFx = "reverb" | "delay" | "parallel";
export const BUS_KINDS: { fx: BusFx | null; name: string; hint: string }[] = [
  { fx: null, name: "Empty bus", hint: "Send tracks to it or through it" },
  { fx: "reverb", name: "Reverb", hint: "A room that tracks send to" },
  { fx: "delay", name: "Delay", hint: "Repeats that tracks send to" },
  { fx: "parallel", name: "Parallel compression", hint: "Heavy compression to blend in under the tracks" },
];

export interface StudioSend {
  target: string;
  gainDb: number;
  preFader: boolean;
}

export interface GroupLinks { level: boolean; pan: boolean; mute: boolean; solo: boolean; strip: boolean }

/** Channels controlled together: a VCA has a fader of its own, a link passes on what is done to any one of them. */
export interface StudioGroup {
  id: string;
  name: string;
  kind: "vca" | "link";
  colour: string | null;
  members: string[];
  gainDb: number;
  mute: boolean;
  solo: boolean;
  links: GroupLinks;
}

export const GROUP_KINDS: { kind: "bus" | "vca" | "link"; name: string; hint: string; least: number }[] = [
  { kind: "bus", name: "Group bus", hint: "They go through one bus, with its own strip and effects", least: 1 },
  { kind: "vca", name: "VCA", hint: "One fader over all of theirs; the balance stays", least: 1 },
  { kind: "link", name: "Link", hint: "Move one and the others move with it", least: 2 },
];

/** The groups a channel is in, with their short marks: V1, V2 for VCAs and L1, L2 for links. */
export function groupsOf(doc: StudioDoc, id: string): { g: StudioGroup; tag: string }[] {
  const n = { vca: 0, link: 0 };
  return (doc.groups ?? []).map((g) => ({ g, tag: `${g.kind === "vca" ? "V" : "L"}${++n[g.kind]}` })).filter((x) => x.g.members.includes(id));
}

/** The whole mixer kept under a name; `current` when it stands that way now. */
export interface StudioScene { id: string; name: string; current: boolean }

/** What a lane moves: `gain`, `pan`, `mute`, `send.<bus>` or a setting of the strip (`fx.…`). The list is in `automation.ts`. */
export type LaneParam = string;

export interface LanePoint {
  frame: number;
  value: number;
  curve: "linear" | "step" | "smooth";
}

export interface StudioLane {
  target: { track: string; param: string };
  points: LanePoint[];
}

export interface StudioPlaylist {
  id: string;
  track: string;
  name: string;
  clips: StudioClip[];
  active: boolean;
}

export interface StudioMarker {
  id: string;
  name: string;
  frame: number;
  /** Where a region ends; a marker has none. */
  end?: number | null;
}

export interface StudioMedia {
  id: string;
  path: string;
  sampleRate: number;
  channels: number;
  frames: number;
  /** Set when it is a part played by instruments and not a file. */
  recipe?: Recipe | null;
}

export interface TempoPoint {
  frame: number;
  bpm: number;
  numerator: number;
  denominator: number;
}

export interface StudioDoc {
  name: string;
  sampleRate: number;
  tracks: StudioTrack[];
  groups: StudioGroup[];
  scenes: StudioScene[];
  media: StudioMedia[];
  tempo: TempoPoint[];
  markers: StudioMarker[];
  playlists: StudioPlaylist[];
  notes: string;
  automation: StudioLane[];
  listener?: Listener;
  standings?: Standing[];
  /** The loop range in session frames, when one is set. */
  loopRange: [number, number] | null;
  end: number;
  canUndo: boolean;
  canRedo: boolean;
  dirty: boolean;
  history: { label: string; done: boolean }[];
  path: string | null;
  missing: { media: string; reason: string }[];
}

/** One edit, as the application takes it. */
export type StudioOp =
  | { op: "split"; clip: string; at: number }
  | { op: "trim"; clip: string; start: number; end: number }
  | { op: "move"; clip: string; start: number; track?: string | null }
  | { op: "duplicate"; clip: string; at: number; track?: string | null }
  | { op: "delete"; clip: string }
  | { op: "gain"; clip: string; db: number }
  | { op: "fades"; clip: string; fadeIn: number; fadeOut: number }
  | { op: "mute"; clip: string; mute: boolean }
  | { op: "reverse"; clip: string }
  | { op: "freeze"; id: string; on: boolean }
  | { op: "crossfade"; first: string; second: string; length: number }
  | { op: "addTrack"; name?: string | null }
  | { op: "setTrack"; id: string; name?: string; gainDb?: number; pan?: number; mute?: boolean; solo?: boolean }
  | { op: "setStrip"; id: string; strip: StudioStrip }
  /** Several lanes at once, as one pass of recording leaves them. */
  | { op: "lanes"; lanes: { track: string; param: string; points: LanePoint[] }[] }
  /** Put a channel somewhere in the room, or with null take it out again. */
  | { op: "setPlace"; id: string; place: Place | null }
  | { op: "setListener"; listener: Listener }
  | { op: "standingSave"; name?: string | null; id?: string | null; all: boolean; frame: number }
  | { op: "standingGo"; id: string; frame: number; glide: number }
  | { op: "standingRename"; id: string; name: string }
  | { op: "standingRemove"; id: string }
  | { op: "removeTrack"; id: string }
  | { op: "tempo"; bpm: number; numerator: number; denominator: number }
  | { op: "addBus"; name?: string | null; fx?: BusFx | null }
  | { op: "removeBus"; id: string }
  | { op: "setRoute"; id: string; output: string | null }
  | { op: "setSend"; id: string; target: string; gainDb?: number; preFader?: boolean }
  | { op: "removeSend"; id: string; target: string }
  | { op: "lane"; track: string; param: LaneParam; points: LanePoint[] }
  | { op: "addMarker"; name?: string | null; frame: number; end?: number | null }
  | { op: "moveMarker"; id: string; frame: number; end?: number | null }
  | { op: "renameMarker"; id: string; name: string }
  | { op: "removeMarker"; id: string }
  | { op: "colour"; id: string; colour: string | null }
  | { op: "folder"; id: string; folder: string | null }
  | { op: "groupNew"; kind: "bus" | "vca" | "link"; tracks: string[]; name?: string | null }
  | { op: "groupSet"; id: string; name?: string; colour?: string; members?: string[]; gainDb?: number; mute?: boolean; solo?: boolean; links?: GroupLinks }
  | { op: "groupRemove"; id: string }
  | { op: "sceneSave"; name?: string | null; id?: string | null }
  | { op: "sceneRecall"; id: string }
  | { op: "sceneRename"; id: string; name: string }
  | { op: "sceneRemove"; id: string }
  | { op: "notes"; text: string }
  | { op: "playlistNew"; track: string; name?: string | null }
  | { op: "playlistSwitch"; track: string; id: string }
  | { op: "playlistDelete"; track: string; id: string }
  /** Use a range of another version in the one the track plays. */
  | { op: "comp"; track: string; from: string; start: number; end: number };

// ------------------------------------------------------------------------------------------------ lookup

/** Work the studio kept from a run that did not close cleanly, offered back at start-up. */
export interface StudioRecoveryInfo {
  name: string;
  tracks: number;
  clips: number;
  /** Unix seconds when it was kept. */
  savedAt: number;
  path: string | null;
  /** Audio files the session refers to that are no longer where it says. */
  missing: number;
}

/** A microphone or line input that can be recorded from. */
/** What measuring the way from the output into an input found, in milliseconds. */
export interface RecordDelay {
  delayMs: number;
  spreadMs: number;
  heard: number;
}

export interface RecordInput {
  id: string;
  name: string;
  channels: number;
  isDefault: boolean;
}

/** What an armed track records: an input (null is the default one), its first channel and how many (0 is the first two). */
/** An input that is heard through a track, as it is sent to the engine. */
export interface Ear extends ArmSetting {
  track: string;
  gainDb: number;
  pan: number;
  mute: boolean;
}

export interface MonitorStatus {
  latencyMs: number;
  cut: boolean;
  stale: boolean;
  error: string | null;
}

export interface ArmSetting {
  input: string | null;
  first: number;
  channels: number;
  /** The input is heard. */
  monitor?: boolean;
}

/** How recording uses the range on the ruler: not at all, only inside it, or round and round it with a take each time. */
export type RecordMode = "free" | "punch" | "takes";
export const RECORD_MODES: { id: RecordMode; name: string; hint: string }[] = [
  { id: "free", name: "Free", hint: "from the playhead until you stop" },
  { id: "punch", name: "Punch", hint: "plays a bar, then replaces only the range on the ruler" },
  { id: "takes", name: "Takes", hint: "goes round the range on the ruler and keeps every time round as a take" },
];
export interface RecordShape { kind: "punch" | "loop"; start: number; end: number }

/** The parts of `track` that come from `take`: the same audio at the same place. */
export function usedParts(track: StudioClip[], take: StudioClip[]): [number, number][] {
  const out: [number, number][] = [];
  for (const a of track) for (const b of take) {
    if (a.media !== b.media || !!a.reversed !== !!b.reversed) continue;
    const from = (c: StudioClip) => (c.reversed ? c.start + c.length + c.offset : c.start - c.offset);
    if (from(a) !== from(b)) continue;
    const s = Math.max(a.start, b.start), e = Math.min(a.start + a.length, b.start + b.length);
    if (e > s) out.push([s, e]);
  }
  return out;
}

export interface RecordStatus {
  /** The frame recording started at, and how long it is so far. */
  at: number;
  frames: number;
  takes: { track: string | null; peak: number; dropped: number; silentMs: number; error: string | null }[];
}

/** The first take nothing at all has come in on for two seconds. A working input always has some noise. */
export const silentTake = (takes: RecordStatus["takes"]) => takes.find((t) => t.silentMs > 2000);

export interface Recorded {
  studio: StudioDoc;
  warnings: string[];
}

/** The channel choices an input offers: the default, each channel alone, then each adjacent pair. */
export function channelChoices(channels: number): { first: number; channels: number; label: string }[] {
  const out = [{ first: 0, channels: 0, label: channels < 2 ? "Mono" : "Channels 1+2" }];
  if (channels < 2) return out;
  for (let i = 0; i < channels; i++) out.push({ first: i, channels: 1, label: `Channel ${i + 1}` });
  for (let i = 2; i + 1 < channels; i += 2) out.push({ first: i, channels: 2, label: `Channels ${i + 1}+${i + 2}` });
  return out;
}

export const audioTracks = (d: StudioDoc) => d.tracks.filter((t) => t.kind === "audio");

export function findClip(d: StudioDoc, id: string | null): { clip: StudioClip; track: StudioTrack } | null {
  if (!id) return null;
  for (const track of d.tracks) {
    const clip = track.clips.find((c) => c.id === id);
    if (clip) return { clip, track };
  }
  return null;
}

/** What a piece of audio is called: its part, or its file without the ending. */
export const mediaName = (m: Pick<StudioMedia, "path" | "recipe" | "id"> | undefined) => (m?.recipe ? m.recipe.name || "Part" : m ? (m.path.split(/[\\/]/).pop() ?? m.path).replace(/\.[^.]+$/, "") : "");

/** Where a copy of a clip goes on from it: at its end, or for a whole part when its pattern is over, so that what rings carries across. */
export function afterClip(d: StudioDoc, c: StudioClip): number {
  const m = d.media.find((x) => x.id === c.media);
  const whole = m?.recipe && !c.reversed && c.offset === 0 && c.length === m.frames;
  return c.start + (whole ? Math.max(1, Math.round(patternSecs(m.recipe!) * d.sampleRate)) : c.length);
}

/** How far a clip can be drawn out at either end, in frames, before its audio runs out. */
export const spare = (c: Pick<StudioClip, "offset" | "length" | "reversed">, frames: number) => { const head = c.offset, tail = Math.max(0, frames - c.offset - c.length); return c.reversed ? { before: tail, after: head } : { before: head, after: tail }; };

/** The clip on `track` after `clip` in time, which a crossfade joins it to. */
export function nextClip(track: StudioTrack, clip: StudioClip): StudioClip | null {
  return [...track.clips].sort((a, b) => a.start - b.start).find((c) => c.start > clip.start) ?? null;
}

// ------------------------------------------------------------------------------------------------ the grid

export type GridKind = "bar" | "beat" | "half" | "quarter" | "second" | "off";

export const GRIDS: { id: GridKind; label: string }[] = [
  { id: "bar", label: "Bar" },
  { id: "beat", label: "Beat" },
  { id: "half", label: "Half beat" },
  { id: "quarter", label: "Quarter beat" },
  { id: "second", label: "Second" },
  { id: "off", label: "Off" },
];

/** Frames in one beat (a note of the time signature's denominator) at the first tempo. */
export function beatFrames(d: StudioDoc): number {
  const t = d.tempo[0] ?? { bpm: 120, denominator: 4, numerator: 4, frame: 0 };
  return (d.sampleRate * 60 / t.bpm) * (4 / Math.max(1, t.denominator));
}

export const beatsPerBar = (d: StudioDoc) => Math.max(1, d.tempo[0]?.numerator ?? 4);
export const barFrames = (d: StudioDoc) => beatFrames(d) * beatsPerBar(d);

/** The size of a grid step in frames, or 0 when the grid is off. */
export function gridStep(d: StudioDoc, grid: GridKind): number {
  switch (grid) {
    case "bar": return barFrames(d);
    case "beat": return beatFrames(d);
    case "half": return beatFrames(d) / 2;
    case "quarter": return beatFrames(d) / 4;
    case "second": return d.sampleRate;
    default: return 0;
  }
}

/** The nearest grid line to a frame. */
export function snapFrame(d: StudioDoc, frame: number, grid: GridKind): number {
  const step = gridStep(d, grid);
  if (step <= 0) return Math.max(0, Math.round(frame));
  return Math.max(0, Math.round(Math.round(frame / step) * step));
}

/** `bar.beat.thousandths-of-a-beat`, from 1, as the position readouts show it. */
export function fmtBars(d: StudioDoc, frame: number): string {
  const beats = Math.max(0, frame) / beatFrames(d);
  const whole = Math.floor(beats + 1e-9);
  const bar = Math.floor(whole / beatsPerBar(d)) + 1;
  const beat = (whole % beatsPerBar(d)) + 1;
  const milli = Math.min(999, Math.floor((beats - whole) * 1000 + 1e-6));
  return `${bar}.${beat}.${String(milli).padStart(3, "0")}`;
}

/** `m:ss.mmm`, or `h:mm:ss.mmm` past an hour. */
export function fmtClock(frame: number, rate: number): string {
  const ms = Math.max(0, Math.round((frame / rate) * 1000));
  const h = Math.floor(ms / 3_600_000);
  const m = Math.floor(ms / 60_000) % 60;
  const s = Math.floor(ms / 1000) % 60;
  const mm = String(ms % 1000).padStart(3, "0");
  return h > 0 ? `${h}:${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}.${mm}` : `${m}:${String(s).padStart(2, "0")}.${mm}`;
}

/** A short duration: `480 ms`, `2.5 s`, `1 min 12 s`. */
export function fmtSpan(frames: number, rate: number): string {
  const s = frames / rate;
  if (s < 1) return `${Math.round(s * 1000)} ms`;
  if (s < 60) return `${(Math.round(s * 10) / 10).toString()} s`;
  return `${Math.floor(s / 60)} min ${Math.round(s % 60)} s`;
}

// ------------------------------------------------------------------------------------------------ the ruler

export interface Tick {
  frame: number;
  label: string | null;
  /** A bar line (or a labelled second) as against a beat or a minor tick. */
  major: boolean;
}

/** Bar and beat lines between two frames. Labels are thinned so they never crowd: at least `minLabelPx` apart. */
export function barTicks(d: StudioDoc, from: number, to: number, pxPerFrame: number, minLabelPx = 56): Tick[] {
  const beat = beatFrames(d);
  const perBar = beatsPerBar(d);
  const bar = beat * perBar;
  const out: Tick[] = [];
  // label every n-th bar so labels stay readable when zoomed out
  let every = 1;
  while (bar * every * pxPerFrame < minLabelPx && every < 4096) every *= 2;
  const showBeats = beat * pxPerFrame >= 14;
  let b = Math.max(0, Math.floor(from / beat) - 1);
  for (; b * beat <= to; b++) {
    const frame = Math.round(b * beat);
    const isBar = b % perBar === 0;
    if (isBar) {
      const n = b / perBar;
      out.push({ frame, label: n % every === 0 ? String(n + 1) : null, major: true });
    } else if (showBeats) {
      out.push({ frame, label: null, major: false });
    }
  }
  return out;
}

const SECOND_STEPS = [0.1, 0.25, 0.5, 1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600];

/** Second marks between two frames, spaced for the zoom. */
export function timeTicks(rate: number, from: number, to: number, pxPerFrame: number, minLabelPx = 78): Tick[] {
  const pxPerSec = pxPerFrame * rate;
  const step = SECOND_STEPS.find((s) => s * pxPerSec >= minLabelPx) ?? 3600;
  const out: Tick[] = [];
  for (let t = Math.max(0, Math.floor(from / rate / step) * step); t * rate <= to; t += step) {
    const frame = Math.round(t * rate);
    const m = Math.floor(t / 60);
    const s = t - m * 60;
    const label = step < 1 ? `${m}:${s.toFixed(2).padStart(5, "0")}` : `${m}:${String(Math.round(s)).padStart(2, "0")}`;
    out.push({ frame, label, major: true });
  }
  return out;
}

// ------------------------------------------------------------------------------------------------ waveform

/** Peaks of a whole media file at a fixed resolution, as flat `min, max` pairs per bucket. */
export interface Overview {
  /** Frames in one bucket. */
  bucket: number;
  data: Float32Array;
}

/** How wide a bucket is for a file of `frames` frames: fine enough to draw at the closest zoom, bounded for long files. */
export function overviewBucket(frames: number): number {
  return Math.max(128, Math.ceil(frames / 65_536));
}

/** The lowest and highest value in the part of an overview that covers source frames `[a, b)`. */
export function peakRange(o: Overview, a: number, b: number): [number, number] {
  const n = o.data.length / 2;
  let lo = Math.max(0, Math.floor(a / o.bucket));
  const hi = Math.min(n - 1, Math.max(lo, Math.ceil(b / o.bucket) - 1));
  if (lo > hi) return [0, 0];
  let mn = 0;
  let mx = 0;
  for (; lo <= hi; lo++) {
    mn = Math.min(mn, o.data[lo * 2]);
    mx = Math.max(mx, o.data[lo * 2 + 1]);
  }
  return [mn, mx];
}

export const dbToGain = (db: number) => (db <= -150 ? 0 : 10 ** (db / 20));

// ------------------------------------------------------------------------------------------------ automation

/** The value of a lane at a frame, read the way the engine reads it: held before the first point and after the last, shaped between.
 *  `log`: it moves by ratio, as frequencies and times do. */
export function laneValue(points: LanePoint[], frame: number, log = false): number {
  if (points.length === 0) return 0;
  let i = 0;
  while (i < points.length && points[i].frame <= frame) i++;
  if (i === 0) return points[0].value;
  if (i === points.length) return points[i - 1].value;
  const a = points[i - 1], b = points[i];
  if (a.curve === "step") return a.value;
  const x = (frame - a.frame) / Math.max(1, b.frame - a.frame);
  const t = a.curve === "smooth" ? x * x * (3 - 2 * x) : x;
  return log && a.value > 0 && b.value > 0 ? a.value * (b.value / a.value) ** t : a.value + (b.value - a.value) * t;
}
