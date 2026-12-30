// Parts: patterns played by instruments. What there is, with every setting and its range, is the host's table
// (`session-model/src/instrument.rs`), written out to `instruments.json`; here are the sounds and patterns to start from.
import table from "./instruments.json";
import type { Effect, EffectSetting, SettingBlock } from "./effects";

export interface Note { step: number; length: number; pitch: number; velocity: number }
export interface Pattern { steps: number; perBeat: number; repeats: number; swing: number; notes: Note[] }
/** A recording, and the notes and strengths it is for. `media` is its id in the session, or the path of a file it has not got yet. */
export interface Zone { media: string; root: number; low: number; high: number; soft: number; loud: number; gainDb: number }
export interface Layer { kind: string; enabled: boolean; gainDb: number; pan: number; transpose: number; low: number; high: number; values?: Record<string, number>; zones?: Zone[]; preset?: string | null }
export interface Recipe { name: string; bpm: number; pattern: Pattern; layers: Layer[] }

export const INSTRUMENTS = table as Effect[];
const BY_ID = new Map(INSTRUMENTS.map((e) => [e.id, e]));
export const instrumentOf = (kind: string): Effect => BY_ID.get(kind) ?? { id: kind, name: kind, group: "", about: "", keyed: false, file: false, settings: [] };
export const INSTRUMENT_GROUPS = [...new Set(INSTRUMENTS.map((e) => e.group))].map((name) => ({ name, kinds: INSTRUMENTS.filter((e) => e.group === name) }));

export const MAX_LAYERS = 16, MAX_ZONES = 128, MAX_STEPS = 256, MAX_REPEATS = 256;

type Values = Record<string, number>;
export const newLayer = (kind: string, values: Values = {}, rest: Partial<Layer> = {}): Layer => ({ kind, enabled: true, gainDb: 0, pan: 0, transpose: 0, low: 0, high: 127, values: { ...values }, ...rest });
export const newZone = (media: string, root = 60, low = 0, high = 127): Zone => ({ media, root, low, high, soft: 0, loud: 1, gainDb: 0 });

export const layerValue = (l: Layer, s: EffectSetting) => l.values?.[s.id] ?? s.default;
/** With one setting changed; back at its default it is not kept. */
export function withLayerValue(l: Layer, s: EffectSetting, v: number): Layer {
  const values = { ...l.values };
  if (Math.abs(v - s.default) < 1e-9) delete values[s.id]; else values[s.id] = v;
  return { ...l, values };
}

const PARTS: [string, RegExp][] = [
  ["LFO", /^lfo/], ["Unison", /^(voices|detune|spread)$/], ["Level", /^(attack|decay|sustain|release|velocity)$/],
  ["Filter", /^(filter|slope|cutoff|res|track|low|high|fAmount|fAttack|fDecay|fSustain)$/],
  ["Bend", /^(ratio\d|fine2|amount\d|feedback|mDecay|mSustain|bright)$/], ["Loop", /^loop/],
];
/** The settings of an instrument as they are laid out: those that belong together under one name. */
export function instrumentLayout(e: Effect): SettingBlock[] {
  const out: SettingBlock[] = [];
  for (const s of e.settings) {
    const name = (e.id === "analog" && /2$/.test(s.id) ? undefined : PARTS.find(([, r]) => r.test(s.id))?.[0]) ?? "Source";
    let b = out.find((x) => x.name === name);
    if (!b) out.push((b = { name, items: [] }));
    b.items.push({ s, label: s.name.replace(/^F /, "").replace(/^./, (c) => c.toUpperCase()) });
  }
  return out.sort((a, b) => ORDER.indexOf(a.name!) - ORDER.indexOf(b.name!));
}
const ORDER = ["Source", "Bend", "Loop", "Unison", "Filter", "LFO", "Level"];

