// What can be automated on a channel, and how its lane is drawn. The names and ranges are the host's (`session-model/src/automation.rs`);
// a test compares the two lists.
import { effectOf, showSetting, stepOf, valueOf } from "./effects";
import { LISTENER, OF_LISTENER, OF_PLACE, PLACE } from "./space";
import { defaultStrip, type StudioDoc, type StudioStrip, type StudioTrack } from "./studio";

export interface AutoParam {
  name: string;
  /** Short, for its own group; `full` stands alone. */
  label: string;
  full: string;
  group: string;
  /** The section is switched off, so moving it is not heard. */
  off: boolean;
  /** What the lane shows, which may be less than what is allowed. */
  min: number;
  max: number;
  log: boolean;
  step: number;
  /** Where it stands without a lane. */
  value: number;
  /** The reference line. */
  ref: number | null;
  format: (v: number) => string;
}

type Section = "input" | "gate" | "eq" | "comp" | "delay" | "reverb" | "limiter";
const TITLE: Record<Section, string> = { input: "Input", gate: "Gate", eq: "EQ", comp: "Compressor", delay: "Delay", reverb: "Reverb", limiter: "Limiter" };

const db = (v: number) => `${v > 0 ? "+" : v < 0 ? "−" : ""}${Math.abs(v).toFixed(1)} dB`;
const ms = (v: number) => (v < 10 ? `${v.toFixed(1)} ms` : `${Math.round(v)} ms`);
const hz = (v: number) => (v < 1000 ? `${Math.round(v)} Hz` : `${(v / 1000).toFixed(v < 10_000 ? 2 : 1)} kHz`);
const pc = (v: number) => `${Math.round(v * 100)}%`;
const side = (v: number) => (Math.abs(v) < 0.005 ? "C" : `${v < 0 ? "L" : "R"} ${Math.round(Math.abs(v) * 100)}`);

export interface StripParam { name: string; section: Section; label: string; min: number; max: number; log: boolean; step: number; format: (v: number) => string; of: (s: StudioStrip) => number }
const p = (name: string, section: Section, label: string, min: number, max: number, log: boolean, step: number, format: (v: number) => string, of: (s: StudioStrip) => number): StripParam => ({ name, section, label, min, max, log, step, format, of });
const BANDS = ["Low", "Low mid", "High mid", "High"];

export const STRIP_PARAMS: StripParam[] = [
  p("fx.input", "input", "Gain", -60, 24, false, 0.1, db, (s) => s.inputGainDb),
  p("fx.balance", "input", "Balance", -1, 1, false, 0.01, side, (s) => s.balance),
  p("fx.gate.threshold", "gate", "Threshold", -90, 0, false, 0.5, db, (s) => s.gate.thresholdDb),
  p("fx.gate.range", "gate", "Range", -90, 0, false, 0.5, db, (s) => s.gate.rangeDb),
  p("fx.gate.attack", "gate", "Attack", 0.05, 100, true, 0.05, ms, (s) => s.gate.attackMs),
  p("fx.gate.hold", "gate", "Hold", 0, 2000, false, 1, ms, (s) => s.gate.holdMs),
  p("fx.gate.release", "gate", "Release", 5, 4000, true, 1, ms, (s) => s.gate.releaseMs),
  p("fx.eq.lowCut", "eq", "Low cut", 20, 1000, true, 1, hz, (s) => s.eq.lowCutHz),
  ...BANDS.flatMap((b, i) => [
    p(`fx.eq.${i + 1}.freq`, "eq", `${b} frequency`, 20, 20_000, true, 1, hz, (s) => s.eq.bands[i].freq),
    p(`fx.eq.${i + 1}.gain`, "eq", `${b} gain`, -24, 24, false, 0.1, db, (s) => s.eq.bands[i].gainDb),
    p(`fx.eq.${i + 1}.q`, "eq", `${b} Q`, 0.1, 18, true, 0.1, (v) => v.toFixed(1), (s) => s.eq.bands[i].q),
  ]),
  p("fx.comp.threshold", "comp", "Threshold", -60, 0, false, 0.5, db, (s) => s.comp.thresholdDb),
  p("fx.comp.ratio", "comp", "Ratio", 1, 20, false, 0.1, (v) => `${v.toFixed(1)} : 1`, (s) => s.comp.ratio),
  p("fx.comp.attack", "comp", "Attack", 0.1, 200, true, 0.1, ms, (s) => s.comp.attackMs),
  p("fx.comp.release", "comp", "Release", 5, 4000, true, 1, ms, (s) => s.comp.releaseMs),
  p("fx.comp.knee", "comp", "Knee", 0, 24, false, 0.5, db, (s) => s.comp.kneeDb),
  p("fx.comp.makeup", "comp", "Makeup", -24, 24, false, 0.1, db, (s) => s.comp.makeupDb),
  p("fx.comp.mix", "comp", "Mix", 0, 1, false, 0.01, pc, (s) => s.comp.mix),
  p("fx.delay.time", "delay", "Time", 1, 2000, false, 1, ms, (s) => s.delay.timeMs),
  p("fx.delay.feedback", "delay", "Feedback", 0, 0.9, false, 0.01, pc, (s) => s.delay.feedback),
  p("fx.delay.mix", "delay", "Mix", 0, 1, false, 0.01, pc, (s) => s.delay.mix),
  p("fx.reverb.decay", "reverb", "Decay", 0.1, 20, true, 0.1, (v) => `${v.toFixed(1)} s`, (s) => s.reverb.decaySecs),
  p("fx.reverb.damping", "reverb", "Damping", 0, 1, false, 0.01, pc, (s) => s.reverb.damping),
  p("fx.reverb.early", "reverb", "Early", 0, 1, false, 0.01, pc, (s) => s.reverb.early),
  p("fx.reverb.mix", "reverb", "Mix", 0, 1, false, 0.01, pc, (s) => s.reverb.mix),
  p("fx.limiter.ceiling", "limiter", "Ceiling", -24, 0, false, 0.1, db, (s) => s.limiter.ceilingDb),
  p("fx.limiter.release", "limiter", "Release", 5, 1000, true, 1, ms, (s) => s.limiter.releaseMs),
];

