import type { Mode, Params } from "../services/types";

export const SESSION_FORMAT = "vyomdhvani-session";
export const SESSION_VERSION = 1;
export const SESSION_EXTENSION = "vydsession";

/** A saved piece of work: what to load, how it was processed, and where playback was. Never audio. */
export interface SessionDoc {
  format: typeof SESSION_FORMAT;
  version: number;
  name: string;
  savedWith: string;
  mode: Mode;
  params: Params;
  queue: string[];
  queueIndex: number;
  positionSecs: number;
  /** Custom speaker array as layout-file JSON text. */
  layout: string | null;
  layoutBassManagement: boolean;
  /** `builtin:<id>`, a SOFA file path, or null for the generic HRTF. */
  hrtf: string | null;
}

export interface SessionLoad {
  session: SessionDoc;
  /** Queue entries that are no longer on disk. */
  missing: string[];
}

/** Loudness-matched A/B: what the engine measured, and the gain that levels the original with the processed signal. */
export interface AbMatch {
  processedLufs: number;
  rawLufs: number;
  matchDb: number;
  measuredSecs: number;
}

/** Stems assembled into one multichannel file by the engine. */
export interface StemImport {
  path: string;
  channels: number;
  sampleRate: number;
  frames: number;
  names: string[];
}

/** One stem written by the engine. */
export interface StemFile {
  index: number;
  file: string;
  name: string;
  azimuthDeg: number | null;
  elevationDeg: number | null;
  distanceM: number | null;
  role: string | null;
  peakDbfs: number;
}

export interface StemSet {
  directory: string;
  manifest: string;
  sampleRate: number;
  frames: number;
  bits: number;
  stems: StemFile[];
}

export const sessionFileName = (name: string): string => `${name.trim().replace(/[^\w.() -]+/g, "_").replace(/^\.+/, "") || "Session"}.${SESSION_EXTENSION}`;

/** Name a session after the loaded track, so the save dialog starts somewhere sensible. */
export const defaultSessionName = (trackName: string | null | undefined): string => (trackName ? trackName.replace(/\.[^.]+$/, "") : "Session");
