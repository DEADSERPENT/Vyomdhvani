import { clamp } from "../lib/format";
import { TOKENS } from "./tokens";

/**
 * Parameter scales shared by every control (spec section 8: linear, logarithmic and normalised scales are
 * distinguished, and the same control behaves the same way everywhere).
 */
export type Taper = "linear" | "log";

export interface Range {
  min: number;
  max: number;
  taper?: Taper;
}

/** Value to 0..1 position along the control. */
export function toNorm(v: number, { min, max, taper = "linear" }: Range): number {
  const c = clamp(v, min, max);
  if (max === min) return 0;
  if (taper === "log" && min > 0) return Math.log(c / min) / Math.log(max / min);
  return (c - min) / (max - min);
}

/** 0..1 position to value. */
export function fromNorm(n: number, { min, max, taper = "linear" }: Range): number {
  const c = clamp(n, 0, 1);
  if (taper === "log" && min > 0) return min * Math.pow(max / min, c);
  return min + c * (max - min);
}

/** Round a value to the nearest multiple of `step` (anchored at `min`), without float dust. */
export function snap(v: number, min: number, step: number): number {
  if (!(step > 0)) return v;
  const n = Math.round((v - min) / step);
  const decimals = Math.min(8, Math.max(0, Math.ceil(-Math.log10(step)) + 1));
  return Number((min + n * step).toFixed(decimals));
}

/** Pixels of pointer travel for a full sweep of the control. Fine mode (Shift / Ctrl) is 8x slower. */
export const DRAG_SPAN_PX: number = TOKENS.knob.dragSpanPx;
export const FINE_RATIO: number = TOKENS.knob.fineRatio;

/**
 * New value after a vertical drag of `dyPx` pixels (up is positive) from `startNorm`.
 * Works in normalised space so a logarithmic parameter feels even across its whole range.
 */
export function dragValue(startNorm: number, dyPx: number, range: Range, fine: boolean, span = DRAG_SPAN_PX): number {
  const ratio = fine ? FINE_RATIO : 1;
  return fromNorm(startNorm + dyPx / (span * ratio), range);
}

/** One keyboard / wheel increment. Coarse is a tenth of the travel, normal is `step`, fine is a tenth of `step`. */
export function nudge(v: number, dir: 1 | -1, range: Range, step: number, mode: "coarse" | "normal" | "fine" = "normal"): number {
  const { min, max, taper = "linear" } = range;
  if (taper === "log" && min > 0) {
    const n = toNorm(v, range);
    const d = mode === "coarse" ? 0.1 : mode === "fine" ? 0.002 : 0.02;
    return clamp(fromNorm(n + dir * d, range), min, max);
  }
  const d = mode === "coarse" ? (max - min) / 10 : mode === "fine" ? step / 10 : step;
  return clamp(snap(v + dir * d, min, mode === "fine" ? step / 10 : step), min, max);
}

/* ---------- fader scale ---------- */

/** Fader travel is a piecewise-linear dB law, like a console: more travel near 0 dB, little at the bottom. */
const FADER_STOPS: [db: number, pos: number][] = [
  [-Infinity, 0],
  [-60, 0.04],
  [-40, 0.2],
  [-20, 0.42],
  [-10, 0.62],
  [0, 0.82],
  [6, 1],
];

export const FADER_MIN_DB = -90;
export const FADER_MAX_DB = 6;
export const FADER_TICKS = [6, 0, -10, -20, -40, -60];

export function faderPos(db: number): number {
  if (!Number.isFinite(db) || db <= FADER_MIN_DB) return 0;
  const d = clamp(db, FADER_MIN_DB, FADER_MAX_DB);
  // below -60 dB the last segment runs from FADER_MIN_DB to -60
  if (d <= -60) return ((d - FADER_MIN_DB) / (-60 - FADER_MIN_DB)) * FADER_STOPS[1][1];
  for (let i = 2; i < FADER_STOPS.length; i++) {
    const [d1, p1] = FADER_STOPS[i];
    const [d0, p0] = FADER_STOPS[i - 1];
    if (d <= d1) return p0 + ((d - d0) / (d1 - d0)) * (p1 - p0);
  }
  return 1;
}

