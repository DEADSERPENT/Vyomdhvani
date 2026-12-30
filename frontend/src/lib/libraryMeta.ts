// What the Library knows about a file beyond what the scan reads: its measured loudness, true peak and a waveform thumbnail (measured in
// the background, one file at a time, when a row first comes into view), and what the user set: a star rating and a tag.

import { useSyncExternalStore } from "react";
import { bridge } from "../services/audioBridge";

export const TAGS = ["Music", "Speech", "Ambience"] as const;
export type Tag = (typeof TAGS)[number];

export interface Measured {
  /** Integrated loudness, LUFS; null when the file is too quiet or too short to measure. */
  lufs: number | null;
  /** True peak, dBTP. */
  truePeak: number;
  /** Loudness range, LU. */
  lra: number | null;
  /** Min and max per bucket, interleaved, for the thumbnail. */
  peaks: number[];
}

export interface UserMeta {
  rating: number;
  tag: Tag | null;
  /** Words of the user's own, for finding a sound again. */
  tags?: string[];
}

export type Filter = "all" | Tag | "rated";

interface State {
  measured: Record<string, Measured | "pending" | "failed">;
  user: Record<string, UserMeta>;
}

const KEY = "vyom.library.meta";
const THUMB_BUCKETS = 64;
const CACHE_KEY = "vyom.library.measured.v1";
const CACHE_MAX = 400;

/** What was measured on earlier runs, so a library that was measured once shows its numbers at once. */
function loadCache(): Record<string, Measured> {
  try {
    const raw = JSON.parse(localStorage.getItem(CACHE_KEY) ?? "{}") as Record<string, Measured>;
    const out: Record<string, Measured> = {};
    for (const [p, m] of Object.entries(raw)) {
      if (m && typeof m.truePeak === "number" && Array.isArray(m.peaks)) out[p] = m;
    }
    return out;
  } catch {
    return {};
  }
}
let cache = loadCache();
function remember(path: string, m: Measured) {
  // the oldest entries go first; the peaks are kept to two decimals
  const next = { ...cache, [path]: { ...m, peaks: m.peaks.map((v) => Math.round(v * 100) / 100) } };
  const keys = Object.keys(next);
  for (const k of keys.slice(0, Math.max(0, keys.length - CACHE_MAX))) delete next[k];
  cache = next;
  try { localStorage.setItem(CACHE_KEY, JSON.stringify(cache)); } catch { /* measured again next run */ }
}

/** A tag as it is kept: lower case, single spaces, at most 32 characters. */
export const cleanTag = (t: string) => t.trim().replace(/[\s,]+/g, " ").toLowerCase().slice(0, 32).trim();

function loadUser(): Record<string, UserMeta> {
  try {
    const raw = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Record<string, Partial<UserMeta>>;
    const out: Record<string, UserMeta> = {};
    for (const [p, m] of Object.entries(raw)) {
      const rating = Number(m.rating);
      out[p] = { rating: Number.isInteger(rating) && rating >= 0 && rating <= 5 ? rating : 0, tag: TAGS.includes(m.tag as Tag) ? (m.tag as Tag) : null, ...(Array.isArray(m.tags) && m.tags.length ? { tags: m.tags.filter((t) => typeof t === "string").map(cleanTag).filter(Boolean) } : {}) };
    }
    return out;
  } catch {
    return {};
  }
}

let state: State = { measured: {}, user: loadUser() };
const listeners = new Set<() => void>();
const set = (next: State) => { state = next; listeners.forEach((l) => l()); };

export const getLibMeta = () => state;

export function useLibMeta(): State {
  return useSyncExternalStore((cb) => { listeners.add(cb); return () => void listeners.delete(cb); }, () => state);
}

const persist = () => { try { localStorage.setItem(KEY, JSON.stringify(state.user)); } catch { /* the choice stays for this run */ } };

export function setRating(path: string, rating: number) {
  const cur = state.user[path] ?? { rating: 0, tag: null };
  // the star that is already the rating takes it away
  const next = cur.rating === rating ? 0 : Math.max(0, Math.min(5, Math.round(rating)));
  set({ ...state, user: { ...state.user, [path]: { ...cur, rating: next } } });
  persist();
}

export function setTag(path: string, tag: Tag | null) {
  const cur = state.user[path] ?? { rating: 0, tag: null };
  set({ ...state, user: { ...state.user, [path]: { ...cur, tag } } });
  persist();
}

/** Put words on a file, or take one away. */
export function setTags(path: string, tags: string[]) {
  const { tags: _, ...cur } = state.user[path] ?? { rating: 0, tag: null };
  const next = [...new Set(tags.map(cleanTag).filter(Boolean))].slice(0, 24);
  set({ ...state, user: { ...state.user, [path]: { ...cur, ...(next.length ? { tags: next } : {}) } } });
  persist();
}

/** All the words a file can be found by: the user's own and its category. */
export const wordsOf = (user: UserMeta | undefined): string[] => [...(user?.tag ? [user.tag.toLowerCase()] : []), ...(user?.tags ?? [])];
/** Every word in use on these files, the most used first. */
export function tagsInUse(paths: string[], user: Record<string, UserMeta>): { tag: string; n: number }[] {
  const n = new Map<string, number>();
  for (const p of paths) for (const t of wordsOf(user[p])) n.set(t, (n.get(t) ?? 0) + 1);
  return [...n].map(([tag, n]) => ({ tag, n })).sort((a, b) => b.n - a.n || a.tag.localeCompare(b.tag));
}

// ---- measuring: one file at a time, so the interface stays quick however many files come in
const queue: string[] = [];
let running = false;

async function pump() {
  if (running) return;
  running = true;
  while (queue.length) {
    const path = queue.shift()!;
    const known = cache[path];
    if (known) {
      set({ ...state, measured: { ...state.measured, [path]: known } });
      continue;
    }
    try {
      const [a, w] = await Promise.all([bridge.analyzeFile(path), bridge.waveform(path, THUMB_BUCKETS)]);
      const m: Measured = { lufs: a.loudness.integratedLufs, truePeak: a.loudness.truePeakDbtp, lra: a.loudness.rangeLu, peaks: w };
      remember(path, m);
      set({ ...state, measured: { ...state.measured, [path]: m } });
    } catch {
      set({ ...state, measured: { ...state.measured, [path]: "failed" } });
    }
  }
  running = false;
}

/** Ask for a file to be measured; a file that is measured, queued or failed is left alone. */
export function ensureMeasured(path: string) {
  if (state.measured[path]) return;
  set({ ...state, measured: { ...state.measured, [path]: "pending" } });
  queue.push(path);
  void pump();
}

/** Forget what was measured for paths that left the library (a file that changed on disk is measured again when re-added). */
export function forgetMeasured(keep: Set<string>) {
  const measured = Object.fromEntries(Object.entries(state.measured).filter(([p]) => keep.has(p)));
  if (Object.keys(measured).length !== Object.keys(state.measured).length) set({ ...state, measured });
}

/** Whether a file with this user metadata passes a filter chip. */
export function passes(filter: Filter, user: UserMeta | undefined): boolean {
  if (filter === "all") return true;
  if (filter === "rated") return (user?.rating ?? 0) >= 3;
  return user?.tag === filter;
}

export const measuredOf = (m: Measured | "pending" | "failed" | undefined): Measured | null => (m && typeof m === "object" ? m : null);

/** For tests: put the module back to a clean state. */
export function resetLibMeta(user: Record<string, UserMeta> = {}) {
  queue.length = 0;
  cache = {};
  state = { measured: {}, user };
  listeners.forEach((l) => l());
}
