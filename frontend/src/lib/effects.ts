// The effects of a channel's rack. What there is, with every setting and its range, is the host's table (`session-model/src/rack.rs`),
// written out to `effects.json`; here is how it is shown.
import table from "./effects.json";

export interface EffectSetting { id: string; name: string; min: number; max: number; default: number; log: boolean; unit: string; choices?: string[]; moves: boolean }
export interface Effect { id: string; name: string; group: string; about: string; keyed: boolean; file: boolean; settings: EffectSetting[] }

/** One effect on a channel. Only the settings that are not at their default are in `values`. */
export interface RackInsert { id: string; kind: string; enabled: boolean; values?: Record<string, number>; key?: string | null; media?: string | null; /** The preset its settings came from. */ preset?: string | null }

export const EFFECTS = table as Effect[];
export const MAX_INSERTS = 16;
const BY_ID = new Map(EFFECTS.map((e) => [e.id, e]));
export const effectOf = (kind: string): Effect => BY_ID.get(kind) ?? { id: kind, name: kind, group: "", about: "", keyed: false, file: false, settings: [] };
export const EFFECT_GROUPS = [...new Set(EFFECTS.map((e) => e.group))].map((name) => ({ name, effects: EFFECTS.filter((e) => e.group === name) }));

export const valueOf = (x: RackInsert, s: EffectSetting) => x.values?.[s.id] ?? s.default;
/** With one setting changed; back at its default it is not kept. */
export function withValue(x: RackInsert, s: EffectSetting, v: number): RackInsert {
  const values = { ...x.values };
  if (Math.abs(v - s.default) < 1e-9) delete values[s.id]; else values[s.id] = v;
  return { ...x, values };
}

/** A new effect. Its id is unlike any other's, so channels that are linked never take two for one. */
export const newInsert = (kind: string, values: Record<string, number> = {}): RackInsert => ({ id: `e-${crypto.getRandomValues(new Uint32Array(2)).reduce((a, n) => a + n.toString(36), "")}`, kind, enabled: true, values: { ...values } });

const sign = (v: number, d: number) => `${Number(v.toFixed(d)) > 0 ? "+" : Number(v.toFixed(d)) < 0 ? "−" : ""}${Math.abs(v).toFixed(d)}`;
const VOWELS = ["A", "E", "I", "O", "U"];

export function showSetting(s: EffectSetting, v: number): string {
  if (s.choices) return s.choices[Math.round(v)] ?? "";
  if (s.id === "vowel") { const a = Math.min(4, Math.floor(v)), part = Math.round((v - a) * 100); return part ? `${VOWELS[a]}–${VOWELS[a + 1]} ${part}%` : VOWELS[a]; }
  switch (s.unit) {
    case "db": return `${sign(v, 1)} dB`;
    case "hz": { const a = Math.abs(v), t = a < 10 ? a.toFixed(2) : a < 1000 ? a.toFixed(s.min < 0 || s.min < 20 && a < 100 ? 1 : 0) : (a / 1000).toFixed(a < 10_000 ? 2 : 1); return `${v < 0 ? "−" : ""}${t} ${a < 1000 ? "Hz" : "kHz"}`; }
    case "ms": return v < 10 ? `${v.toFixed(v < 1 ? 2 : 1)} ms` : `${Math.round(v)} ms`;
    case "secs": return `${v.toFixed(v < 1 ? 2 : 1)} s`;
    case "percent": return `${sign(v * 100, 0).replace("+", "")}%`;
    case "ratio": return `${v.toFixed(1)} : 1`;
    case "semitones": return `${sign(v, Number.isInteger(Number(v.toFixed(2))) ? 0 : 1)} st`;
    case "cents": return `${sign(v, 0)} ct`;
  }
  if (s.min === -1 && s.max === 1) return Math.abs(v) < 0.005 ? "C" : `${v < 0 ? "L" : "R"}${Math.round(Math.abs(v) * 100)}`;
  return v.toFixed(s.max > 18 ? 0 : v < 10 && s.log ? 2 : 1);
}

export const stepOf = (s: EffectSetting): number => {
  if (s.choices) return 1;
  switch (s.unit) {
    case "db": case "ratio": return 0.1;
    case "hz": return s.min >= 20 || s.min < 0 ? 1 : 0.01;
    case "ms": return s.min >= 1 || s.min === 0 ? 1 : 0.05;
    case "secs": return 0.05;
    case "semitones": return s.max > 12 ? 1 : 0.1;
    case "cents": return 1;
    default: return 0.01;
  }
};

