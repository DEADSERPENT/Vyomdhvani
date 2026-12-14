// Custom speaker layouts for external speaker systems. No fixed channel count: a layout is any list of
// speakers, each with a position (azimuth, elevation, distance), the output channel it feeds, a role,
// and a trim and delay for time-alignment. The only ceiling is MAX_SPEAKERS, a sanity bound on what
// the editor and the renderer accept.
//
// Convention (same as crates/audio-spatial/src/model.rs): azimuth in degrees clockwise from the
// front (-180, 180], elevation in degrees up, distance in metres from the listener's head.

export const MAX_SPEAKERS = 256;
export const LAYOUT_VERSION = 1;
export const LAYOUT_FORMAT = "vyomdhvani-speaker-layout";

export type SpeakerKind = "full" | "height" | "sub";

export interface LayoutSpeaker {
  id: string;
  name: string;
  azimuthDeg: number;
  elevationDeg: number;
  distanceM: number;
  /** Zero-based output channel on the device or file. */
  output: number;
  kind: SpeakerKind;
  gainDb: number;
  delayMs: number;
  mute: boolean;
}

export interface CustomLayout {
  name: string;
  speakers: LayoutSpeaker[];
}

export interface Cartesian {
  x: number;
  y: number;
  z: number;
}

export interface Polar {
  azimuthDeg: number;
  elevationDeg: number;
  distanceM: number;
}

/** Wrap an angle to (-180, 180]. */
export function wrapDeg(a: number): number {
  const w = ((((a + 180) % 360) + 360) % 360) - 180;
  return w === -180 ? 180 : w;
}

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
const rad = (d: number) => (d * Math.PI) / 180;
const deg = (r: number) => (r * 180) / Math.PI;

/** Position relative to the listener's head: +x right, +y up, -z forward. */
export function toCartesian(p: Polar): Cartesian {
  const az = rad(p.azimuthDeg), el = rad(p.elevationDeg);
  return { x: p.distanceM * Math.cos(el) * Math.sin(az), y: p.distanceM * Math.sin(el), z: -p.distanceM * Math.cos(el) * Math.cos(az) };
}

export function fromCartesian(c: Cartesian): Polar {
  const d = Math.hypot(c.x, c.y, c.z);
  if (d === 0) return { azimuthDeg: 0, elevationDeg: 0, distanceM: 0 };
  const el = deg(Math.asin(clamp(c.y / d, -1, 1)));
  const az = c.x === 0 && c.z === 0 ? 0 : deg(Math.atan2(c.x, -c.z));
  return { azimuthDeg: wrapDeg(az), elevationDeg: el, distanceM: d };
}

// ---------------------------------------------------------------- building

let counter = 0;
const newId = () => `s${Date.now().toString(36)}${(counter++).toString(36)}`;

export function makeSpeaker(p: Partial<LayoutSpeaker> & { name: string; output: number }): LayoutSpeaker {
  return {
    id: p.id ?? newId(),
    name: p.name,
    azimuthDeg: wrapDeg(p.azimuthDeg ?? 0),
    elevationDeg: clamp(p.elevationDeg ?? 0, -90, 90),
    distanceM: Math.max(0.1, p.distanceM ?? 3),
    output: Math.max(0, Math.floor(p.output)),
    kind: p.kind ?? "full",
    gainDb: p.gainDb ?? 0,
    delayMs: Math.max(0, p.delayMs ?? 0),
    mute: p.mute ?? false,
  };
}

type Row = [name: string, az: number, el: number, kind?: SpeakerKind];

/** Build a layout from rows in output order (row 0 feeds output channel 0). */
function fromRows(name: string, rows: Row[], distance = 3): CustomLayout {
  return {
    name,
    speakers: rows.map(([n, az, el, kind], i) => makeSpeaker({ id: `${name}-${i}`, name: n, azimuthDeg: az, elevationDeg: el, distanceM: kind === "sub" ? 1.5 : distance, output: i, kind: kind ?? (el >= 25 ? "height" : "full") })),
  };
}

const L51: Row[] = [["FL", -30, 0], ["FR", 30, 0], ["FC", 0, 0], ["LFE", 0, 0, "sub"], ["BL", -110, 0], ["BR", 110, 0]];
const L71: Row[] = [["FL", -30, 0], ["FR", 30, 0], ["FC", 0, 0], ["LFE", 0, 0, "sub"], ["BL", -150, 0], ["BR", 150, 0], ["SL", -90, 0], ["SR", 90, 0]];