export function faderDb(pos: number): number {
  const p = clamp(pos, 0, 1);
  if (p <= FADER_STOPS[1][1]) return FADER_MIN_DB + (p / FADER_STOPS[1][1]) * (-60 - FADER_MIN_DB);
  for (let i = 2; i < FADER_STOPS.length; i++) {
    const [d1, p1] = FADER_STOPS[i];
    const [d0, p0] = FADER_STOPS[i - 1];
    if (p <= p1) return d0 + ((p - p0) / (p1 - p0)) * (d1 - d0);
  }
  return FADER_MAX_DB;
}

export interface FaderScale {
  pos: (db: number) => number;
  db: (pos: number) => number;
  ticks: number[];
  minor: number[];
}

/**
 * The scale a fader uses for its range. The console law applies when the range is the usual -90..+6;
 * a trim-style range (for example -24..+24) is a plain linear dB scale with a tick every 6 dB.
 */
export function faderScale(min: number, max: number): FaderScale {
  if (min <= -60 && max <= FADER_MAX_DB) {
    return { pos: (d) => faderPos(d) / faderPos(max), db: (p) => Math.min(max, faderDb(p * faderPos(max))), ticks: FADER_TICKS.filter((t) => t >= min && t <= max), minor: [-5, -15, -30, -50].filter((t) => t >= min && t <= max) };
  }
  const span = max - min;
  const major = span > 36 ? 12 : 6;
  const ticks: number[] = [];
  for (let t = Math.ceil(min / major) * major; t <= max; t += major) ticks.push(t);
  const minor: number[] = [];
  for (let t = Math.ceil(min / (major / 2)) * (major / 2); t <= max; t += major / 2) if (!ticks.includes(t)) minor.push(t);
  return { pos: (d) => clamp((d - min) / span, 0, 1), db: (p) => min + clamp(p, 0, 1) * span, ticks, minor };
}

/* ---------- meter scale ---------- */

/** dBFS to 0..1 along a meter whose floor is `floorDb`. */
export function meterPos(db: number, floorDb = -60): number {
  if (!Number.isFinite(db)) return 0;
  return clamp((db - floorDb) / -floorDb, 0, 1);
}

/** One step of meter ballistics: instant rise, `fallDbPerSec` fall. */
export function ballistic(prev: number, target: number, dtSecs: number, fallDbPerSec: number): number {
  return target > prev ? target : Math.max(target, prev - fallDbPerSec * dtSecs);
}

/**
 * VU-style integration: a one-pole smoother whose time constant gives a 300 ms rise to 99 % (IEC 60268-17).
 * Returns the new displayed level in dB.
 */
export function vuIntegrate(prevDb: number, targetDb: number, dtSecs: number, tauSecs = 0.065): number {
  const a = 1 - Math.exp(-dtSecs / tauSecs);
  const prevLin = Math.pow(10, prevDb / 20);
  const targetLin = Math.pow(10, targetDb / 20);
  const lin = prevLin + (targetLin - prevLin) * a;
  return lin <= 1e-6 ? -120 : 20 * Math.log10(lin);
}

/* ---------- pan ---------- */

/** Pan law readout: -1 hard left .. +1 hard right, centre detent within `detent` of 0. */
export function panSnap(v: number, detent = 0.03): number {
  const c = clamp(v, -1, 1);
  return Math.abs(c) <= detent ? 0 : c;
}

export function fmtPan(v: number): string {
  const pct = Math.round(Math.abs(v) * 100);
  if (pct === 0) return "C";
  return `${v < 0 ? "L" : "R"} ${pct}`;
}
