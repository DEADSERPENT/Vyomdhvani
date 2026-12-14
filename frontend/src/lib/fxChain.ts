import type { Fx } from "../services/types";

/** The reorderable stages of the effects rack. The index is what the engine's `order` array holds. */
export const FX_STAGES = [
  { index: 0, key: "filters", label: "High / low-pass" },
  { index: 1, key: "comp", label: "Compressor" },
  { index: 2, key: "sat", label: "Saturation" },
  { index: 3, key: "width", label: "Stereo width" },
  { index: 4, key: "crossfeed", label: "Crossfeed" },
  { index: 5, key: "modulation", label: "Modulation" },
  { index: 6, key: "delay", label: "Delay" },
  { index: 7, key: "reverb", label: "Reverb" },
] as const;

export type FxStageKey = (typeof FX_STAGES)[number]["key"];

export const DEFAULT_ORDER: readonly number[] = FX_STAGES.map((s) => s.index);

/** True when `order` lists every stage exactly once (the engine ignores anything else). */
export function validOrder(order: readonly number[] | undefined): order is number[] {
  return !!order && order.length === FX_STAGES.length && new Set(order).size === FX_STAGES.length && order.every((i) => Number.isInteger(i) && i >= 0 && i < FX_STAGES.length);
}

/** The order the engine will actually use. */
export const effectiveOrder = (fx: Fx): number[] => (validOrder(fx.order) ? fx.order : [...DEFAULT_ORDER]);

export const stageEnabled = (fx: Fx, key: FxStageKey): boolean => (key === "filters" ? fx.filters.hpEnabled || fx.filters.lpEnabled : fx[key].enabled);

/** Move the stage at `position` one place earlier (-1) or later (+1); out-of-range moves change nothing. */
export function moveStage(order: readonly number[], position: number, delta: -1 | 1): number[] {
  const to = position + delta;
  const next = [...order];
  if (position < 0 || position >= next.length || to < 0 || to >= next.length) return next;
  [next[position], next[to]] = [next[to], next[position]];
  return next;
}
