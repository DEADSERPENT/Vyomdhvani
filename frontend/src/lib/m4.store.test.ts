// What the Studio can do since M4 against the simulated host: backwards clips, parts, freezing and bouncing, sounds, and EQ by channel.

import { beforeAll, beforeEach, describe, expect, it } from "vitest";
import { bridge } from "../services/audioBridge";
import { studioMockReset } from "../services/studioMock";
import { STARTERS } from "./instruments";
import { cleanTag, getLibMeta, resetLibMeta, setTag, setTags, tagsInUse, wordsOf } from "./libraryMeta";
import { actions, DEFAULT_BANDS, eqOf, store } from "./store";
import { findClip, mediaName, spare } from "./studio";

beforeAll(async () => { await actions.init(); });
beforeEach(async () => {
  studioMockReset();
  store.set({ studio: null, studioSel: null, studioCursor: 0, page: "studio", track: null, notice: null, eqChannel: null });
  await actions.studioLoad();
});
const doc = () => store.get().studio!;
const sel = () => findClip(doc(), store.get().studioSel)!;

describe("a clip played backwards", () => {
  it("is cut and trimmed at the other end of its audio, and turns back", async () => {
    await actions.studioImport(["C:\\Audio\\Vox.wav"]);
    const c = sel().clip, all = c.length;
    await actions.studioOp({ op: "reverse", clip: c.id });
    expect(sel().clip.reversed).toBe(true);
    await actions.studioOp({ op: "trim", clip: c.id, start: 1000, end: all });
    expect(sel().clip).toMatchObject({ offset: 0, length: all - 1000 });
    expect(spare(sel().clip, all)).toEqual({ before: 1000, after: 0 });
    await actions.studioOp({ op: "split", clip: c.id, at: 5000 });
    const [a, b] = doc().tracks[0].clips;
    expect([a.offset, a.length, b.offset, b.length]).toEqual([all - 5000, 4000, 0, all - 5000]);
    await actions.studioOp({ op: "reverse", clip: a.id });
    expect(findClip(doc(), a.id)!.clip.reversed).toBeUndefined();
  });
});

describe("a part", () => {
  const add = async () => { await actions.studioPart({ recipe: { ...STARTERS[0].make(), bpm: 120 }, at: 48_000 }); return sel().clip; };
  it("lands on a track of its name, selected, and is repeated in time", async () => {
    const c = await add();
    expect(doc().tracks[0].name).toBe("Beat");
    expect(mediaName(doc().media[0])).toBe("Beat");
    actions.studioRepeat(c.id);
    await new Promise((r) => setTimeout(r, 60));
    // four bars at 120 are eight seconds, though it rings longer
    expect(sel().clip.start).toBe(48_000 + 8 * 48_000);
    expect(c.length).toBeGreaterThan(8 * 48_000);
  });
  it("changes wherever it is played, or in one clip only, and goes with the tempo", async () => {
    const c = await add();
    actions.studioRepeat(c.id);
    await new Promise((r) => setTimeout(r, 60));
    const other = sel().clip.id;
    const r = () => doc().media.find((m) => m.id === findClip(doc(), c.id)!.clip.media)!.recipe!;
    await actions.studioPart({ clip: c.id, recipe: { ...r(), pattern: { ...r().pattern, repeats: 2 } } });
    expect(findClip(doc(), other)!.clip.length).toBe(findClip(doc(), c.id)!.clip.length);
    await actions.studioPart({ clip: c.id, alone: true, recipe: { ...r(), name: "Fill" } });
    expect(new Set(doc().tracks[0].clips.map((x) => x.media)).size).toBe(2);
    const was = findClip(doc(), c.id)!.clip.length;
    await actions.studioOp({ op: "tempo", bpm: 60, numerator: 4, denominator: 4 });
    expect(findClip(doc(), c.id)!.clip.length).toBeGreaterThan(was * 1.8);
    expect(r().bpm).toBe(60);
  });
});

describe("a frozen track", () => {
  it("refuses changes until it is freed, and a bounce stands beside it", async () => {
    await actions.studioImport(["C:\\Audio\\Vox.wav"]);
    const { clip, track } = sel();
    await actions.studioFreeze(track.id, true);
    expect(doc().tracks[0].frozen).toBeTruthy();
    expect(store.get().busy).toBeNull();
    await actions.studioOp({ op: "mute", clip: clip.id, mute: true });
    expect(sel().clip.mute).toBe(false);
    expect(store.get().notice?.text).toMatch(/frozen/);
    await actions.studioImport(["C:\\Audio\\Door.wav"], 0, track.id);
    expect(doc().tracks[0].clips).toHaveLength(1);
    await actions.studioFreeze(track.id, false);
    await actions.studioImport(["C:\\Audio\\Door.wav"], 0, track.id);
    expect(doc().tracks[0].clips).toHaveLength(2);
    await actions.studioBounce(track.id);
    expect(doc().tracks.slice(0, 2).map((t) => [t.name, t.mute])).toEqual([["Vox", true], ["Vox bounce", false]]);
  });
});

describe("listening to a sound", () => {
  it("replaces the one before, and the same one again stops it", async () => {
    await actions.audition("a", { kind: "file", path: "a" });
    await actions.audition("b", { kind: "file", path: "b" });
    expect(store.get().auditioning?.key).toBe("b");
    await actions.audition("b", { kind: "file", path: "b" });
    expect(store.get().auditioning).toBeNull();
  });
});

describe("the tags of a sound", () => {
  it("are tidied, kept, counted, and stand beside its category", () => {
    localStorage.clear(); resetLibMeta();
    setTags("a", [" Rain  Heavy ", "rain heavy", "", "Night"]);
    setTag("a", "Ambience");
    setTags("b", ["night"]);
    const { user } = getLibMeta();
    expect(wordsOf(user.a)).toEqual(["ambience", "rain heavy", "night"]);
    expect(tagsInUse(["a", "b"], user)[0]).toEqual({ tag: "night", n: 2 });
    expect(JSON.parse(localStorage.getItem("vyom.library.meta")!).a.tags).toEqual(["rain heavy", "night"]);
    setTags("b", []);
    expect(getLibMeta().user.b.tags).toBeUndefined();
    expect(cleanTag("x".repeat(80))).toHaveLength(32);
  });
});

describe("the EQ of one channel", () => {
  it("starts as the shared curve, moves alone, and joins the rest again", () => {
    actions.resetEq();
    actions.patchBand(0, { gainDb: 3 });
    actions.setEqChannel(2);
    expect(eqOf(store.get().params, 2)[0].gainDb).toBe(3);
    actions.patchBand(1, { gainDb: -4 });
    const p = store.get().params;
    expect(p.eq[1].gainDb).toBe(0);
    expect(p.eqChannels).toHaveLength(3);
    expect(p.eqChannels!.slice(0, 2)).toEqual([null, null]);
    expect(p.eqChannels![2]![0].gainDb).toBe(3);
    actions.joinEq(2);
    expect(store.get().params.eqChannels).toEqual([]);
    actions.setEqChannel(null);
    actions.resetEq();
    expect(store.get().params.eq).toEqual(DEFAULT_BANDS);
  });
});

it("hears two sounds against each other", async () => {
  await actions.studioImport(["C:\\Audio\\Vox.wav"]);
  const t = await bridge.studioTone({ kind: "channel", id: doc().tracks[0].id }, { kind: "file", path: "C:\\Audio\\Ref.wav" }, "stereo", null);
  expect([t.name, t.other!.name, t.levels.length, t.other!.toMatch.length]).toEqual(["Vox", "Ref", 120, 31]);
});