/**
 * Preset layouts. Standard ones follow ITU-R BS.775 and BS.2051; the immersive ones (Atmos-style,
 * 22.2) use common published angles and are approximations to start from, not a certification.
 * Edit any speaker to match the room.
 */
export const PRESETS: Record<string, () => CustomLayout> = {
  Stereo: () => fromRows("Stereo", [["L", -30, 0], ["R", 30, 0]]),
  Quad: () => fromRows("Quad", [["FL", -45, 0], ["FR", 45, 0], ["BL", -135, 0], ["BR", 135, 0]]),
  "5.1": () => fromRows("5.1", L51),
  "7.1": () => fromRows("7.1", L71),
  "7.1.4": () =>
    fromRows("7.1.4", [...L71, ["TFL", -45, 45], ["TFR", 45, 45], ["TBL", -135, 45], ["TBR", 135, 45]]),
  "9.1.6": () =>
    fromRows("9.1.6", [
      ["FL", -30, 0], ["FR", 30, 0], ["FC", 0, 0], ["LFE", 0, 0, "sub"], ["BL", -135, 0], ["BR", 135, 0], ["SL", -90, 0], ["SR", 90, 0],
      ["WL", -60, 0], ["WR", 60, 0],
      ["TFL", -45, 45], ["TFR", 45, 45], ["TML", -90, 45], ["TMR", 90, 45], ["TBL", -135, 45], ["TBR", 135, 45],
    ]),
  "22.2": () =>
    fromRows("22.2", [
      // upper layer
      ["TpFL", -45, 35], ["TpFR", 45, 35], ["TpFC", 0, 35], ["TpC", 0, 90], ["TpBL", -135, 35], ["TpBR", 135, 35],
      ["TpSiL", -90, 35], ["TpSiR", 90, 35], ["TpBC", 180, 35],
      // middle layer
      ["FL", -30, 0], ["FR", 30, 0], ["FC", 0, 0], ["FLc", -15, 0], ["FRc", 15, 0], ["BL", -135, 0], ["BR", 135, 0], ["BC", 180, 0],
      ["SiL", -90, 0], ["SiR", 90, 0],
      // lower layer and the two LFE channels
      ["BtFC", 0, -25], ["BtFL", -45, -25], ["BtFR", 45, -25], ["LFE1", -90, 0, "sub"], ["LFE2", 90, 0, "sub"],
    ]),
  "Cube (8)": () =>
    fromRows("Cube (8)", [["F-L-Lo", -45, -35], ["F-R-Lo", 45, -35], ["B-L-Lo", -135, -35], ["B-R-Lo", 135, -35], ["F-L-Hi", -45, 35], ["F-R-Hi", 45, 35], ["B-L-Hi", -135, 35], ["B-R-Hi", 135, 35]]),
};

export const PRESET_NAMES = Object.keys(PRESETS);

/** A ring of `n` equally spaced speakers at ear height, starting straight ahead. */
export function ringLayout(n: number, distance = 3): CustomLayout {
  const count = clamp(Math.floor(n), 1, MAX_SPEAKERS);
  return fromRows(`Ring ${count}`, Array.from({ length: count }, (_, i) => [`S${i + 1}`, wrapDeg((360 * i) / count), 0] as Row), distance);
}

/** A dome: horizontal ring plus rings of 8 and 4 above it. Handy as a starting point for a large array. */
export function domeLayout(distance = 3): CustomLayout {
  const rows: Row[] = [];
  const ring = (n: number, el: number, tag: string) => {
    for (let i = 0; i < n; i++) rows.push([`${tag}${i + 1}`, wrapDeg((360 * i) / n), el]);
  };
  ring(12, 0, "M");
  ring(8, 35, "U");
  ring(4, 65, "T");
  rows.push(["Zenith", 0, 90]);
  return fromRows("Dome (25)", rows, distance);
}

// ---------------------------------------------------------------- editing

export function addSpeaker(layout: CustomLayout, p: Partial<LayoutSpeaker> = {}): CustomLayout {
  if (layout.speakers.length >= MAX_SPEAKERS) return layout;
  const used = new Set(layout.speakers.map((s) => s.output));
  let output = p.output ?? 0;
  if (p.output === undefined) while (used.has(output)) output++;
  const names = new Set(layout.speakers.map((s) => s.name));
  let name = p.name;
  if (!name) {
    let i = layout.speakers.length + 1;
    while (names.has(`S${i}`)) i++;
    name = `S${i}`;
  }
  return { ...layout, speakers: [...layout.speakers, makeSpeaker({ ...p, name, output })] };
}