/** Sounds to start from. */
export const SOUND_PRESETS: Record<string, { name: string; values: Values }[]> = {
  analog: [
    { name: "Round bass", values: { wave2: 1, blend: 0.35, sub: 0.5, cutoff: 320, res: 0.2, fAmount: 22, fDecay: 240, fSustain: 0.1, decay: 500, sustain: 0.6, release: 90 } },
    { name: "Acid line", values: { blend: 0, cutoff: 260, res: 0.75, fAmount: 40, fDecay: 180, fSustain: 0, decay: 260, sustain: 0.5, release: 40 } },
    { name: "Wide pad", values: { voices: 5, detune: 18, spread: 1, cutoff: 1400, res: 0.1, fAmount: 10, fAttack: 900, fDecay: 3000, fSustain: 0.6, attack: 700, decay: 2000, sustain: 0.85, release: 1800 } },
    { name: "Brass section", values: { voices: 3, detune: 9, cutoff: 700, fAmount: 28, fAttack: 60, fDecay: 500, fSustain: 0.6, attack: 25, sustain: 0.85, release: 180 } },
    { name: "Bright lead", values: { wave2: 1, tune2: 12, blend: 0.3, cutoff: 6000, lfoRate: 5.5, lfoPitch: 12, attack: 6, sustain: 0.8, release: 160 } },
    { name: "Short pluck", values: { voices: 2, cutoff: 900, fAmount: 36, fDecay: 160, fSustain: 0, decay: 320, sustain: 0, release: 260 } },
  ],
  fm: [
    { name: "Electric piano", values: { ratio2: 1, amount2: 1.8, ratio3: 14, amount3: 0.4, shape: 1, mDecay: 700, mSustain: 0.1, bright: 0.8, decay: 2600, sustain: 0, release: 350 } },
    { name: "Bell", values: { ratio2: 3.5, amount2: 4, mDecay: 2600, mSustain: 0, decay: 5000, sustain: 0, release: 3000 } },
    { name: "Solid bass", values: { ratio2: 1, amount2: 3, feedback: 0.25, mDecay: 180, mSustain: 0.1, decay: 700, sustain: 0.4, release: 80 } },
    { name: "Organ", values: { shape: 1, ratio2: 2, ratio3: 3, amount2: 1, amount3: 0.7, mSustain: 1, sustain: 1, release: 60, velocity: 0.1 } },
    { name: "Metal", values: { ratio2: 1.41, ratio3: 5.3, amount2: 7, amount3: 5, mDecay: 1500, decay: 2200, sustain: 0, release: 900 } },
  ],
  wavetable: [
    { name: "Slow morph", values: { voices: 5, detune: 14, lfoRate: 0.15, lfoMove: 0.7, attack: 500, release: 1500, cutoff: 9000 } },
    { name: "Talking", values: { table: 2, position: 0.1, move: 0.8, mDecay: 500, voices: 1, attack: 10, release: 150 } },
    { name: "Glass keys", values: { table: 4, position: 0.6, move: -0.5, mDecay: 1200, voices: 2, attack: 2, decay: 2400, sustain: 0, release: 900 } },
    { name: "Reso sweep", values: { table: 3, position: 0.05, move: 0.9, mDecay: 1800, res: 0.4, cutoff: 7000, release: 300 } },
  ],
  sampler: [
    { name: "One shot", values: { whole: 1 } },
    { name: "Backwards", values: { reverse: 1, whole: 1 } },
    { name: "Held loop", values: { loop: 1, attack: 40, release: 400 } },
    { name: "Drum pad", values: { whole: 1, fixed: 1 } },
  ],
  grains: [
    { name: "Frozen moment", values: { travel: 0, spray: 0.02, size: 140, density: 50, attack: 400, release: 1800 } },
    { name: "Cloud", values: { spray: 0.3, size: 220, density: 60, scatter: 0.1, spread: 1, attack: 900, release: 2500 } },
    { name: "Scattered", values: { spray: 0.6, size: 40, density: 14, scatter: 5, backwards: 0.4, spread: 1 } },
  ],
  tone: [
    { name: "1 kHz line-up", values: { fixed: 1, velocity: 0 } },
    { name: "Rise", values: { fixed: 1, freq: 120, to: 6000, glide: 2, attack: 40, release: 60 } },
    { name: "Fall", values: { fixed: 1, freq: 3000, to: 60, glide: 2, release: 60 } },
    { name: "Sub drop", values: { fixed: 1, freq: 110, to: 28, glide: 1, decay: 1200, sustain: 0.6, release: 400 } },
  ],
  noise: [
    { name: "Wind", values: { colour: 2, low: 120, high: 900, res: 0.5, attack: 1500, release: 2500 } },
    { name: "Surf", values: { colour: 1, high: 3500, attack: 2500, decay: 3000, sustain: 0.2, release: 3000 } },
    { name: "Riser", values: { colour: 0, low: 400, high: 900, fAmount: 48, fDecay: 4000, attack: 4000, release: 80 } },
    { name: "Steam", values: { colour: 3, low: 2500, attack: 30, release: 500 } },
  ],
};

