import { describe, expect, it } from "vitest";
import { changedGroups, copy, differs, EMPTY_SLOTS, recall, store, swap } from "./slots";
import { DEFAULT_PARAMS } from "./store";

const p = (gainDb: number) => ({ ...DEFAULT_PARAMS, gainDb });

describe("A/B slots", () => {
  it("stores a copy, so later edits do not leak into the slot", () => {
    const cur = p(1);
    const s = store(EMPTY_SLOTS, "a", cur);
    cur.gainDb = 9;
    expect(recall(s, "a")!.gainDb).toBe(1);
    expect(s.active).toBe("a");
  });

  it("recalls nothing from an empty slot", () => {
    expect(recall(EMPTY_SLOTS, "b")).toBeNull();
  });

  it("copies one slot over the other and ignores an empty source", () => {
    const s = store(EMPTY_SLOTS, "a", p(2));
    expect(copy(s, "a").b!.gainDb).toBe(2);
    expect(copy(s, "b")).toBe(s);
  });

  it("swaps the slots and the active marker", () => {
    let s = store(EMPTY_SLOTS, "a", p(1));
    s = store(s, "b", p(2));
    s = { ...s, active: "a" };
    const w = swap(s);
    expect([w.a!.gainDb, w.b!.gainDb, w.active]).toEqual([2, 1, "b"]);
  });

  it("reports what differs between A and B", () => {
    let s = store(EMPTY_SLOTS, "a", p(1));
    expect(differs(s)).toBe(false);
    s = store(s, "b", p(3));
    expect(differs(s)).toBe(true);
    expect(changedGroups(s)).toEqual(["gainDb"]);
    expect(differs(copy(s, "a"))).toBe(false);
  });
});
