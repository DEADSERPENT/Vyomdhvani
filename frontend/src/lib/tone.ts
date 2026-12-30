// The tone of a channel or a recording: what the host hears in it, and how its suggestions go onto a channel strip.
import { newInsert } from "./effects";
import { defaultStrip, type StudioStrip } from "./studio";

export type ToneSubject = { kind: "channel"; id: string } | { kind: "file"; path: string };
export type TonePart = "stereo" | "mono" | "left" | "right" | "side";
export interface ToneMove { what: "rumble" | "ring" | "tooMuch" | "tooLittle"; hz: number; gainDb: number; q: number }
/** A range where one of two sounds is lost under the other: how much of the time, and by how many dB. */
export interface Clash { fromHz: number; toHz: number; share: number; over: number }
export interface Tone {
  name: string;
  centres: number[];
  levels: number[];
  /** How alike the two sides are in each band: 1 the same, 0 unrelated, -1 opposite. */
  alike: number[];
  peaks: { hz: number; db: number; over: number }[];
  moves: ToneMove[];
  other: { name: string; levels: number[]; /** dB for each band of the curve EQ. */ toMatch: number[]; hides: Clash[]; hidden: Clash[] } | null;
}

export const hzText = (f: number) => (f < 1000 ? `${Math.round(f)} Hz` : `${(f / 1000).toFixed(f < 10_000 ? 2 : 1).replace(/\.?0+$/, "")} kHz`);
const NAMES = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"];
export const noteOf = (f: number) => { const p = Math.round(69 + 12 * Math.log2(f / 440)); return `${NAMES[((p % 12) + 12) % 12]}${Math.floor(p / 12) - 1}`; };
export const dbText = (v: number) => `${v > 0.049 ? "+" : v < -0.049 ? "−" : ""}${Math.abs(v).toFixed(1)} dB`;

export function moveText(m: ToneMove): { title: string; why: string } {
  switch (m.what) {
    case "rumble": return { title: `Low cut at ${hzText(m.hz)}`, why: "Rumble under the sound takes up room" };
    case "ring": return { title: `${dbText(m.gainDb)} at ${hzText(m.hz)}`, why: "One narrow frequency rings" };
    case "tooMuch": return { title: `${dbText(m.gainDb)} at ${hzText(m.hz)}`, why: "This range stands out from the rest" };
    default: return { title: `${dbText(m.gainDb)} at ${hzText(m.hz)}`, why: "This range is thin beside the rest" };
  }
}

/** A strip with a suggestion on it: the low cut, or the unused EQ band nearest to it. Null when every band is in use. */
export function withMove(strip: StudioStrip | undefined, m: ToneMove): StudioStrip | null {
  const s = strip ?? defaultStrip();
  if (m.what === "rumble") return { ...s, eq: { ...s.eq, enabled: true, lowCut: true, lowCutHz: Math.max(20, Math.min(1000, Math.round(m.hz))) } };
  // bands kept while the EQ was off would be heard again when it goes on
  const used = s.eq.bands.map((b) => s.eq.enabled && Math.abs(b.gainDb) > 0.049);
  const far = (f: number) => Math.abs(Math.log2(f / m.hz));
  const i = s.eq.bands.map((_, k) => k).filter((k) => !used[k]).sort((a, b) => far(s.eq.bands[a].freq) - far(s.eq.bands[b].freq))[0];
  if (i === undefined) return null;
  const bands = s.eq.bands.map((b, k) => (k === i ? { shape: "bell" as const, freq: Math.round(m.hz), gainDb: Math.round(m.gainDb * 10) / 10, q: Math.round(Math.min(18, Math.max(0.1, m.q)) * 100) / 100 } : used[k] ? b : { ...b, gainDb: 0 }));
  return { ...s, eq: { ...s.eq, enabled: true, lowCut: s.eq.enabled && s.eq.lowCut, bands } };
}

/** A strip with a match on it, in a Curve EQ. One that is there already is refined: what was measured has it in it. */
export function withMatch(strip: StudioStrip | undefined, toMatch: number[], name: string): StudioStrip {
  const s = strip ?? defaultStrip(), rack = s.rack ?? [];
  const at = rack.findIndex((x) => x.kind === "curveEq" && x.preset?.startsWith("Like "));
  const was = at >= 0 && rack[at].enabled ? rack[at].values ?? {} : {};
  const values: Record<string, number> = {};
  toMatch.forEach((db, i) => { const v = Math.round(Math.max(-18, Math.min(18, (was[`b${i + 1}`] ?? 0) * (was.amount ?? 1) + db)) * 10) / 10; if (v) values[`b${i + 1}`] = v; });
  const x = { ...(at >= 0 ? rack[at] : newInsert("curveEq")), enabled: true, preset: `Like ${name}`.slice(0, 60), values };
  return { ...s, rack: at >= 0 ? rack.map((r, i) => (i === at ? x : r)) : [...rack, x] };
}

const power = (levels: number[]) => 10 * Math.log10(levels.reduce((a, v) => a + 10 ** (v / 10), 0) + 1e-20);
/** How far to move the second trace so that both hold the same power: then only their tone is compared. */
export const levelOut = (a: number[], b: number[]) => power(a) - power(b);
