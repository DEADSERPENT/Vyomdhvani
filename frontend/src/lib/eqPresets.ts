// Starting-point EQ curves on the seven fixed bands (80 Hz shelf, 200, 500, 1k, 2.5k, 6k, 12 kHz shelf).
// Gains are deliberately moderate. Boosts add level, so match loudness before judging a curve, and the
// output limiter still protects the ceiling.

import type { Band } from "../services/types";

export interface EqPreset {
  name: string;
  hint: string;
  /** Gain in dB for each of the seven bands, low to high. */
  gains: number[];
}

export const EQ_PRESETS: EqPreset[] = [
  { name: "Warm", hint: "Fuller lows, softer top end", gains: [2.5, 1.5, 0.5, 0, -1, -2, -2.5] },
  { name: "Bright", hint: "More air and detail", gains: [-1, -0.5, 0, 0.5, 1.5, 3, 3.5] },
  { name: "Bass boost", hint: "Low shelf and low-mid lift", gains: [6, 3, 0, 0, 0, 0, 0] },
  { name: "Vocal presence", hint: "Pushes voices forward", gains: [-2, -1, -1, 1.5, 3.5, 1.5, 0] },
  { name: "Loudness", hint: "Smile curve for low listening levels", gains: [5, 1.5, -1, -1.5, 0, 2.5, 4] },
  { name: "Speech clarity", hint: "Dialogue and podcasts", gains: [-6, -3, -1, 1.5, 4, 2, -2] },
  { name: "Cinema", hint: "Weighty lows, clear dialogue band", gains: [4, 1, -1, 1, 2, 0.5, 2] },
  { name: "Acoustic", hint: "Natural body, gentle sparkle", gains: [1.5, 0.5, 0, 0, 1, 1.5, 2] },
  { name: "Club", hint: "Punchy lows, scooped mids, bright top", gains: [5, -1, -1.5, 0, 1, 2, 3] },
  { name: "Late night", hint: "Less low end for quiet rooms", gains: [-5, -2, 0, 0, 1, 1, 0] },
];

/** Apply a preset's gains to a band list, keeping each band's type, frequency and Q. */
export function applyPreset(bands: Band[], preset: Pick<EqPreset, "gains">): Band[] {
  return bands.map((b, i) => ({ ...b, gainDb: preset.gains[i] ?? 0 }));
}

/** The preset whose gains match the bands (within 0.05 dB), if any. */
export function matchingPreset(bands: Band[]): EqPreset | null {
  return EQ_PRESETS.find((p) => bands.length === p.gains.length && bands.every((b, i) => Math.abs(b.gainDb - p.gains[i]) < 0.05)) ?? null;
}