/** Starting points of an effect. */
export const EFFECT_PRESETS: Record<string, { name: string; values: Record<string, number> }[]> = {
  graphicEq: [
    { name: "Smile", values: { b1: 4, b2: 3.5, b3: 2, b5: -2, b6: -2, b9: 2.5, b10: 3.5 } },
    { name: "Speech", values: { b1: -12, b2: -8, b3: -3, b7: 2, b8: 2.5 } },
  ],
  dynamicEq: [
    { name: "Tame harshness", values: { f3: 3200, q3: 2, t3: -32, r3: -6 } },
    { name: "Hold the boom", values: { f1: 140, q1: 1.4, t1: -28, r1: -8 } },
  ],
  filter: [
    { name: "Telephone", values: { type: 2, freq: 1400, res: 0.05 } },
    { name: "Dark and resonant", values: { slope: 1, freq: 600, res: 0.55 } },
    { name: "Mains hum notch", values: { type: 3, freq: 50, res: 0.7 } },
  ],
  dynamics: [
    { name: "Peak control", values: { threshold: -18, ratio: 6, attack: 1, release: 60, ahead: 2 } },
    { name: "Noise down between words", values: { mode: 1, threshold: -42, ratio: 2.5, range: 18, attack: 3, release: 200 } },
    { name: "Lift quiet detail", values: { mode: 2, threshold: -36, ratio: 2, range: 10, attack: 20, release: 250 } },
    { name: "More punch", values: { mode: 3, threshold: -20, ratio: 1.5, range: 6, attack: 1, release: 80 } },
  ],
  multiband: [
    { name: "Master glue", values: { t1: -22, r1: 1.6, t2: -22, r2: 1.4, t3: -24, r3: 1.4, t4: -26, r4: 1.6, attack: 25 } },
    { name: "Tight low end", values: { t1: -28, r1: 4, g1: 2, r2: 1, r3: 1, r4: 1 } },
  ],
  deEsser: [{ name: "Voice", values: {} }, { name: "Strong", values: { threshold: -36, range: 14 } }],
  transient: [{ name: "Snappy drums", values: { attack: 6, sustain: -5 } }, { name: "Softer hit, longer ring", values: { attack: -5, sustain: 6 } }],
  space: [
    { name: "Vocal plate", values: { decay: 1.6, predelay: 25, lowCut: 200, mix: 0.2 } },
    { name: "Guitar spring", values: { type: 2, decay: 2.2, mix: 0.3 } },
    { name: "Large chamber", values: { type: 0, decay: 3.5, predelay: 30, damping: 0.3 } },
  ],
  multitap: [{ name: "Galloping", values: { t1: 125, t2: 250, t3: 312, t4: 500, l3: 0.5 } }, { name: "Wide pair", values: { t1: 18, l1: 0.8, p1: -1, t2: 27, l2: 0.8, p2: 1, l3: 0, l4: 0, mix: 0.5 } }],
  tapeDelay: [
    { name: "Slapback", values: { time: 110, feedback: 0, mix: 0.35 } },
    { name: "Vintage echo", values: { time: 380, feedback: 0.45, wear: 0.6, drift: 0.35, mix: 0.3 } },
    { name: "Runaway", values: { time: 260, feedback: 0.95, wear: 0.5, drift: 0.4, drive: 0.6 } },
  ],
  vibrato: [{ name: "Singer", values: { rate: 5.5, depth: 35 } }, { name: "Seasick", values: { rate: 0.7, depth: 90 } }],
  tremolo: [{ name: "Amplifier", values: { rate: 5.5, depth: 0.55 } }, { name: "Auto-pan", values: { rate: 0.4, depth: 0.8, spread: 1 } }, { name: "Chopped", values: { rate: 8, depth: 1, square: 1 } }],
  vocoder: [{ name: "Robot", values: { noise: 0.1 } }, { name: "Whisper", values: { noise: 1 } }],
  drive: [
    { name: "Warm edge", values: { drive: 6, tone: 12000, output: -4, mix: 0.6 } },
    { name: "Fuzz face", values: { type: 1, drive: 24, tone: 5000, output: -12 } },
    { name: "Folded wave", values: { type: 2, drive: 6, c1: 0.7, c2: 1, c3: 0.3, c4: -0.4, output: -8 } },
  ],
  crusher: [{ name: "8-bit game", values: { bits: 8, rate: 11025 } }, { name: "Old sampler", values: { bits: 12, rate: 26000 } }],
  exciter: [{ name: "Air", values: { freq: 7000, amount: 0.3, even: 0.2 } }, { name: "Presence", values: { freq: 3000, amount: 0.35, even: 0.6 } }],
  pitch: [{ name: "Octave down", values: { shift: -12 } }, { name: "Thicken", values: { fine: 9, mix: 0.5 } }],
  harmonizer: [
    { name: "Major chord", values: { s1: 4, s2: 7 } },
    { name: "Minor chord", values: { s1: 3, s2: 7 } },
    { name: "Fifth and octave", values: { s1: 7, s2: 12 } },
  ],
  octaver: [{ name: "Sub bass", values: { down1: 0.7, down2: 0.3 } }, { name: "Twelve string", values: { down1: 0, up: 0.5 } }],
  granular: [
    { name: "Cloud", values: { size: 180, density: 8, reach: 800, scatter: 0.7, spread: 1, mix: 0.6 } },
    { name: "Shimmer", values: { size: 140, density: 8, pitch: 12, scatter: 0.5, spread: 0.9, mix: 0.35 } },
    { name: "Backwards", values: { size: 300, reverse: 1, density: 4, reach: 600, mix: 1 } },
  ],
  denoise: [{ name: "Room tone", values: { amount: 9 } }, { name: "Tape hiss", values: { amount: 16, sense: 2 } }],
};

