import { describe, expect, it } from "vitest";
import { actions, store, wantedEars } from "./store";
import type { StudioDoc } from "./studio";

const track = (id: string, more = {}) => ({ id, name: id, kind: "audio", gainDb: 0, pan: 0, mute: false, clips: [], ...more });
const studio = { tracks: [track("a", { gainDb: -6, pan: 0.5 }), track("b"), track("m", { kind: "master" })], playlists: [] } as unknown as StudioDoc;

describe("hearing inputs", () => {
  it("is only for armed tracks that ask for it, at the level of the track", () => {
    const armed = { a: { input: "mic", first: 1, channels: 1, monitor: true }, b: { input: null, first: 0, channels: 0 }, gone: { input: null, first: 0, channels: 0, monitor: true } };
    expect(wantedEars({ armed, studio })).toEqual([{ track: "a", input: "mic", first: 1, channels: 1, gainDb: -6, pan: 0.5, mute: false }]);
    expect(wantedEars({ armed, studio: null })).toEqual([]);
  });

  it("is off until asked for, and stays on when another input is chosen", () => {
    store.set({ armed: {}, studio: null, recording: null });
    actions.toggleArm("a");
    expect(store.get().armed.a.monitor).toBeFalsy();
    actions.setArm("a", { ...store.get().armed.a, monitor: true });
    actions.setArm("a", { input: "other", first: 0, channels: 0 });
    expect(store.get().armed.a).toMatchObject({ input: "other", monitor: true });
    store.set({ armed: {} });
  });
});
