// Transfer curves for the DSP page. Each function mirrors the engine's own arithmetic
// (crates/audio-dsp/src/fx.rs and lib.rs), so the drawing is what the processor does, not an illustration.

import type { Fx } from "../services/types";

/** Compressor static curve: output level in dB for an input level in dB, including make-up gain. */
export function compressorOutDb(inDb: number, c: Fx["comp"]): number {
  const over = inDb - c.thresholdDb;
  const slope = 1 - 1 / Math.max(1, c.ratio);
  const knee = Math.max(0, c.kneeDb);
  let reduction: number;
  if (2 * over < -knee) reduction = 0;
  else if (knee > 0 && 2 * Math.abs(over) <= knee) reduction = (-slope * (over + knee / 2) ** 2) / (2 * knee);
  else reduction = -slope * over;
  return inDb + reduction + c.makeupDb;
}

/** Saturation transfer: output for an input in -1..1. `tanh(d x) / d` blended with the dry signal. */
export function saturationOut(x: number, s: Fx["sat"]): number {
  const drive = 10 ** (Math.min(36, Math.max(0, s.driveDb)) / 20);
  const mix = Math.min(1, Math.max(0, s.mix));
  const wet = Math.tanh(drive * x) / drive;
  return x + (wet - x) * mix;
}

type Coeffs = [number, number, number, number, number];

/** 2nd-order Butterworth, the same RBJ design the engine uses (Q = 1/sqrt 2). */
function butterworth(kind: "lp" | "hp", rate: number, f0: number): Coeffs {
  const w0 = (2 * Math.PI * Math.min(f0, rate * 0.49)) / rate;
  const c = Math.cos(w0);
  const al = Math.sin(w0) / (2 * Math.SQRT1_2);
  const a0 = 1 + al;
  const [b0, b1, b2] = kind === "lp" ? [(1 - c) / 2, 1 - c, (1 - c) / 2] : [(1 + c) / 2, -(1 + c), (1 + c) / 2];
  return [b0 / a0, b1 / a0, b2 / a0, (-2 * c) / a0, (1 - al) / a0];
}

function magnitude([b0, b1, b2, a1, a2]: Coeffs, rate: number, f: number): number {
  const w = (2 * Math.PI * f) / rate;
  const nr = b0 + b1 * Math.cos(w) + b2 * Math.cos(2 * w);
  const ni = -(b1 * Math.sin(w) + b2 * Math.sin(2 * w));
  const dr = 1 + a1 * Math.cos(w) + a2 * Math.cos(2 * w);
  const di = -(a1 * Math.sin(w) + a2 * Math.sin(2 * w));
  return Math.sqrt((nr * nr + ni * ni) / (dr * dr + di * di));
}

/** Combined response in dB of the enabled high-pass and low-pass at `f` Hz. 0 when both are off. */
export function filterResponseDb(f: number, rate: number, p: Fx["filters"]): number {
  let m = 1;
  if (p.hpEnabled) m *= magnitude(butterworth("hp", rate, p.hpHz), rate, f);
  if (p.lpEnabled) m *= magnitude(butterworth("lp", rate, p.lpHz), rate, f);
  return 20 * Math.log10(Math.max(m, 1e-9));
}

/** `n` log-spaced frequencies from 20 Hz to 20 kHz. */
export const logFreqs = (n: number): number[] => Array.from({ length: n }, (_, i) => 20 * 1000 ** (i / (n - 1)));