/** Which preset an effect is set to: the one its settings are exactly, else the one it was last given, as changed since. */
export function presetInUse(x: RackInsert): { name: string; changed: boolean } | null {
  const e = effectOf(x.kind), all = EFFECT_PRESETS[x.kind] ?? [];
  // on a bus an effect is given fully wet, whatever the preset says: its mix does not count
  const same = (values: Record<string, number>) => e.settings.every((s) => Math.abs(valueOf(x, s) - (values[s.id] ?? s.default)) < 1e-6 || (s.id === "mix" && valueOf(x, s) === 1));
  const last = all.find((p) => p.name === x.preset);
  if (last && same(last.values)) return { name: last.name, changed: false };
  const exact = Object.keys(x.values ?? {}).length ? all.find((p) => same(p.values)) : undefined;
  if (exact) return { name: exact.name, changed: false };
  return last && Object.keys(x.values ?? {}).length ? { name: last.name, changed: true } : null;
}

export interface SettingBlock { name: string | null; items: { s: EffectSetting; label: string }[] }
const NOUN: Record<string, string> = { dynamicEq: "Band", multitap: "Echo", harmonizer: "Voice" };
const LETTERS: Record<string, string> = { linearEq: "fgq", sidesEq: "fgq", dynamicEq: "fqtr", multiband: "trg", multitap: "tlp", harmonizer: "slp" };
const cap = (t: string) => t[0].toUpperCase() + t.slice(1);

/** The settings of an effect as they are laid out: those of one band, echo or voice together under its name. */
export function layoutOf(e: Effect, x: RackInsert): SettingBlock[] {
  const out: SettingBlock[] = [];
  let at = "";
  for (const s of e.settings) {
    // the drawn curve belongs to the waveshaper alone
    if (e.id === "drive" && /^c\d$/.test(s.id) && Math.round(x.values?.type ?? 0) !== 2) continue;
    const m = /^([ab]?)([a-z])(\d)$/.exec(s.id);
    const band = m && LETTERS[e.id]?.includes(m[2]) ? m[1] + m[3] : "";
    const words = s.name.split(" "), last = words.pop() ?? s.name;
    const block = band ? (NOUN[e.id] ? `${NOUN[e.id]} ${last}` : words.join(" ")) : null;
    if (!out.length || band !== at) out.push({ name: block, items: [] });
    at = band;
    const label = !band ? s.name : NOUN[e.id] ? (e.id === "harmonizer" && s.id[0] === "s" ? "Pitch" : words.join(" ")) : cap(last);
    out[out.length - 1].items.push({ s, label });
  }
  return out;
}
