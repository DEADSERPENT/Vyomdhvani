import { DEFAULT_FX } from "../lib/fxDefaults";
import { OBJECT_LIMITS } from "../lib/objects";
import { DEFAULT_MODES, DEFAULT_PARAMS } from "../lib/store";
import { clamp } from "../lib/format";
import type { Taper } from "./scales";

/**
 * The single source of truth for every adjustable audio parameter: range, default, unit, scale, precision, how the
 * engine applies a change and the validation rule. Controls take their numbers from here, so a parameter is defined once.
 *
 * Defaults are read from the same places the engine is checked against (`fxDefaults.json` is compared with the Rust
 * `FxSettings::OFF` by a Rust test), never retyped.
 *
 * `apply` is how the Rust engine takes the change, read from `audio-engine`:
 *  - `live`      a lock-free command to the render thread (`setParams`, or a same-kind mode update): no rebuild, no pause.
 *  - `crossfade` a new processing chain is prepared off the render thread and faded in (a different kind of mode).
 *  - `rebuild`   the output layout changes, so the stream is rebuilt at the same position.
 */
export type Unit = "dB" | "Hz" | "ms" | "s" | "%" | ":1" | "°" | "";
export type Apply = "live" | "crossfade" | "rebuild";

export interface ParamMeta {
  id: string;
  label: string;
  min: number;
  max: number;
  default: number;
  unit: Unit;
  taper: Taper;
  step: number;
  /** Decimal places shown. */
  decimals: number;
  apply: Apply;
  /** Show a leading + on positive values (trims and offsets). */
  signed: boolean;
  /** The arc grows from the middle of travel. */
  bipolar: boolean;
  /** Shown as a dry/wet blend. */
  blend: boolean;
  /** Smoothed by the engine so a jump cannot click (true for every audio-rate gain and filter parameter). */
  smoothed: boolean;
  /** The range the engine itself accepts, where it clamps; the UI range must sit inside it. */
  engine?: readonly [number, number];
  hint?: string;
}

type Opts = Partial<Pick<ParamMeta, "taper" | "step" | "decimals" | "signed" | "bipolar" | "blend" | "apply" | "smoothed" | "engine" | "hint">>;

const table: ParamMeta[] = [];
function def(id: string, label: string, min: number, max: number, dflt: number, unit: Unit, o: Opts = {}) {
  const step = o.step ?? (unit === "%" ? 0.01 : (max - min) / 200);
  table.push({
    id, label, min, max, default: dflt, unit, taper: o.taper ?? "linear", step,
    decimals: o.decimals ?? (step >= 1 ? 0 : step >= 0.1 ? 1 : 2),
    apply: o.apply ?? "live", signed: o.signed ?? false, bipolar: o.bipolar ?? false, blend: o.blend ?? false, smoothed: o.smoothed ?? true,
    engine: o.engine, hint: o.hint,
  });
}

const fx = DEFAULT_FX;
const m = DEFAULT_MODES;