/** Which preset a layer is set to, else the one it was last given, as changed since. */
export function soundInUse(l: Layer): { name: string; changed: boolean } | null {
  const e = instrumentOf(l.kind), all = SOUND_PRESETS[l.kind] ?? [];
  const same = (v: Values) => e.settings.every((s) => Math.abs(layerValue(l, s) - (v[s.id] ?? s.default)) < 1e-6);
  const exact = all.find((p) => p.name === l.preset && same(p.values)) ?? (Object.keys(l.values ?? {}).length ? all.find((p) => same(p.values)) : undefined);
  if (exact) return { name: exact.name, changed: false };
  return l.preset && Object.keys(l.values ?? {}).length ? { name: l.preset, changed: true } : null;
}

const drum = (pitch: number, name: string, kind: string, values: Values, rest: Partial<Layer> = {}): Layer => newLayer(kind, values, { low: pitch, high: pitch, preset: name, ...rest });
const KIT = (): Layer[] => [
  drum(36, "Kick", "tone", { fixed: 1, freq: 170, to: 48, glide: 1, attack: 0.5, decay: 210, sustain: 0, release: 60, velocity: 0.8 }, { gainDb: 2 }),
  drum(38, "Snare", "noise", { colour: 0, low: 900, high: 9000, attack: 0.5, decay: 150, sustain: 0, release: 60, velocity: 0.9 }, { gainDb: -5 }),
  drum(38, "Snare body", "tone", { fixed: 1, wave: 1, freq: 240, to: 175, glide: 1, attack: 0.5, decay: 110, sustain: 0, release: 40, velocity: 0.9 }, { gainDb: -4 }),
  drum(39, "Clap", "noise", { colour: 0, low: 800, high: 4200, res: 0.25, attack: 6, decay: 130, sustain: 0, release: 90, velocity: 0.9 }, { gainDb: -6, pan: -0.15 }),
  drum(42, "Closed hat", "noise", { colour: 3, low: 7000, attack: 0.5, decay: 40, sustain: 0, release: 20, velocity: 0.9 }, { gainDb: -14, pan: 0.2 }),
  drum(46, "Open hat", "noise", { colour: 3, low: 6000, attack: 0.5, decay: 380, sustain: 0, release: 160, velocity: 0.9 }, { gainDb: -15, pan: 0.2 }),
  drum(45, "Tom", "tone", { fixed: 1, freq: 190, to: 95, glide: 1, attack: 0.5, decay: 320, sustain: 0, release: 100, velocity: 0.8 }, { gainDb: -3, pan: -0.25 }),
];

const pattern = (steps: number, notes: Note[], rest: Partial<Pattern> = {}): Pattern => ({ steps, perBeat: 4, repeats: 1, swing: 0, notes, ...rest });
const hits = (pitch: number, steps: number[], velocity = 0.9): Note[] => steps.map((step) => ({ step, length: 1, pitch, velocity }));
const BEAT = [...hits(36, [0, 6, 8, 14]), ...hits(38, [4, 12]), ...hits(42, [0, 2, 4, 6, 8, 10, 12], 0.7), ...hits(46, [14], 0.6)];
const LINE: Note[] = [[0, 33], [3, 33], [6, 45], [8, 31], [11, 31], [14, 43]].map(([step, pitch]) => ({ step, pitch, length: 2, velocity: 0.85 }));
const CHORD = (step: number, length: number, ...p: number[]): Note[] => p.map((pitch) => ({ step, length, pitch, velocity: 0.7 }));
const from = (kind: string, name: string): Layer => newLayer(kind, SOUND_PRESETS[kind].find((p) => p.name === name)!.values, { preset: name });

