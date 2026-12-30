import { beforeEach, expect, it, vi } from "vitest";
import { actions, store } from "./store";
import { usedParts, type StudioClip } from "./studio";
import { bridge } from "../services/audioBridge";

const clip = (over: Partial<StudioClip>): StudioClip => ({ id: "c", media: "m", start: 0, offset: 0, length: 1000, gainDb: 0, fadeIn: 0, fadeOut: 0, mute: false, ...over });

beforeEach(async () => {
  vi.useRealTimers();
  await bridge.studioNew();
  store.set({ studio: await bridge.studioState(), armed: {}, recording: null, recordShape: null, recordMode: "free", studioCursor: 0 });
});

it("a part is used when it is the same audio at the same place", () => {
  const take = [clip({ start: 100, offset: 50, length: 900 })];
  expect(usedParts([clip({ start: 300, offset: 250, length: 200 })], take)).toEqual([[300, 500]]);
  expect(usedParts([clip({ start: 300, offset: 200, length: 200 })], take)).toEqual([]);
  expect(usedParts([clip({ media: "x", start: 300, offset: 250 })], take)).toEqual([]);
});

it("choosing a mode that needs a range marks four bars", async () => {
  await actions.studioOp({ op: "addTrack" });
  actions.setRecordMode("takes");
  await vi.waitFor(() => expect(store.get().studio?.loopRange).toEqual([0, 4 * 96_000]));
});

it("a punch starts a bar early and stops by itself; takes start with their range", async () => {
  await actions.studioOp({ op: "addTrack" });
  const id = store.get().studio!.tracks.find((t) => t.kind === "audio")!.id;
  actions.toggleArm(id);
  await actions.studioSetLoop([192_000, 240_000]);
  store.set({ recordMode: "punch" });
  const start = vi.spyOn(bridge, "recordStart");
  const status = vi.spyOn(bridge, "recordStatus").mockResolvedValue({ at: 96_000, frames: 170_000, takes: [] });
  await actions.toggleRecord();
  expect(start.mock.calls[0][1]).toBe(96_000);
  expect(start.mock.calls[0][2]).toEqual({ kind: "punch", start: 192_000, end: 240_000 });
  await vi.waitFor(() => expect(store.get().recording).toBeNull());
  status.mockRestore();
  store.set({ recordMode: "takes" });
  await actions.toggleRecord();
  expect(start.mock.calls[1][1]).toBe(192_000);
  expect(start.mock.calls[1][2]).toEqual({ kind: "loop", start: 192_000, end: 240_000 });
  await actions.studioSetLoop(null);
  expect(store.get().studio?.loopRange).toEqual([192_000, 240_000]); // it cannot be moved while recording in it
  await actions.toggleRecord();
  start.mockRestore();
});

it("a mode that needs a range does not record without one", async () => {
  await actions.studioOp({ op: "addTrack" });
  actions.toggleArm(store.get().studio!.tracks.find((t) => t.kind === "audio")!.id);
  store.set({ recordMode: "punch" });
  await actions.toggleRecord();
  expect(store.get().recording).toBeNull();
});