// ---- effects rack (engine bounds from crates/audio-dsp/src/fx.rs where it clamps)
def("fx.filters.hpHz", "High-pass frequency", 20, 2000, fx.filters.hpHz, "Hz", { taper: "log", step: 1 });
def("fx.filters.lpHz", "Low-pass frequency", 1000, 20000, fx.filters.lpHz, "Hz", { taper: "log", step: 10 });
def("fx.comp.thresholdDb", "Threshold", -60, 0, fx.comp.thresholdDb, "dB", { step: 0.5 });
def("fx.comp.ratio", "Ratio", 1, 20, fx.comp.ratio, ":1", { step: 0.1 });
def("fx.comp.attackMs", "Attack", 0.1, 200, fx.comp.attackMs, "ms", { taper: "log", step: 0.1 });
def("fx.comp.releaseMs", "Release", 5, 2000, fx.comp.releaseMs, "ms", { taper: "log", step: 1 });
def("fx.comp.kneeDb", "Knee", 0, 24, fx.comp.kneeDb, "dB", { step: 0.5 });
def("fx.comp.makeupDb", "Make-up gain", 0, 24, fx.comp.makeupDb, "dB", { step: 0.1, signed: true });
def("fx.sat.driveDb", "Drive", 0, 36, fx.sat.driveDb, "dB", { step: 0.5, engine: [0, 36] });
def("fx.sat.mix", "Mix", 0, 1, fx.sat.mix, "%", { blend: true, engine: [0, 1] });
def("fx.width.width", "Width", 0, 2, fx.width.width, "%", { bipolar: true, engine: [0, 2], hint: "0 % is mono, 100 % unchanged, 200 % twice as wide" });
def("fx.width.midDb", "Mid level", -24, 12, fx.width.midDb, "dB", { step: 0.1, signed: true, bipolar: true, engine: [-24, 12] });
def("fx.width.sideDb", "Side level", -24, 12, fx.width.sideDb, "dB", { step: 0.1, signed: true, bipolar: true, engine: [-24, 12] });
def("fx.crossfeed.levelDb", "Level", -20, 0, fx.crossfeed.levelDb, "dB", { step: 0.5 });
def("fx.crossfeed.cutoffHz", "Cutoff", 200, 2000, fx.crossfeed.cutoffHz, "Hz", { taper: "log", step: 10 });
def("fx.modulation.rateHz", "Rate", 0.05, 10, fx.modulation.rateHz, "Hz", { taper: "log", step: 0.05, engine: [0.01, 20] });
def("fx.modulation.depth", "Depth", 0, 1, fx.modulation.depth, "%", { engine: [0, 1] });
def("fx.modulation.feedback", "Feedback", -0.9, 0.9, fx.modulation.feedback, "", { bipolar: true, decimals: 2, engine: [-0.9, 0.9], hint: "Flanger and phaser only" });
def("fx.modulation.mix", "Mix", 0, 1, fx.modulation.mix, "%", { blend: true, engine: [0, 1] });
def("fx.delay.timeMs", "Time", 1, 2000, fx.delay.timeMs, "ms", { taper: "log", step: 1, engine: [1, 2000] });
def("fx.delay.feedback", "Feedback", 0, 0.95, fx.delay.feedback, "%", { engine: [0, 0.95] });
def("fx.delay.mix", "Mix", 0, 1, fx.delay.mix, "%", { blend: true, engine: [0, 1] });
def("fx.reverb.decaySecs", "Decay (RT60)", 0.1, 12, fx.reverb.decaySecs, "s", { taper: "log", step: 0.05, decimals: 2, engine: [0.1, 20] });
def("fx.reverb.damping", "Damping", 0, 1, fx.reverb.damping, "%", { engine: [0, 1] });
def("fx.reverb.predelayMs", "Pre-delay", 0, 190, fx.reverb.predelayMs, "ms", { step: 1, engine: [0, 190] });
def("fx.reverb.early", "Early reflections", 0, 1, fx.reverb.early, "%", { engine: [0, 1] });
def("fx.reverb.mix", "Mix", 0, 1, fx.reverb.mix, "%", { blend: true, engine: [0, 1] });

// ---- output stage and equaliser
def("params.gainDb", "Output gain", -24, 24, DEFAULT_PARAMS.gainDb, "dB", { step: 0.1, signed: true, hint: "Gain after the EQ and effects." });
def("params.limiterCeilingDb", "Ceiling", -12, 0, DEFAULT_PARAMS.limiterCeilingDb, "dB", { step: 0.1, hint: "Limiter ceiling, dBTP." });
def("eq.freq", "Frequency", 20, 20000, 1000, "Hz", { taper: "log", step: 1 });
def("eq.gainDb", "Gain", -18, 18, 0, "dB", { step: 0.1, signed: true, bipolar: true });
def("eq.q", "Q", 0.2, 12, 1, "", { taper: "log", step: 0.01, decimals: 2 });

def("system.volume", "System volume", 0, 1, 1, "%", { hint: "The Windows volume of the selected output.", smoothed: false });

