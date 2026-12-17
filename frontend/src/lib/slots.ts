import type { Params } from "../services/types";

export type SlotId = "a" | "b";
export interface Slots { a: Params | null; b: Params | null; active: SlotId | null }

export const EMPTY_SLOTS: Slots = { a: null, b: null, active: null };

const clone = (p: Params): Params => JSON.parse(JSON.stringify(p)) as Params;
const other = (id: SlotId): SlotId => (id === "a" ? "b" : "a");

/** Keep a copy of the current settings in a slot; that slot becomes the active one. */
export function store(s: Slots, id: SlotId, current: Params): Slots {
  return { ...s, [id]: clone(current), active: id };
}

/** The settings a slot holds, or null when it is empty. */
export function recall(s: Slots, id: SlotId): Params | null {
  const p = s[id];
  return p ? clone(p) : null;
}

/** Copy one slot over the other. Does nothing when the source is empty. */
export function copy(s: Slots, from: SlotId): Slots {
  const p = s[from];
  return p ? { ...s, [other(from)]: clone(p) } : s;
}

export function swap(s: Slots): Slots {
  return { ...s, a: s.b, b: s.a, active: s.active ? other(s.active) : null };
}

/** True when the two slots hold different settings (both must be filled). */
export function differs(s: Slots): boolean {
  return !!s.a && !!s.b && JSON.stringify(s.a) !== JSON.stringify(s.b);
}

/** Names of the top-level groups that differ between A and B: eq, fx, gain and so on. */
export function changedGroups(s: Slots): string[] {
  if (!s.a || !s.b) return [];
  const a = s.a as unknown as Record<string, unknown>;
  const b = s.b as unknown as Record<string, unknown>;
  return Object.keys({ ...a, ...b }).filter((k) => JSON.stringify(a[k]) !== JSON.stringify(b[k]));
}
