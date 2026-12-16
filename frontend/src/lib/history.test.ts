import { describe, expect, it } from "vitest";
import { changedPaths, COALESCE_MS, editKey, emptyHistory, HISTORY_LIMIT, recordEdit, redoStep, undoStep, type Snapshot } from "./history";
import { DEFAULT_MODES, DEFAULT_PARAMS } from "./store";
import { cloneFx } from "./fxDefaults";

const snap = (over: Partial<{ thr: number; gain: number; mix: number }> = {}): Snapshot => {
  const fx = cloneFx();
  fx.comp.thresholdDb = over.thr ?? fx.comp.thresholdDb;
  return { params: { ...DEFAULT_PARAMS, gainDb: over.gain ?? 0, fx }, mode: { ...DEFAULT_MODES.orbit, mix: over.mix ?? 0.5 } as Snapshot["mode"] };
};

describe("changedPaths", () => {
  it("names the leaves that differ", () => {
    expect(changedPaths({ a: { b: 1, c: 2 } }, { a: { b: 1, c: 3 } })).toEqual(["a.c"]);
    expect(changedPaths([{ x: 1 }, { x: 2 }], [{ x: 1 }, { x: 5 }])).toEqual(["1.x"]);
    expect(changedPaths({ a: 1 }, { a: 1 })).toEqual([]);
  });
});

describe("recording", () => {
  it("ignores an edit that changed nothing", () => {
    const h = recordEdit(emptyHistory(), snap(), snap(), 0);
    expect(h.past).toHaveLength(0);
  });

  it("merges quick edits of the same parameter into one step that remembers the state before the first", () => {
    let h = emptyHistory();
    h = recordEdit(h, snap({ thr: -18 }), snap({ thr: -20 }), 0);
    h = recordEdit(h, snap({ thr: -20 }), snap({ thr: -24 }), 100);
    h = recordEdit(h, snap({ thr: -24 }), snap({ thr: -30 }), 300);
    expect(h.past).toHaveLength(1);
    expect(h.past[0].params.fx.comp.thresholdDb).toBe(-18);
  });

  it("starts a new step for a different parameter, or after a pause", () => {
    let h = recordEdit(emptyHistory(), snap(), snap({ thr: -20 }), 0);
    h = recordEdit(h, snap({ thr: -20 }), snap({ thr: -20, gain: 3 }), 100);
    expect(h.past).toHaveLength(2);
    h = recordEdit(h, snap({ thr: -20, gain: 3 }), snap({ thr: -20, gain: 4 }), 100 + COALESCE_MS + 1);
    expect(h.past).toHaveLength(3);
  });

  it("keeps a held drag as one step however long the pointer rests", () => {
    let h = recordEdit(emptyHistory(), snap(), snap({ gain: 1 }), 0, { holding: true });
    h = recordEdit(h, snap({ gain: 1 }), snap({ gain: 2 }), 5000, { holding: true });
    expect(h.past).toHaveLength(1);
  });

  it("never merges a keyed one-off action", () => {
    let h = recordEdit(emptyHistory(), snap(), snap({ gain: 1 }), 0, { key: "preset:a" });
    h = recordEdit(h, snap({ gain: 1 }), snap({ gain: 2 }), 10, { key: "preset:a" });
    expect(h.past).toHaveLength(2);
  });

  it("clears redo when a new edit is made, and caps the length", () => {
    const h0 = recordEdit(emptyHistory(), snap(), snap({ gain: 1 }), 0);
    const u = undoStep(h0, snap({ gain: 1 }))!;
    expect(u.history.future).toHaveLength(1);
    const h1 = recordEdit(u.history, snap(), snap({ gain: 7 }), 10_000);
    expect(h1.future).toHaveLength(0);
    let big = emptyHistory();
    for (let i = 0; i < HISTORY_LIMIT + 50; i++) big = recordEdit(big, snap({ gain: i }), snap({ gain: i + 1 }), i * 10_000);
    expect(big.past).toHaveLength(HISTORY_LIMIT);
  });

  it("derives different keys for parameters and modes", () => {
    expect(editKey(snap(), snap({ mix: 0.9 }))).toBe("mode.mix");
    expect(editKey(snap(), snap({ gain: 2 }))).toBe("params.gainDb");
  });
});

describe("undo and redo", () => {
  it("walks back and forward through exact values", () => {
    let h = recordEdit(emptyHistory(), snap({ gain: 0 }), snap({ gain: 3 }), 0);
    h = recordEdit(h, snap({ gain: 3 }), snap({ gain: 3, thr: -30 }), 5000);
    const u1 = undoStep(h, snap({ gain: 3, thr: -30 }))!;
    expect(u1.snapshot.params.fx.comp.thresholdDb).toBe(-18);
    expect(u1.snapshot.params.gainDb).toBe(3);
    const u2 = undoStep(u1.history, u1.snapshot)!;
    expect(u2.snapshot.params.gainDb).toBe(0);
    expect(undoStep(u2.history, u2.snapshot)).toBeNull();
    const r1 = redoStep(u2.history, u2.snapshot)!;
    expect(r1.snapshot.params.gainDb).toBe(3);
    const r2 = redoStep(r1.history, r1.snapshot)!;
    expect(r2.snapshot.params.fx.comp.thresholdDb).toBe(-30);
    expect(redoStep(r2.history, r2.snapshot)).toBeNull();
  });

  it("does not modify the history it was given", () => {
    const h = recordEdit(emptyHistory(), snap(), snap({ gain: 1 }), 0);
    const copy = JSON.stringify(h);
    undoStep(h, snap({ gain: 1 }));
    expect(JSON.stringify(h)).toBe(copy);
  });
});