export function removeSpeaker(layout: CustomLayout, id: string): CustomLayout {
  return { ...layout, speakers: layout.speakers.filter((s) => s.id !== id) };
}

export function updateSpeaker(layout: CustomLayout, id: string, patch: Partial<LayoutSpeaker>): CustomLayout {
  return {
    ...layout,
    speakers: layout.speakers.map((s) => {
      if (s.id !== id) return s;
      const n = { ...s, ...patch };
      return {
        ...n,
        azimuthDeg: wrapDeg(Number.isFinite(n.azimuthDeg) ? n.azimuthDeg : s.azimuthDeg),
        elevationDeg: clamp(Number.isFinite(n.elevationDeg) ? n.elevationDeg : s.elevationDeg, -90, 90),
        distanceM: Math.max(0.1, Number.isFinite(n.distanceM) ? n.distanceM : s.distanceM),
        output: Math.max(0, Math.floor(Number.isFinite(n.output) ? n.output : s.output)),
        delayMs: Math.max(0, Number.isFinite(n.delayMs) ? n.delayMs : s.delayMs),
        gainDb: clamp(Number.isFinite(n.gainDb) ? n.gainDb : s.gainDb, -60, 24),
      };
    }),
  };
}

/** Number of output channels the layout needs: the highest output index plus one. */
export function channelCount(layout: CustomLayout): number {
  return layout.speakers.reduce((n, s) => Math.max(n, s.output + 1), 0);
}

/**
 * Time-align by distance: each speaker is delayed so every speaker's sound reaches the listener at the
 * same time as the farthest one. Returns delay in milliseconds per speaker id (speed of sound 343 m/s).
 */
export function distanceDelays(layout: CustomLayout, speedOfSound = 343): Record<string, number> {
  const far = layout.speakers.reduce((m, s) => Math.max(m, s.distanceM), 0);
  return Object.fromEntries(layout.speakers.map((s) => [s.id, ((far - s.distanceM) / speedOfSound) * 1000]));
}

/**
 * Where a new speaker should go: the middle of the widest empty gap between the directional speakers on
 * the ear plane, so adding speakers fills a room evenly. Falls back to straight ahead for an empty layout.
 */
export function suggestPosition(layout: CustomLayout): { azimuthDeg: number; elevationDeg: number; distanceM: number } {
  const dirs = layout.speakers.filter((s) => s.kind !== "sub" && Math.abs(s.elevationDeg) < 20);
  if (dirs.length === 0) return { azimuthDeg: 0, elevationDeg: 0, distanceM: layout.speakers[0]?.distanceM ?? 3 };
  const az = dirs.map((s) => wrapDeg(s.azimuthDeg)).sort((a, b) => a - b);
  let best = { gap: -1, mid: 0 };
  for (let i = 0; i < az.length; i++) {
    const a = az[i];
    const b = i + 1 < az.length ? az[i + 1] : az[0] + 360;
    const gap = b - a;
    if (gap > best.gap) best = { gap, mid: wrapDeg(a + gap / 2) };
  }
  const distance = dirs.reduce((m, s) => m + s.distanceM, 0) / dirs.length;
  return { azimuthDeg: Math.round(best.mid * 10) / 10, elevationDeg: 0, distanceM: Math.round(distance * 100) / 100 };
}

// ---------------------------------------------------------------- checking

export interface LayoutReport {
  errors: string[];
  warnings: string[];
}

/** Smallest angle between two directions, degrees. */
export function angularSeparationDeg(a: Polar, b: Polar): number {
  const p = toCartesian({ ...a, distanceM: 1 }), q = toCartesian({ ...b, distanceM: 1 });
  return deg(Math.acos(clamp(p.x * q.x + p.y * q.y + p.z * q.z, -1, 1)));
}

