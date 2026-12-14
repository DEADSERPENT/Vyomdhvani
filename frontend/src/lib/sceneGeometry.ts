// Pure geometry for the listening-field scene. No Three.js here, so it can be tested.
//
// Convention (same as crates/audio-spatial/src/model.rs): +x right, +y up, -z forward (the listener
// looks down -z). Azimuth is degrees clockwise from the front, elevation up, distance in metres.

export const SPEAKER_RADIUS_M = 3;
export const LFE_RADIUS_M = 1.9;
export const LFE_AZIMUTH_DEG = 24;
/** Height of a speaker's acoustic centre above the floor. */
export const SPEAKER_HEIGHT_M = 1.15;
/** Height of the listener's ears above the floor. */
export const EAR_HEIGHT_M = 1.5;

export type Vec3Tuple = [number, number, number];

/** Azimuth of a channel in degrees clockwise from the front, per BS.775 (rears at 110 in 5.1, 150 in 7.1). */
export function azimuthOf(name: string, layout: string): number {
  const rear = layout === "7.1" ? 150 : 110;
  switch (name) {
    case "FL": return -30;
    case "FR": return 30;
    case "FC": return 0;
    case "SL": return -90;
    case "SR": return 90;
    case "BL": return -rear;
    case "BR": return rear;
    default: return 0;
  }
}

/** Point on the floor plane at `deg` clockwise from the front, `r` metres out, `y` up. */
export function polar(deg: number, r: number, y = 0): Vec3Tuple {
  const a = (deg * Math.PI) / 180;
  return [r * Math.sin(a), y, -r * Math.cos(a)];
}

const ROLE: Record<string, string> = {
  FL: "Front left", FR: "Front right", FC: "Front centre", LFE: "Low-frequency effects",
  BL: "Rear left", BR: "Rear right", SL: "Side left", SR: "Side right",
};

/** Windows `SPEAKER_*` mask bits, as the output stream uses them. */
const MASK: Record<string, number> = { FL: 0x1, FR: 0x2, FC: 0x4, LFE: 0x8, BL: 0x10, BR: 0x20, SL: 0x200, SR: 0x400 };

export interface SpeakerInfo {
  name: string;
  role: string;
  /** Position in the scene, metres. */
  position: Vec3Tuple;
  azimuthDeg: number;
  elevationDeg: number;
  distanceM: number;
  /** The LFE has no direction: it is placed near the listener for show only. */
  directional: boolean;
  maskBit: number;
}

export function speakerInfo(name: string, layout: string): SpeakerInfo {
  const lfe = name === "LFE";
  const az = lfe ? LFE_AZIMUTH_DEG : azimuthOf(name, layout);
  const r = lfe ? LFE_RADIUS_M : SPEAKER_RADIUS_M;
  const y = lfe ? 0.28 : SPEAKER_HEIGHT_M;
  const [x, , z] = polar(az, r);
  const elevationDeg = lfe ? 0 : (Math.atan2(y - EAR_HEIGHT_M, r) * 180) / Math.PI;
  return {
    name, role: ROLE[name] ?? name, position: [x, y, z], azimuthDeg: lfe ? 0 : az, elevationDeg,
    distanceM: r, directional: !lfe, maskBit: MASK[name] ?? 0,
  };
}

/** A speaker from the layout editor, placed relative to the listener's ears. */
export function customSpeakerInfo(s: { name: string; azimuthDeg: number; elevationDeg: number; distanceM: number; kind: string; output: number }): SpeakerInfo & { output: number } {
  const az = (s.azimuthDeg * Math.PI) / 180, el = (s.elevationDeg * Math.PI) / 180;
  const sub = s.kind === "sub";
  const position: Vec3Tuple = [s.distanceM * Math.cos(el) * Math.sin(az), sub ? 0.28 : EAR_HEIGHT_M + s.distanceM * Math.sin(el), -s.distanceM * Math.cos(el) * Math.cos(az)];
  return {
    name: s.name, role: sub ? "Subwoofer" : s.kind === "height" ? "Height speaker" : "Speaker", position, azimuthDeg: s.azimuthDeg, elevationDeg: s.elevationDeg,
    distanceM: s.distanceM, directional: !sub, maskBit: 0, output: s.output,
  };
}

/** Rotation about Y that makes a model whose front faces +z look at the origin from `position`. */
export function yawToFaceOrigin(position: Vec3Tuple): number {
  return Math.atan2(-position[0], -position[2]);
}

/** Linear level 0..1 from dBFS over a 54 dB window (silence below -54). */
export function levelFromDb(db: number): number {
  return Math.max(0, Math.min(1, (db + 54) / 54));
}

/** Small deterministic generator (mulberry32) so the figure is identical on every load. */
export function seeded(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** Evenly spaced degree ticks around the floor, for the angle ring. */
export function angleTicks(step = 30): number[] {
  return Array.from({ length: Math.floor(360 / step) }, (_, i) => i * step);
}
