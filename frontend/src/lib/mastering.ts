// Mastering checks: turn the engine's measurements into a short list of findings with a clear status each.
// The numbers come from the engine (BS.1770 loudness, true peak, crest factor, DC, silence, balance); the
// thresholds here are the conventional ones and each finding says what it is checking.

import type { Analysis, Params } from "../services/types";

export interface DeliveryTarget {
  id: string;
  label: string;
  /** Integrated loudness to aim for, LUFS. */
  lufs: number;
  /** Highest true peak allowed, dBTP. */
  truePeakDbtp: number;
  note: string;
}

export const TARGETS: DeliveryTarget[] = [
  { id: "streaming", label: "Streaming (-14 LUFS)", lufs: -14, truePeakDbtp: -1, note: "Spotify, YouTube and most streaming services normalise to about -14 LUFS." },
  { id: "apple", label: "Apple Music (-16 LUFS)", lufs: -16, truePeakDbtp: -1, note: "Sound Check aims for about -16 LUFS." },
  { id: "ebu", label: "EBU R128 broadcast (-23 LUFS)", lufs: -23, truePeakDbtp: -1, note: "European broadcast programme loudness, true peak at most -1 dBTP." },
  { id: "atsc", label: "ATSC A/85 broadcast (-24 LKFS)", lufs: -24, truePeakDbtp: -2, note: "US television, true peak at most -2 dBTP." },
  { id: "cd", label: "Loud master (-9 LUFS)", lufs: -9, truePeakDbtp: -0.3, note: "A competitive loud master; expect streaming services to turn it down." },
];

export const DEFAULT_TARGET = "streaming";

export type Status = "ok" | "warn" | "bad" | "info";

export interface Finding {
  id: string;
  label: string;
  value: string;
  status: Status;
  note: string;
}

const f1 = (v: number) => v.toFixed(1);
const signed = (v: number) => `${v >= 0 ? "+" : "−"}${Math.abs(v).toFixed(1)}`;

/** Gain that brings the integrated loudness to the target, dB; null when the programme is too quiet to measure. */
export function gainToTarget(a: Analysis, t: DeliveryTarget): number | null {
  return a.loudness.integratedLufs === null ? null : t.lufs - a.loudness.integratedLufs;
}

