// Speaker calibration: each speaker's distance, level and polarity, kept for the output they hang on. Listening only.
import type { Device, SpeakerSetting } from "../services/types";

export interface SpeakerCal { distanceM: number; trimDb: number; invert: boolean }
/** One output: whether its calibration is used, its reference level, and its speakers by layout. */
export interface Room { on: boolean; referenceDb: number | null; layouts: Record<string, SpeakerCal[]> }
export interface SpeakerProfile { name: string; layout: string; speakers: SpeakerCal[] }
export interface SpeakerSetup { rooms: Record<string, Room>; profiles: SpeakerProfile[] }

export const SPEED_OF_SOUND = 343;
export const TRIM_MIN = -24;
export const DISTANCE = { min: 0.3, max: 10, usual: 2 };
/** The engine's longest delay. */
export const MAX_DELAY_MS = 30;
export const LEVEL_MIN = -60;
export const DIM_DB = -20;
export const MAX_PROFILES = 32;

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
const num = (v: unknown, or: number) => (typeof v === "number" && Number.isFinite(v) ? v : or);

export const FLAT_SPEAKER: SpeakerCal = { distanceM: DISTANCE.usual, trimDb: 0, invert: false };
export const flatSpeakers = (n: number): SpeakerCal[] => Array.from({ length: n }, () => ({ ...FLAT_SPEAKER }));
export const EMPTY_SETUP: SpeakerSetup = { rooms: {}, profiles: [] };
export const NEW_ROOM: Room = { on: false, referenceDb: null, layouts: {} };

const cleanSpeakers = (v: unknown, n: number): SpeakerCal[] =>
  flatSpeakers(n).map((flat, i) => {
    const s = (Array.isArray(v) ? v[i] : null) as Partial<SpeakerCal> | null | undefined;
    return !s ? flat : { distanceM: clamp(num(s.distanceM, flat.distanceM), DISTANCE.min, DISTANCE.max), trimDb: clamp(num(s.trimDb, 0), TRIM_MIN, 0), invert: s.invert === true };
  });

/** What was stored, with anything that is not a setting left out. */
export function cleanSetup(v: unknown): SpeakerSetup {
  const s = (v ?? {}) as Partial<SpeakerSetup>;
  const size = (x: unknown) => (Array.isArray(x) ? Math.min(16, x.length) : 0);
  const rooms = Object.fromEntries(Object.entries(s.rooms && typeof s.rooms === "object" ? s.rooms : {}).filter(([, r]) => !!r && typeof r === "object").map(([k, r]) => [k, {
    on: r.on === true,
    referenceDb: typeof r.referenceDb === "number" && Number.isFinite(r.referenceDb) ? clamp(r.referenceDb, LEVEL_MIN, 0) : null,
    layouts: Object.fromEntries(Object.entries(r.layouts ?? {}).filter(([, l]) => size(l) > 0).map(([l, x]) => [l, cleanSpeakers(x, size(x))])),
  } satisfies Room]));
  const profiles = (Array.isArray(s.profiles) ? s.profiles : []).filter((p) => !!p && typeof p.name === "string" && typeof p.layout === "string" && size(p.speakers) > 0)
    .slice(0, MAX_PROFILES).map((p) => ({ name: p.name.slice(0, 48), layout: p.layout, speakers: cleanSpeakers(p.speakers, size(p.speakers)) }));
  return { rooms, profiles };
}

/** The output in use, by its own name even while it is only the Windows default, so each keeps its own calibration. */
export const outputKey = (deviceId: string | null, devices: Device[]): string => deviceId ?? devices.find((d) => d.isDefault)?.id ?? "default";

export const roomOf = (s: SpeakerSetup, key: string): Room => s.rooms[key] ?? NEW_ROOM;
export const speakersOf = (room: Room, layout: string, n: number): SpeakerCal[] => {
  const own = room.layouts[layout];
  return own && own.length === n ? own : flatSpeakers(n);
};

/** Nearer speakers wait for the farthest one, so that all of them arrive together. */
export function delaysMs(list: SpeakerCal[]): number[] {
  const far = Math.max(...list.map((s) => s.distanceM));
  return list.map((s) => clamp(((far - s.distanceM) / SPEED_OF_SOUND) * 1000, 0, MAX_DELAY_MS));
}

export const toEngine = (list: SpeakerCal[]): SpeakerSetting[] => {
  const d = delaysMs(list);
  return list.map((s, i) => ({ trimDb: s.trimDb, delayMs: d[i], invert: s.invert }));
};

export const isFlat = (list: SpeakerCal[]): boolean => toEngine(list).every((s) => s.trimDb === 0 && s.delayMs === 0 && !s.invert);

/**
 * Trims that bring every speaker that was read from a sound level meter to the same level. Levels only go down, so the
 * quietest speaker sets the mark; speakers without a reading stay as they are.
 */
export function matchLevels(list: SpeakerCal[], readings: (number | null)[]): SpeakerCal[] {
  // what each speaker would read with no trim
  const bare = list.map((s, i) => { const r = readings[i]; return r == null ? null : r - s.trimDb; });
  const known = bare.filter((v): v is number => v !== null);
  if (known.length < 2) return list;
  const mark = Math.min(...known);
  return list.map((s, i) => (bare[i] === null ? s : { ...s, trimDb: clamp(Math.round((mark - bare[i]!) * 10) / 10, TRIM_MIN, 0) || 0 }));
}
