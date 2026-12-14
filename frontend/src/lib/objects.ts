// Object mode: each channel of the file is a source with a position. Mirrors ObjectsParams in
// crates/audio-graph/src/objects.rs, including the default arrangement and the limits.

export const MAX_OBJECTS = 8;

export type ObjectsTarget = "headphones" | "5.1" | "7.1";

export interface ObjectPos {
  /** Degrees clockwise from straight ahead; positive is to the right. */
  azimuth: number;
  /** Degrees, up positive. */
  elevation: number;
  gainDb: number;
  mute: boolean;
  /** A low-frequency channel: it has no direction. */
  lfe: boolean;
}

export const OBJECT_LIMITS = { azimuth: [-180, 180], elevation: [-90, 90], gainDb: [-60, 12] } as const;

const at = (azimuth: number, elevation = 0, lfe = false): ObjectPos => ({ azimuth, elevation, gainDb: 0, mute: false, lfe });

/** The starting arrangement for a file of `channels` channels (ITU-R BS.775 for 5.1 and 7.1, channel 4 is the LFE). */
export function defaultObjects(channels: number): ObjectPos[] {
  switch (channels) {
    case 1: return [at(0)];
    case 2: return [at(-30), at(30)];
    case 6: return [at(-30), at(30), at(0), at(0, 0, true), at(-110), at(110)];
    case 8: return [at(-30), at(30), at(0), at(0, 0, true), at(-150), at(150), at(-90), at(90)];
    default: return Array.from({ length: Math.min(channels, MAX_OBJECTS) }, (_, i) => at(Math.round(-180 + (360 * (i + 0.5)) / channels)));
  }
}

const NAMES_6 = ["Front left", "Front right", "Centre", "LFE", "Back left", "Back right"];
const NAMES_8 = ["Front left", "Front right", "Centre", "LFE", "Back left", "Back right", "Side left", "Side right"];

/** What to call each source. */
export function objectNames(channels: number): string[] {
  if (channels === 1) return ["Source"];
  if (channels === 2) return ["Left", "Right"];
  if (channels === 6) return NAMES_6;
  if (channels === 8) return NAMES_8;
  return Array.from({ length: channels }, (_, i) => `Source ${i + 1}`);
}

export function wrapAzimuth(a: number): number {
  if (!Number.isFinite(a)) return 0;
  const w = ((((a + 180) % 360) + 360) % 360) - 180;
  return w === -180 ? 180 : w;
}

export const clamp = (v: number, lo: number, hi: number) => (Number.isFinite(v) ? Math.min(hi, Math.max(lo, v)) : 0);

/** Make an object list fit a file: the right number of sources, every value in range. */
export function fitObjects(objects: ObjectPos[] | undefined, channels: number): ObjectPos[] {
  const n = Math.min(Math.max(channels, 1), MAX_OBJECTS);
  if (!objects || objects.length !== n) return defaultObjects(n);
  return objects.map((o) => ({
    azimuth: wrapAzimuth(o.azimuth),
    elevation: clamp(o.elevation, -90, 90),
    gainDb: clamp(o.gainDb, OBJECT_LIMITS.gainDb[0], OBJECT_LIMITS.gainDb[1]),
    mute: !!o.mute,
    lfe: !!o.lfe,
  }));
}

/** A dot on the top-view pad. The pad is a unit circle: straight ahead is up, the rim is the horizon and the centre is overhead. */
export function padPosition(azimuth: number, elevation: number): { x: number; y: number } {
  const r = 1 - Math.abs(clamp(elevation, -90, 90)) / 90;
  const a = (azimuth * Math.PI) / 180;
  return { x: r * Math.sin(a), y: -r * Math.cos(a) };
}

/** The azimuth of a point on the pad; the elevation is set separately. */
export function azimuthFromPad(x: number, y: number): number {
  if (Math.abs(x) < 1e-9 && Math.abs(y) < 1e-9) return 0;
  return wrapAzimuth((Math.atan2(x, -y) * 180) / Math.PI);
}

/** A short spoken description of where a source is. */
export function describePosition(o: ObjectPos): string {
  if (o.lfe) return "low-frequency channel, no direction";
  const a = Math.round(o.azimuth);
  const side = a === 0 ? "straight ahead" : Math.abs(a) === 180 ? "directly behind" : `${Math.abs(a)}° to the ${a > 0 ? "right" : "left"}`;
  const e = Math.round(o.elevation);
  return e === 0 ? side : `${side}, ${Math.abs(e)}° ${e > 0 ? "up" : "down"}`;
}

/** Where the 3D scene draws a source (metres, listener at the origin). */
export function scenePosition(o: ObjectPos, radius = 2.6, earHeight = 1.5): [number, number, number] {
  const a = (o.azimuth * Math.PI) / 180;
  const e = (o.elevation * Math.PI) / 180;
  return [radius * Math.sin(a) * Math.cos(e), earHeight + radius * Math.sin(e) * 0.8, -radius * Math.cos(a) * Math.cos(e)];
}