export function checkLayout(layout: CustomLayout, deviceChannels?: number): LayoutReport {
  const errors: string[] = [];
  const warnings: string[] = [];
  const sp = layout.speakers;
  if (sp.length === 0) errors.push("The layout has no speakers.");
  if (sp.length > MAX_SPEAKERS) errors.push(`The layout has ${sp.length} speakers; the limit is ${MAX_SPEAKERS}.`);

  const ids = new Set<string>();
  for (const s of sp) {
    if (ids.has(s.id)) errors.push(`Two speakers share the id "${s.id}".`);
    ids.add(s.id);
    if (!s.name.trim()) errors.push("A speaker has no name.");
    const nums = [s.azimuthDeg, s.elevationDeg, s.distanceM, s.output, s.gainDb, s.delayMs];
    if (nums.some((n) => !Number.isFinite(n))) errors.push(`"${s.name}" has a value that is not a number.`);
    if (s.distanceM <= 0) errors.push(`"${s.name}" must be more than 0 m away.`);
  }

  const byOutput = new Map<number, string[]>();
  for (const s of sp) byOutput.set(s.output, [...(byOutput.get(s.output) ?? []), s.name]);
  for (const [out, names] of byOutput) if (names.length > 1) warnings.push(`Output ${out + 1} feeds ${names.length} speakers (${names.join(", ")}); they will carry the same signal.`);

  const directional = sp.filter((s) => s.kind !== "sub");
  for (let i = 0; i < directional.length; i++) {
    for (let j = i + 1; j < directional.length; j++) {
      if (angularSeparationDeg(directional[i], directional[j]) < 1) warnings.push(`"${directional[i].name}" and "${directional[j].name}" are in the same direction.`);
    }
  }
  if (directional.length > 0 && !directional.some((s) => Math.abs(s.azimuthDeg) <= 45 && s.elevationDeg < 30)) warnings.push("No speaker in front of the listener: front-centred material will be panned to the nearest speakers.");
  if (directional.length > 0 && directional.length < 2) warnings.push("One directional speaker cannot position sound; add more speakers.");
  if (deviceChannels !== undefined) {
    const need = channelCount(layout);
    if (need > deviceChannels) warnings.push(`This layout needs ${need} output channels; the selected device offers ${deviceChannels}. Export to a multichannel file still works.`);
  }
  return { errors, warnings };
}

// ---------------------------------------------------------------- files

interface LayoutFile {
  format: typeof LAYOUT_FORMAT;
  version: number;
  layout: CustomLayout;
}

export function layoutToJson(layout: CustomLayout): string {
  const file: LayoutFile = { format: LAYOUT_FORMAT, version: LAYOUT_VERSION, layout };
  return JSON.stringify(file, null, 2);
}

const KINDS: SpeakerKind[] = ["full", "height", "sub"];
const num = (v: unknown, fallback: number) => (typeof v === "number" && Number.isFinite(v) ? v : fallback);

/** Parse and sanitise a layout file. Anything unknown is dropped; bad structure throws a readable error. */
export function layoutFromJson(text: string): CustomLayout {
  if (text.length > 2_000_000) throw new Error("That file is too large to be a speaker layout.");
  let raw: unknown;
  try {
    raw = JSON.parse(text);
  } catch {
    throw new Error("That is not a valid speaker-layout file (not JSON).");
  }
  const file = raw as Partial<LayoutFile>;
  if (!file || file.format !== LAYOUT_FORMAT) throw new Error("That file is not a Vyomdhvani speaker layout.");
  if (typeof file.version !== "number" || file.version > LAYOUT_VERSION) throw new Error("That layout was made by a newer version of Vyomdhvani.");
  const l = file.layout as Partial<CustomLayout> | undefined;
  if (!l || !Array.isArray(l.speakers)) throw new Error("The layout file has no speakers.");
  if (l.speakers.length > MAX_SPEAKERS) throw new Error(`The layout has more than ${MAX_SPEAKERS} speakers.`);
  const seen = new Set<string>();
  const speakers = l.speakers.map((s, i) => {
    const r = (s ?? {}) as Partial<LayoutSpeaker>;
    const kind = KINDS.includes(r.kind as SpeakerKind) ? (r.kind as SpeakerKind) : "full";
    let id = typeof r.id === "string" && r.id ? r.id.slice(0, 40) : newId();
    if (seen.has(id)) id = newId();
    seen.add(id);
    return makeSpeaker({
      id, name: (typeof r.name === "string" && r.name.trim() ? r.name.trim() : `S${i + 1}`).slice(0, 24),
      azimuthDeg: num(r.azimuthDeg, 0), elevationDeg: num(r.elevationDeg, 0), distanceM: num(r.distanceM, 3),
      output: num(r.output, i), kind, gainDb: clamp(num(r.gainDb, 0), -60, 24), delayMs: Math.max(0, num(r.delayMs, 0)), mute: r.mute === true,
    });
  });
  return { name: (typeof l.name === "string" && l.name.trim() ? l.name.trim() : "Imported layout").slice(0, 60), speakers };
}
