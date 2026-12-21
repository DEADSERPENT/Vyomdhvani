// The studio's actions against the simulated host: import, every edit, undo and redo, the selection, play and the playhead.

import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { studioMockReset } from "../services/studioMock";
import { actions, store } from "./store";
import { findClip, type StudioDoc } from "./studio";

const clips = (d: StudioDoc) => d.tracks.flatMap((t) => t.clips);

beforeAll(async () => {
  await actions.init();
});

beforeEach(async () => {
  studioMockReset();
  store.set({ studio: null, studioSel: null, studioCursor: 0, page: "studio", track: null });
  await actions.studioLoad();
});

describe("the studio", () => {
  it("starts empty, imports each file onto its own track and selects what arrived", async () => {
    expect(store.get().studio?.tracks.map((t) => t.kind)).toEqual(["master"]);
    await actions.studioImport(["C:\\Audio\\Vox.wav", "C:\\Audio\\Drums.flac"]);
    const d = store.get().studio!;
    expect(d.tracks.filter((t) => t.kind === "audio").map((t) => t.name)).toEqual(["Vox", "Drums"]);
    expect(d.history).toEqual([{ label: "Import 2 files", done: true }]);
    expect(store.get().studioSel).toBe(clips(d)[0].id);
    expect(d.end).toBeGreaterThan(0);
  });

  it("splits, moves, trims, fades and crossfades, and undo takes each back", async () => {
    await actions.studioImport(["C:\\Audio\\Vox.wav"]);
    const original = JSON.stringify(store.get().studio!.tracks);
    const id = clips(store.get().studio!)[0].id;
    const rate = store.get().studio!.sampleRate;
    await actions.studioOp({ op: "split", clip: id, at: rate * 10 });
    expect(clips(store.get().studio!)).toHaveLength(2);
    const [a, b] = clips(store.get().studio!);
    expect(a.start + a.length).toBe(b.start);
    expect(b.offset).toBe(a.offset + a.length);
    await actions.studioOp({ op: "crossfade", first: a.id, second: b.id, length: Math.round(rate * 0.25) });
    const [a2, b2] = clips(store.get().studio!);
    expect([a2.fadeOut, b2.fadeIn]).toEqual([Math.round(rate * 0.25), Math.round(rate * 0.25)]);
    await actions.studioOp({ op: "trim", clip: b2.id, start: b2.start + rate, end: b2.start + b2.length });
    await actions.studioOp({ op: "gain", clip: b2.id, db: -6 });
    await actions.studioOp({ op: "move", clip: b2.id, start: rate * 40 });
    expect(findClip(store.get().studio!, b2.id)?.clip.start).toBe(rate * 40);
    expect(store.get().studio!.history.map((h) => h.label)).toEqual(["Import Vox", "Split clip", "Crossfade", "Trim clip", "Clip gain -6.0 dB", "Move clip"]);
    for (let i = 0; i < 5; i++) await actions.studioUndo();
    expect(JSON.stringify(store.get().studio!.tracks)).toBe(original);
    expect(store.get().studio!.canRedo).toBe(true);
    await actions.studioRedo();
    expect(clips(store.get().studio!)).toHaveLength(2);
  });

  it("refuses an edit that is not valid and leaves the session as it was", async () => {
    await actions.studioImport(["C:\\Audio\\Vox.wav"]);
    const before = JSON.stringify(store.get().studio);
    const id = clips(store.get().studio!)[0].id;
    await actions.studioOp({ op: "split", clip: id, at: 0 }); // on the clip's own edge
    await actions.studioOp({ op: "trim", clip: id, start: 100, end: 50 });
    expect(JSON.stringify(store.get().studio)).toBe(before);
    expect(store.get().notice?.tone).toBe("error");
  });

  it("drops the selection when the clip is deleted", async () => {
    await actions.studioImport(["C:\\Audio\\Vox.wav"]);
    const id = store.get().studioSel!;
    await actions.studioOp({ op: "delete", clip: id });
    expect(store.get().studioSel).toBeNull();
  });

  it("routes undo and redo to the studio on the Studio page", async () => {
    await actions.studioImport(["C:\\Audio\\Vox.wav"]);
    actions.undoAny();
    await new Promise((r) => setTimeout(r, 80));
    expect(store.get().studio!.tracks.filter((t) => t.kind === "audio")).toHaveLength(0);
    actions.redoAny();
    await new Promise((r) => setTimeout(r, 80));
    expect(store.get().studio!.tracks.filter((t) => t.kind === "audio")).toHaveLength(1);
  });

  it("hands the timeline to the engine when play is pressed and starts from the playhead", async () => {
    await actions.studioImport(["C:\\Audio\\Vox.wav"]);
    actions.studioSeek(48_000 * 5, 48_000);
    expect(store.get().studioCursor).toBe(48_000 * 5);
    await actions.togglePlay();
    expect(store.get().track?.path).toBe("Timeline");
    expect(store.get().track?.durationSecs).toBeGreaterThan(40);
  });
});

describe("colour, folders, notes and versions of a track", () => {
  it("are edits with undo, and a version keeps its own clips", async () => {
    await actions.studioImport(["C:\Audio\Vox.wav"]);
    const t = store.get().studio!.tracks[0];
    await actions.studioOp({ op: "colour", id: t.id, colour: "#AABBCC" });
    expect(store.get().studio!.tracks[0].colour).toBe("#aabbcc");
    await actions.studioOp({ op: "addBus", name: "Drums" });
    const bus = store.get().studio!.tracks.find((x) => x.kind === "bus")!;
    await actions.studioOp({ op: "folder", id: t.id, folder: bus.id });
    expect(store.get().studio!.tracks[0].folder).toBe(bus.id);
    await actions.studioOp({ op: "notes", text: "Room B" });
    expect(store.get().studio!.notes).toBe("Room B");

    await actions.studioOp({ op: "playlistNew", track: t.id });
    expect(store.get().studio!.playlists.length).toBe(2);
    await actions.studioOp({ op: "delete", clip: clips(store.get().studio!)[0].id });
    expect(clips(store.get().studio!).length).toBe(0);
    const old = store.get().studio!.playlists.find((p) => !p.active)!;
    await actions.studioOp({ op: "playlistSwitch", track: t.id, id: old.id });
    expect(clips(store.get().studio!).length).toBe(1);
    await actions.studioUndo();
    expect(clips(store.get().studio!).length).toBe(0);

    // folding is a view setting
    actions.toggleFolder(bus.id);
    expect(store.get().foldedFolders).toEqual([bus.id]);
    actions.toggleFolder(bus.id);
    expect(store.get().foldedFolders).toEqual([]);
  });
});