// ---- spatial modes (same-kind edits are live; the speaker layout and the objects target change the output and rebuild)
const orbit = m.orbit as { periodSecs: number; mix: number; depth: number };
const bin = m.binauralOrbit as { periodSecs: number; mix: number; elevationDeg: number };
const up = m.upmix as { centreLevel: number; surroundLevel: number; decorrelation: number };
def("mode.orbit.periodSecs", "Orbit period", 6, 60, orbit.periodSecs, "s", { step: 0.5, decimals: 1, smoothed: false });
def("mode.orbit.mix", "Effect mix", 0, 1, orbit.mix, "%", { blend: true, hint: "0 % is bit-identical to the original" });
def("mode.orbit.depth", "Depth", 0, 1, orbit.depth, "%");
def("mode.binauralOrbit.periodSecs", "Orbit period", 6, 60, bin.periodSecs, "s", { step: 0.5, decimals: 1, smoothed: false });
def("mode.binauralOrbit.mix", "Effect mix", 0, 1, bin.mix, "%", { blend: true, hint: "Blend between the original stereo and the HRTF-rendered orbit" });
def("mode.binauralOrbit.elevationDeg", "Elevation", -60, 60, bin.elevationDeg, "°", { step: 1, signed: true, bipolar: true });
def("mode.surround.centreLevel", "Centre extraction", 0, 1, up.centreLevel, "%");
def("mode.surround.surroundLevel", "Surround level", 0, 1, up.surroundLevel, "%");
def("mode.surround.decorrelation", "Decorrelation", 0, 1, up.decorrelation, "%", { hint: "All-pass blend on the surround feeds (max ~15 ms delay)" });
def("mode.surround.rearDelayMs", "Rear delay", 0, 30, 12, "ms", { step: 1, hint: "Delays the surrounds so the front stays in front" });
def("mode.surround.rearHighCutHz", "Rear tone", 4000, 20000, 7500, "Hz", { taper: "log", step: 100, hint: "Gentle high cut on the surrounds" });
def("mode.surround.frontWidth", "Front width", 0.5, 1.5, 1, "%", { bipolar: true, hint: "Narrows or widens the front pair around the centre" });
def("mode.space.width", "Width", 60, 180, 140, "°", { step: 1, hint: "How far apart left and right sit around you" });
def("mode.space.height", "Height", 0, 45, 15, "°", { step: 1, hint: "Lifts the whole scene" });
def("mode.space.distance", "Distance", 0.5, 2, 1, "", { step: 0.1, decimals: 1, bipolar: true, hint: "Pushes the scene away or pulls it close" });
def("mode.space.focus", "Focus", 0, 1, 0.7, "%", { hint: "How much of the middle stays a solid centre in front" });
def("mode.space.around", "Around", 0, 1, 0.45, "%", { hint: "Ambience sent to the sides and back" });
def("mode.space.above", "Above", 0, 1, 0, "%", { hint: "Ambience sent to the ceiling, in the Dome scene" });
def("object.azimuth", "Azimuth", OBJECT_LIMITS.azimuth[0], OBJECT_LIMITS.azimuth[1], 0, "°", { step: 1, signed: true, bipolar: true, hint: "0° is straight ahead, positive is to the right" });
def("object.elevation", "Elevation", OBJECT_LIMITS.elevation[0], OBJECT_LIMITS.elevation[1], 0, "°", { step: 1, signed: true, bipolar: true });
def("object.gainDb", "Gain", OBJECT_LIMITS.gainDb[0], OBJECT_LIMITS.gainDb[1], 0, "dB", { step: 0.5, signed: true, bipolar: true });
def("object.listenerYaw", "Listener turn", -180, 180, 0, "°", { step: 1, signed: true, bipolar: true, hint: "Turn your head: every source swings the opposite way" });
def("mode.layout", "Speaker layout", 0, 1, 0, "", { apply: "rebuild", step: 1, smoothed: false });
def("mode.objectsTarget", "Objects target", 0, 1, 0, "", { apply: "rebuild", step: 1, smoothed: false });

export const PARAMS: Readonly<Record<string, ParamMeta>> = Object.freeze(Object.fromEntries(table.map((p) => [p.id, Object.freeze(p)])));

export function param(id: string): ParamMeta {
  const p = PARAMS[id];
  if (!p) throw new Error(`Unknown parameter "${id}"`);
  return p;
}

/** The validation rule: a finite number, held inside the parameter's range. Anything else falls back to the default. */
export function validate(p: ParamMeta, v: number): number {
  return Number.isFinite(v) ? clamp(v, p.min, p.max) : p.default;
}

/** Text for a value, in the parameter's engineering unit and precision. */
export function formatParam(p: ParamMeta, v: number): string {
  const x = validate(p, v);
  const sign = p.signed && x > 0 ? "+" : "";
  switch (p.unit) {
    case "dB": return `${sign}${x.toFixed(p.decimals)} dB`;
    case "Hz": return x >= 1000 ? `${(x / 1000).toFixed(2)} kHz` : `${x.toFixed(x < 100 && p.decimals > 0 ? p.decimals : 0)} Hz`;
    case "ms": return `${x.toFixed(x < 10 ? 1 : 0)} ms`;
    case "s": return `${x.toFixed(p.decimals)} s`;
    case "%": return `${Math.round(x * 100)} %`;
    case ":1": return `${x.toFixed(p.decimals)} : 1`;
    case "°": return `${sign}${x.toFixed(0)}°`;
    default: return x.toFixed(p.decimals);
  }
}
