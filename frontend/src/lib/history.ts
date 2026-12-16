import type { Mode, Params } from "../services/types";

/**
 * Parameter-edit history. A snapshot is the user's settings: the engine parameters and the spatial mode. Telemetry
 * (meters, status, spectra) is not part of it, so it is never recorded.
 *
 * Edits that touch the same parameter in quick succession (a knob drag, a run of wheel ticks, held arrow keys) are
 * one history step: the first edit stores the state before it, the rest only extend the step.
 *
 * The module is pure: it holds no timers and talks to nothing. Applying a snapshot is the store's job and goes
 * through the same non-blocking path as any edit.
 */
export interface Snapshot {
  params: Params;
  mode: Mode;
}

export interface History {
  past: Snapshot[];
  future: Snapshot[];
  /** What the most recent step changed, and when. */
  lastKey: string | null;
  lastAt: number;
}

export const HISTORY_LIMIT = 200;
/** Edits closer together than this, on the same parameter, belong to one step. */
export const COALESCE_MS = 700;

export const emptyHistory = (): History => ({ past: [], future: [], lastKey: null, lastAt: -Infinity });

/** Paths of the leaves that differ between two values, e.g. `fx.comp.thresholdDb` or `eq.3.gainDb`. */
export function changedPaths(a: unknown, b: unknown, prefix = ""): string[] {
  if (Object.is(a, b)) return [];
  const isObj = (v: unknown): v is Record<string, unknown> => typeof v === "object" && v !== null;
  if (!isObj(a) || !isObj(b) || Array.isArray(a) !== Array.isArray(b)) return [prefix || "."];
  const keys = new Set([...Object.keys(a), ...Object.keys(b)]);
  const out: string[] = [];
  for (const k of keys) out.push(...changedPaths(a[k], b[k], prefix ? `${prefix}.${k}` : k));
  return out;
}

/** The identity of an edit: which parameters it changed. Empty when nothing changed. */
export function editKey(before: Snapshot, after: Snapshot): string {
  return [...changedPaths(before.params, after.params, "params"), ...changedPaths(before.mode, after.mode, "mode")].sort().join("|");
}

/**
 * Note an edit that took the settings from `before` to `after`. Returns the new history (the old one is not modified).
 * An edit that changed nothing is ignored. `opts.key` overrides the derived identity, for one-off actions such as loading a
 * preset that should never merge with a neighbour.
 */
export function recordEdit(h: History, before: Snapshot, after: Snapshot, now: number, opts: { key?: string; holding?: boolean } = {}): History {
  const k = opts.key ?? editKey(before, after);
  if (k === "") return h;
  // `holding` is a pointer drag in progress: it stays one step however long the pointer rests.
  const merge = opts.key === undefined && h.lastKey === k && (opts.holding || now - h.lastAt <= COALESCE_MS) && h.past.length > 0;
  if (merge) return { ...h, lastAt: now };
  const past = [...h.past, before];
  return { past: past.length > HISTORY_LIMIT ? past.slice(past.length - HISTORY_LIMIT) : past, future: [], lastKey: k, lastAt: now };
}

export function undoStep(h: History, current: Snapshot): { history: History; snapshot: Snapshot } | null {
  const snapshot = h.past.at(-1);
  if (!snapshot) return null;
  return { snapshot, history: { past: h.past.slice(0, -1), future: [...h.future, current], lastKey: null, lastAt: -Infinity } };
}

export function redoStep(h: History, current: Snapshot): { history: History; snapshot: Snapshot } | null {
  const snapshot = h.future.at(-1);
  if (!snapshot) return null;
  return { snapshot, history: { past: [...h.past, current], future: h.future.slice(0, -1), lastKey: null, lastAt: -Infinity } };
}