/** The range the host allows, or null when the channel has no such parameter. */
export function laneRange(t: StudioTrack, name: string): [number, number] | null {
  if (name.startsWith("send.")) return t.sends.some((s) => `send.${s.target}` === name) ? [-150, 24] : null;
  if (name === "gain") return [-150, 24];
  if (name === "pan") return [-1, 1];
  if (name === "mute") return [0, 1];
  if (name.startsWith("rack.")) {
    const [, id, set] = name.split("."), kind = t.strip?.rack?.find((x) => x.id === id)?.kind;
    const s = kind ? effectOf(kind).settings.find((x) => x.id === set && x.moves) : undefined;
    return s ? [s.min, s.max] : null;
  }
  const where = (t.kind === "master" ? OF_LISTENER : t.place ? OF_PLACE : []).find((q) => q.name === name);
  if (where) return [where.min, where.max];
  const x = STRIP_PARAMS.find((q) => q.name === name);
  return x ? [x.min, x.max] : null;
}

/** Everything that can be automated on a channel, in the order of its signal path as the mixer shows it. */
export function autoParams(doc: StudioDoc, t: StudioTrack): AutoParam[] {
  const strip = t.strip ?? defaultStrip();
  const own = { group: "Channel", off: false, log: false };
  const out: AutoParam[] = [{ ...own, name: "gain", label: "Level", full: "Level", min: -60, max: 12, step: 0.1, value: t.gainDb, ref: 0, format: db }];
  if (t.kind !== "master") {
    if (!t.place) out.push({ ...own, name: "pan", label: "Pan", full: "Pan", min: -1, max: 1, step: 0.01, value: t.pan, ref: 0, format: side });
    out.push({ ...own, name: "mute", label: "Mute", full: "Mute", min: 0, max: 1, step: 1, value: t.mute ? 1 : 0, ref: 0, format: (v) => (v >= 0.5 ? "Muted" : "Open") });
  }
  const place = t.kind === "master" ? { ...LISTENER, ...doc.listener } : { ...PLACE, ...t.place };
  for (const q of t.kind === "master" ? OF_LISTENER : t.place ? OF_PLACE : []) {
    const group = t.kind === "master" ? "Listener" : "Room";
    out.push({ name: q.name, label: q.label, full: `${group}: ${q.label.toLowerCase()}`, group, off: false, min: q.low, max: q.high, log: false, step: q.step, value: place[q.name.split(".")[1] as "x"], ref: q.low < 0 ? 0 : null, format: q.format });
  }
  for (const s of t.sends) {
    const bus = doc.tracks.find((x) => x.id === s.target)?.name ?? "bus";
    out.push({ name: `send.${s.target}`, label: `Send to ${bus}`, full: `Send to ${bus}`, group: "Sends", off: false, min: -60, max: 6, log: false, step: 0.1, value: s.gainDb, ref: 0, format: db });
  }
  // the rack stands between the compressor and the delay
  const rack = strip.rack ?? [];
  const inRack = () => rack.forEach((x, i) => {
    const kind = effectOf(x.kind);
    // two of the same effect are told apart by their place
    const name = rack.some((y) => y !== x && y.kind === x.kind) ? `${kind.name} (${i + 1})` : kind.name;
    for (const s of kind.settings) if (s.moves) out.push({ name: `rack.${x.id}.${s.id}`, label: s.name, full: `${name}: ${s.name.toLowerCase().replace(/ q$/, " Q")}`, group: name, off: !x.enabled, min: s.min, max: s.max, log: s.log, step: stepOf(s), value: valueOf(x, s), ref: s.min < 0 && s.max > 0 ? 0 : null, format: (v) => showSetting(s, v) });
  });
  for (const x of STRIP_PARAMS) {
    if (x.name === "fx.delay.time") inRack();
    const shelf = /^fx\.eq\.(\d)\.q$/.exec(x.name);
    // a shelf has no width to set
    if (shelf && strip.eq.bands[Number(shelf[1]) - 1].shape !== "bell") continue;
    const off = x.section !== "input" && (!strip[x.section].enabled || (x.name === "fx.eq.lowCut" && !strip.eq.lowCut));
    out.push({ name: x.name, label: x.label, full: `${TITLE[x.section]}: ${x.label.toLowerCase().replace(/ q$/, " Q")}`, group: TITLE[x.section], off, min: x.min, max: x.max, log: x.log, step: x.step, value: x.of(strip), ref: x.min < 0 && x.max > 0 ? 0 : null, format: x.format });
  }
  return out;
}

/** Where a value stands in a lane, 0 at the bottom and 1 at the top; and back, rounded to the parameter's step. */
export const laneY = (q: AutoParam, v: number) => {
  const x = Math.min(q.max, Math.max(q.min, v));
  return q.log ? Math.log(x / q.min) / Math.log(q.max / q.min) : (x - q.min) / (q.max - q.min);
};
export const laneV = (q: AutoParam, y: number) => {
  const t = Math.min(1, Math.max(0, y));
  const v = q.log ? q.min * (q.max / q.min) ** t : q.min + (q.max - q.min) * t;
  return Math.min(q.max, Math.max(q.min, Number((Math.round(v / q.step) * q.step).toFixed(4))));
};