export interface Starter { name: string; group: string; about: string; make: () => Omit<Recipe, "bpm"> }
/** Parts to start from: a sound with a pattern already on it. */
export const STARTERS: Starter[] = [
  { name: "Beat", group: "Drums", about: "An electronic kit with a bar of beat", make: () => ({ name: "Beat", pattern: pattern(16, BEAT.map((n) => ({ ...n })), { repeats: 4 }), layers: KIT() }) },
  { name: "Empty kit", group: "Drums", about: "The same kit, for a beat of your own", make: () => ({ name: "Drums", pattern: pattern(16, [], { repeats: 4 }), layers: KIT() }) },
  { name: "Bass", group: "Notes", about: "A bass synthesizer with a line", make: () => ({ name: "Bass", pattern: pattern(16, LINE.map((n) => ({ ...n })), { repeats: 4 }), layers: [from("analog", "Round bass")] }) },
  { name: "Keys", group: "Notes", about: "An electric piano with two chords", make: () => ({ name: "Keys", pattern: pattern(32, [...CHORD(0, 14, 57, 60, 64, 67), ...CHORD(16, 14, 53, 57, 60, 64)], { repeats: 2 }), layers: [from("fm", "Electric piano")] }) },
  { name: "Pad", group: "Notes", about: "Two wide sounds laid over each other", make: () => ({ name: "Pad", pattern: pattern(32, CHORD(0, 32, 45, 57, 60, 64), { repeats: 2 }), layers: [from("analog", "Wide pad"), { ...from("wavetable", "Slow morph"), gainDb: -6, transpose: 12 }] }) },
  { name: "Tone", group: "Signals", about: "A steady sine at a frequency you set", make: () => ({ name: "Tone", pattern: pattern(16, [{ step: 0, length: 16, pitch: 69, velocity: 0.5 }]), layers: [from("tone", "1 kHz line-up")].map((l) => ({ ...l, gainDb: -12 })) }) },
  { name: "Noise", group: "Signals", about: "Pink noise, or any other colour", make: () => ({ name: "Noise", pattern: pattern(16, [{ step: 0, length: 16, pitch: 60, velocity: 0.7 }]), layers: [newLayer("noise", {}, { gainDb: -12 })] }) },
];

const stem = (p: string) => (p.split(/[\\/]/).pop() ?? p).replace(/\.[^.]+$/, "");

/** A part that plays recordings: one alone over the whole keyboard, several each on a key of its own from C2 up. */
export function partFromFiles(files: string[], kind: "sampler" | "grains" = "sampler"): Omit<Recipe, "bpm"> {
  const one = files.length === 1;
  const zones = zonesFor(files, []);
  const first = zones[0].root;
  const values: Values = kind === "grains" ? {} : one ? {} : { whole: 1 };
  return {
    name: one ? stem(files[0]) : "Kit",
    pattern: pattern(16, kind === "grains" ? [{ step: 0, length: 16, pitch: first, velocity: 0.8 }] : [{ step: 0, length: one ? 4 : 1, pitch: first, velocity: 0.9 }]),
    layers: [newLayer(kind, values, { zones })],
  };
}
/** Places for more recordings beside those a layer has. */
export function zonesFor(files: string[], have: Zone[]): Zone[] {
  if (files.length === 1 && !have.length) return [newZone(files[0])];
  const from = have.length ? Math.max(...have.map((z) => z.high)) + 1 : 36;
  return files.slice(0, MAX_ZONES - have.length).map((f, i) => { const k = Math.min(127, (from > 127 ? 36 : from) + i); return newZone(f, k, k, k); });
}

