// Library helpers: the list of known audio files, kept as plain data so it can be saved, searched and sorted.

export interface LibraryItem {
  path: string;
  name: string;
  codec: string;
  sampleRate: number;
  channels: number;
  bits: number | null;
  durationSecs: number | null;
  sizeBytes: number;
}

export interface LibraryScan {
  items: LibraryItem[];
  truncated: boolean;
  skipped: number;
}

export type LibrarySortKey = "name" | "codec" | "sampleRate" | "durationSecs" | "sizeBytes";

/** The most files the library keeps (the same bound the scan uses). */
export const MAX_LIBRARY = 2000;

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

/** Add `incoming` to `existing`: a path already present is refreshed in place (its properties may have changed). */
export function mergeItems(existing: LibraryItem[], incoming: LibraryItem[]): { items: LibraryItem[]; added: number } {
  const items = [...existing];
  let added = 0;
  for (const it of incoming) {
    const at = items.findIndex((e) => same(e.path, it.path));
    if (at >= 0) items[at] = it;
    else if (items.length < MAX_LIBRARY) {
      items.push(it);
      added++;
    }
  }
  return { items, added };
}

/** Case-insensitive match on name, codec or folder; every word must match somewhere. */
export function filterItems(items: LibraryItem[], query: string): LibraryItem[] {
  const words = query.toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return items;
  return items.filter((i) => {
    const hay = `${i.name} ${i.codec} ${i.path}`.toLowerCase();
    return words.every((w) => hay.includes(w));
  });
}

export function sortItems(items: LibraryItem[], key: LibrarySortKey, dir: "asc" | "desc" = "asc"): LibraryItem[] {
  const sign = dir === "asc" ? 1 : -1;
  const val = (i: LibraryItem): string | number => (key === "name" || key === "codec" ? i[key].toLowerCase() : i[key] ?? -1);
  return [...items].sort((a, b) => {
    const [x, y] = [val(a), val(b)];
    const c = typeof x === "string" ? x.localeCompare(y as string, undefined, { numeric: true }) : (x as number) - (y as number);
    return c === 0 ? a.name.localeCompare(b.name, undefined, { numeric: true }) : c * sign;
  });
}

export function fmtSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  if (bytes < 1024 ** 3) return `${(bytes / 1024 / 1024).toFixed(bytes < 10 * 1024 * 1024 ? 1 : 0)} MB`;
  return `${(bytes / 1024 ** 3).toFixed(2)} GB`;
}

/** Total playing time of a list, ignoring files whose length is unknown. */
export function totalSecs(items: LibraryItem[]): number {
  return items.reduce((s, i) => s + (i.durationSecs ?? 0), 0);
}

/** The folder part of a Windows or POSIX path. */
export function folderOf(path: string): string {
  const i = Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/"));
  return i > 0 ? path.slice(0, i) : "";
}

/** Accept only well-formed items from storage; anything else is dropped, so a damaged save cannot break the page. */
export function sanitiseItems(raw: unknown): LibraryItem[] {
  if (!Array.isArray(raw)) return [];
  const out: LibraryItem[] = [];
  for (const r of raw.slice(0, MAX_LIBRARY)) {
    const o = r as Partial<LibraryItem> | null;
    if (!o || typeof o.path !== "string" || !o.path || typeof o.name !== "string" || typeof o.codec !== "string") continue;
    if (!Number.isFinite(o.sampleRate) || !Number.isFinite(o.channels) || !Number.isFinite(o.sizeBytes)) continue;
    out.push({
      path: o.path.slice(0, 1024), name: o.name.slice(0, 260), codec: o.codec.slice(0, 40),
      sampleRate: o.sampleRate as number, channels: o.channels as number,
      bits: typeof o.bits === "number" && Number.isFinite(o.bits) ? o.bits : null,
      durationSecs: typeof o.durationSecs === "number" && Number.isFinite(o.durationSecs) ? o.durationSecs : null,
      sizeBytes: o.sizeBytes as number,
    });
  }
  return out;
}