export function findings(a: Analysis, t: DeliveryTarget): Finding[] {
  const out: Finding[] = [];
  const l = a.loudness;

  if (l.integratedLufs === null) {
    out.push({ id: "loudness", label: "Integrated loudness", value: "too quiet or short", status: "info", note: "Under 400 ms or below the gate, so no gated loudness." });
  } else {
    const d = l.integratedLufs - t.lufs;
    out.push({
      id: "loudness", label: "Loudness vs target", value: `${f1(l.integratedLufs)} LUFS (${signed(d)} LU)`,
      status: Math.abs(d) <= 1 ? "ok" : Math.abs(d) <= 3 ? "warn" : "bad",
      note: d > 0.5 ? `${f1(d)} LU louder than ${t.lufs} LUFS: a service that normalises will turn it down.` : d < -0.5 ? `${f1(-d)} LU quieter than ${t.lufs} LUFS.` : `On target for ${t.label}.`,
    });
  }

  out.push({
    id: "truepeak", label: "True peak", value: `${f1(l.truePeakDbtp)} dBTP`,
    status: l.truePeakDbtp > 0 ? "bad" : l.truePeakDbtp > t.truePeakDbtp ? "warn" : "ok",
    note: l.truePeakDbtp > 0 ? "Over full scale: it will clip when decoded or converted." : l.truePeakDbtp > t.truePeakDbtp ? `Above the ${t.truePeakDbtp} dBTP ceiling for this target.` : `At or below the ${t.truePeakDbtp} dBTP ceiling.`,
  });

  if (l.rangeLu !== null) {
    out.push({ id: "lra", label: "Loudness range", value: `${f1(l.rangeLu)} LU`, status: l.rangeLu < 3 ? "info" : "ok", note: l.rangeLu < 3 ? "A very narrow range: heavily compressed." : "Dynamics are intact." });
  }

  const clip = a.checks.clippedSamples;
  out.push({ id: "clipping", label: "Clipped samples", value: String(clip), status: clip === 0 ? "ok" : clip < 10 ? "warn" : "bad", note: clip === 0 ? "No samples at full scale." : `${clip} samples at full scale in the source.` });

  const crest = a.checks.crestFactorDb.filter((c) => c > 0);
  if (crest.length) {
    const lowest = Math.min(...crest);
    out.push({ id: "crest", label: "Crest factor", value: `${f1(lowest)} dB`, status: lowest < 6 ? "warn" : "ok", note: lowest < 6 ? "Peaks are within 6 dB of the average level: little dynamic headroom left." : "Peak to average ratio is healthy." });
  }

  const dcWorst = Math.max(0, ...a.checks.dcOffset.map(Math.abs));
  out.push({ id: "dc", label: "DC offset", value: dcWorst.toExponential(1), status: dcWorst > 0.005 ? "bad" : dcWorst > 0.001 ? "warn" : "ok", note: dcWorst > 0.001 ? "A constant offset wastes headroom and can click at edits; a high-pass filter removes it." : "No measurable offset." });

  if (a.checks.balanceDb !== null) {
    const b = a.checks.balanceDb;
    out.push({ id: "balance", label: "Channel balance", value: `${signed(b)} dB L−R`, status: Math.abs(b) > 3 ? "bad" : Math.abs(b) > 1.5 ? "warn" : "ok", note: Math.abs(b) > 1.5 ? `The ${b > 0 ? "left" : "right"} channel is louder.` : "Left and right are balanced." });
  }

  if (a.lrCorrelation !== null) {
    const c = a.lrCorrelation;
    out.push({ id: "correlation", label: "Stereo correlation", value: c.toFixed(2), status: c < 0 ? "bad" : c < 0.3 ? "warn" : "ok", note: c < 0 ? "Left and right are mostly out of phase: the mix will cancel in mono." : c < 0.3 ? "Very wide: check the mono fold-down." : "Compatible with mono playback." });
  }

  const { leadingSilenceSecs: lead, trailingSilenceSecs: trail } = a.checks;
  out.push({
    id: "silence", label: "Leading and trailing silence", value: `${f1(lead)} s / ${f1(trail)} s`,
    status: lead > 2 || trail > 5 ? "warn" : "ok",
    note: lead > 2 ? "A long silent lead-in." : trail > 5 ? "A long silent tail." : "Reasonable start and end.",
  });
  const gaps = a.checks.silence.filter((s) => s.startSecs > 0 && s.endSecs < a.durationSecs - 0.05);
  if (gaps.length) out.push({ id: "gaps", label: "Silent gaps inside the programme", value: String(gaps.length), status: "warn", note: "Stretches of at least 0.5 s below -60 dBFS in the middle of the programme." });

  if (a.nonFinite > 0) out.push({ id: "nonfinite", label: "Invalid samples", value: String(a.nonFinite), status: "bad", note: "The decoder produced NaN or infinite values; they are treated as silence." });
  return out;
}

/** Worst status in a list. */
export function overall(list: Finding[]): Status {
  return list.some((f) => f.status === "bad") ? "bad" : list.some((f) => f.status === "warn") ? "warn" : "ok";
}

/** What the Mastering page can do about a finding with one press. */
export interface Fix {
  label: string;
  patch: Partial<Pick<Params, "gainDb" | "limiterEnabled" | "limiterCeilingDb">>;
  /** The processing already says this. */
  applied: boolean;
}

const GAIN_MIN = -24, GAIN_MAX = 24;
const r1 = (v: number) => Math.round(v * 10) / 10;

/**
 * The one-press repair for a finding, or null when there is none. Loudness is repaired with the output gain, which sits after the EQ
 * and the effects; the measurement is of the source, so the gain that brings the source to the target is the one to set. A true peak
 * over the ceiling is repaired by turning the limiter on with the target's ceiling.
 */
export function fixFor(f: Finding, a: Analysis, t: DeliveryTarget, p: Pick<Params, "gainDb" | "limiterEnabled" | "limiterCeilingDb">): Fix | null {
  if (f.status !== "warn" && f.status !== "bad") return null;
  if (f.id === "loudness") {
    const g = gainToTarget(a, t);
    if (g === null) return null;
    const gain = r1(Math.max(GAIN_MIN, Math.min(GAIN_MAX, g)));
    return { label: `Set gain to ${gain >= 0 ? "+" : "−"}${Math.abs(gain).toFixed(1)} dB`, patch: { gainDb: gain }, applied: Math.abs(p.gainDb - gain) < 0.05 };
  }
  if (f.id === "truepeak") {
    return {
      label: `Set the limiter ceiling to ${t.truePeakDbtp.toFixed(1)} dBTP`,
      patch: { limiterEnabled: true, limiterCeilingDb: t.truePeakDbtp },
      applied: p.limiterEnabled && p.limiterCeilingDb <= t.truePeakDbtp + 0.05,
    };
  }
  return null;
}