const NAMES = ["C", "C♯", "D", "D♯", "E", "F", "F♯", "G", "G♯", "A", "A♯", "B"];
/** 60 is C4, 69 is A4. */
export const noteName = (p: number) => `${NAMES[p % 12]}${Math.floor(p / 12) - 1}`;
/** The note written as `c#3`, `Bb2` or a number; null when it is neither. */
export function parseNote(text: string): number | null {
  const t = text.trim();
  const m = /^([a-g])([#♯b♭]?)(-?\d)$/i.exec(t);
  const p = m ? { c: 0, d: 2, e: 4, f: 5, g: 7, a: 9, b: 11 }[m[1].toLowerCase()]! + (/[#♯]/.test(m[2]) ? 1 : m[2] ? -1 : 0) + (Number(m[3]) + 1) * 12 : /^\d+$/.test(t) ? Number(t) : NaN;
  return p >= 0 && p <= 127 ? p : null;
}
export const isBlack = (p: number) => [1, 3, 6, 8, 10].includes(p % 12);

/** What a layer is called in a list: its preset, its recording, or its instrument. */
export const layerName = (l: Layer, files: (media: string) => string) => l.preset ?? (l.zones?.length === 1 ? files(l.zones[0].media) : l.zones?.length ? `${l.zones.length} recordings` : instrumentOf(l.kind).name);

export interface Row { pitch: number; label: string; black: boolean }
/** The rows of the grid, highest first. A kit has one for each of its sounds; anything else has the keyboard. */
export function rowsOf(r: Recipe, files: (media: string) => string): { rows: Row[]; kit: boolean } {
  const own = new Map<number, string>();
  let kit = r.layers.length > 0;
  for (const l of r.layers) {
    if (l.low === l.high) { if (!own.has(l.low)) own.set(l.low, layerName(l, files)); }
    else if (l.zones?.length && l.zones.every((z) => z.low === z.high)) for (const z of l.zones) { if (!own.has(z.low)) own.set(z.low, files(z.media)); }
    else kit = false;
  }
  if (kit) {
    // a note no sound answers to still has a row, so it can be seen and taken away
    for (const n of r.pattern.notes) if (!own.has(n.pitch)) own.set(n.pitch, noteName(n.pitch));
    return { kit, rows: [...own].sort((a, b) => b[0] - a[0]).map(([pitch, label]) => ({ pitch, label, black: false })) };
  }
  const used = r.pattern.notes.map((n) => n.pitch);
  const low = Math.min(24, ...used), high = Math.max(96, ...used);
  return { kit, rows: Array.from({ length: high - low + 1 }, (_, i) => high - i).map((pitch) => ({ pitch, label: own.get(pitch) ?? noteName(pitch), black: isBlack(pitch) })) };
}

const tidy = (notes: Note[]) => [...notes].sort((a, b) => a.step - b.step || a.pitch - b.pitch);
export const noteAt = (p: Pattern, step: number, pitch: number) => p.notes.findIndex((n) => n.pitch === pitch && step >= n.step && step < n.step + Math.max(1, n.length));
/** With a note put in. What it covers on the same key gives way. */
export function putNote(p: Pattern, n: Note): Pattern {
  const length = Math.max(0.25, Math.min(n.length, p.steps - n.step)), end = n.step + length;
  const kept = p.notes.flatMap((o) => (o.pitch !== n.pitch || o.step >= end || o.step + o.length <= n.step ? [o] : o.step < n.step ? [{ ...o, length: n.step - o.step }] : []));
  return { ...p, notes: tidy([...kept, { ...n, length }]) };
}
export const dropNote = (p: Pattern, i: number): Pattern => ({ ...p, notes: p.notes.filter((_, k) => k !== i) });
/** Another number of steps: longer repeats nothing, shorter loses what no longer fits. */
export const withSteps = (p: Pattern, steps: number): Pattern => ({ ...p, steps, notes: p.notes.filter((n) => n.step < steps).map((n) => ({ ...n, length: Math.min(n.length, steps - n.step) })) });
/** Twice as long, with the second half a copy of the first. */
export const doubled = (p: Pattern): Pattern => (p.steps * 2 > MAX_STEPS ? p : { ...p, steps: p.steps * 2, notes: tidy([...p.notes, ...p.notes.map((n) => ({ ...n, step: n.step + p.steps }))]) });

/** How long the pattern plays, seconds, without what rings after it. */
export const patternSecs = (r: Recipe) => (r.pattern.steps * r.pattern.repeats * 60) / (r.bpm * r.pattern.perBeat);
