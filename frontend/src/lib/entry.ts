import { clamp } from "./format";

/**
 * Read a number typed into a control that displays a formatted value ("35 %", "+3.0 dB", "2.50 kHz").
 * `shown` is the control's current display text, which tells us the unit the user is thinking in.
 * Returns null when nothing numeric was typed. The result is clamped to [min, max].
 */
export function parseEntry(typed: string, shown: string, min: number, max: number): number | null {
  const text = typed.trim().replace(",", ".").replace("−", "-");
  const m = /^([+-]?\d*\.?\d+(?:e[+-]?\d+)?)\s*(k|khz|hz|%|db|ms|s)?$/i.exec(text);
  if (!m) return null;
  let v = parseFloat(m[1]);
  if (!Number.isFinite(v)) return null;
  const unit = (m[2] ?? "").toLowerCase();
  if (unit === "k" || unit === "khz") v *= 1000;
  else if (unit === "" && /khz/i.test(shown) && Math.abs(v) < 100) v *= 1000; // "2.5" while showing kHz means 2.5 kHz
  if (unit === "%" || (unit === "" && /%/.test(shown))) v /= 100;
  if (unit === "s" && /ms/i.test(shown)) v *= 1000; // typed seconds into a millisecond control
  return clamp(v, min, max);
}
