// What the three modes of the Spatial page mean: Original, 3D and the 5.1 / 7.1 upmix.
// Pure functions, so they can be tested without the engine or the page.

import type { Mode, MonitorState, Scene, SpaceMode, SpaceTarget, UpmixMode, UpmixProfile, VirtualMode } from "../services/types";

export const SPACE_DEFAULT: SpaceMode = {
  kind: "space3d", scene: "wide", width: 140, height: 15, distance: 1, focus: 0.7, around: 0.45, above: 0,
  room: "studio", motion: "still", turnSecs: 20, turnDir: "right", target: "headphones", listenerYaw: 0,
};

/** What choosing a scene sets. Room, movement and the output stay as they are. */
export const SCENES: Record<Scene, Pick<SpaceMode, "width" | "height" | "distance" | "focus" | "around" | "above">> = {
  stage: { width: 80, height: 0, distance: 1, focus: 0.8, around: 0.2, above: 0 },
  wide: { width: 140, height: 15, distance: 1, focus: 0.7, around: 0.45, above: 0 },
  surround: { width: 170, height: 10, distance: 1, focus: 0.6, around: 0.7, above: 0 },
  dome: { width: 160, height: 35, distance: 1.1, focus: 0.6, around: 0.55, above: 0.4 },
};

export const SCENE_LABEL: Record<Scene, string> = { stage: "Stage", wide: "Wide", surround: "Surround", dome: "Dome" };
export const SPACE_TARGETS: SpaceTarget[] = ["headphones", "5.1", "7.1", "7.1.4"];

/** The nine parts, in the engine's order, with the angles of each scene at 140 degrees of width. */
export const PART_NAMES = ["Centre", "Left", "Right", "Side left", "Side right", "Rear left", "Rear right", "Above left", "Above right"] as const;
const SCENE_ANGLES: Record<Scene, [number, number, number]> = { stage: [40, 65, 110], wide: [50, 90, 140], surround: [60, 105, 150], dome: [50, 90, 140] };

export interface Part {
  name: (typeof PART_NAMES)[number];
  azimuth: number;
  elevation: number;
  kind: "centre" | "front" | "around" | "above";
}

/** Where each part is, as the engine places it (crates/audio-graph/src/space.rs), before movement. */
export function spaceParts(m: SpaceMode): Part[] {
  const k = m.width / 140;
  const [front, side, rear] = SCENE_ANGLES[m.scene].map((a) => Math.min(175, a * k));
  const h = m.height;
  const top = Math.min(80, 40 + 0.6 * h);
  const az = [0, -front, front, -side, side, -rear, rear, -40, 40];
  return PART_NAMES.map((name, i) => ({
    name, azimuth: az[i], elevation: i < 7 ? h : top,
    kind: i === 0 ? "centre" as const : i < 3 ? "front" as const : i < 7 ? "around" as const : "above" as const,
  })).filter((p) => p.kind !== "above" || (m.scene === "dome" && m.above > 0));
}

export const PROFILES: Record<Exclude<UpmixProfile, "custom">, Pick<UpmixMode, "centreLevel" | "surroundLevel" | "decorrelation" | "rearDelayMs" | "rearHighCutHz" | "frontWidth">> = {
  clean: { centreLevel: 0.6, surroundLevel: 0.45, decorrelation: 0.35, rearDelayMs: 12, rearHighCutHz: 7500, frontWidth: 1 },
  ambient: { centreLevel: 0.45, surroundLevel: 0.6, decorrelation: 0.55, rearDelayMs: 12, rearHighCutHz: 7500, frontWidth: 1 },
};

export const UPMIX_DEFAULT: UpmixMode = { kind: "upmix", ...PROFILES.clean, profile: "clean", lfe: false, layout: "5.1", decode: "ambience" };
export const VIRTUAL_DEFAULT: VirtualMode = { kind: "virtualSurround", ...PROFILES.clean, profile: "clean", layout: "5.1", decode: "ambience" };

/**
 * A mode saved by an earlier version, brought up to date: the two orbit modes are now 3D with Rotate, keeping their
 * period, and an upmix gains the newer controls at their defaults.
 */
export function migrateMode(m: Mode): Mode {
  if (m.kind === "orbit" || m.kind === "binauralOrbit") {
    return { ...SPACE_DEFAULT, motion: "rotate", turnSecs: m.periodSecs, height: m.kind === "binauralOrbit" ? Math.max(0, Math.min(45, m.elevationDeg)) : 0 };
  }
  if (m.kind === "upmix") return { ...UPMIX_DEFAULT, ...m };
  if (m.kind === "virtualSurround") return { ...VIRTUAL_DEFAULT, ...m };
  if (m.kind === "space3d") return { ...SPACE_DEFAULT, ...m };
  return m;
}

/** The upmix on speakers and on headphones are one set of controls: this moves between them. */
export function withListenOn(m: UpmixMode | VirtualMode, on: "speakers" | "headphones"): UpmixMode | VirtualMode {
  if (on === "headphones") {
    if (m.kind === "virtualSurround") return m;
    const { kind: _, lfe: __, ...rest } = m;
    return { kind: "virtualSurround", ...rest };
  }
  if (m.kind === "upmix") return m;
  const { kind: _, ...rest } = m;
  return { kind: "upmix", lfe: false, ...rest };
}

// ------------------------------------------------------------------ listening checks

export const MONITOR_OFF: MonitorState = { check: "off", solo: 0, mute: 0 };

export const CHECK_LABEL: Record<MonitorState["check"], string> = { off: "Off", mono: "Mono", left: "Left", right: "Right", swap: "Swap" };

/** Whether speaker `c` can be heard with this solo and mute. */
export function heard(m: MonitorState, c: number): boolean {
  return (m.solo === 0 || (m.solo & (1 << c)) !== 0) && (m.mute & (1 << c)) === 0;
}

// ------------------------------------------------------------------ the stereo image

export interface StereoImage {
  /** Side level against mid level, percent: 0 is mono. */
  widthPct: number;
  /** Level lost when folded to mono, dB (0 or negative). */
  monoLossDb: number;
  monoSafe: boolean;
}

/** Measured from a window of the output's samples. Null for silence: there is no image to describe. */
export function stereoImage(left: number[], right: number[]): StereoImage | null {
  const n = Math.min(left.length, right.length);
  let mid = 0, side = 0, both = 0;
  for (let i = 0; i < n; i++) {
    const l = left[i], r = right[i];
    mid += ((l + r) / 2) ** 2;
    side += ((l - r) / 2) ** 2;
    both += (l * l + r * r) / 2;
  }
  if (both / Math.max(1, n) < 1e-9) return null;
  const monoLossDb = Math.max(-60, 10 * Math.log10(Math.max(mid, 1e-12) / both));
  return { widthPct: Math.min(200, Math.sqrt(side / Math.max(mid, 1e-12)) * 100), monoLossDb, monoSafe: monoLossDb > -3 };
}
