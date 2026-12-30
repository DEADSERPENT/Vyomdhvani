import { describe, expect, it } from "vitest";
import { showSetting } from "./effects";
import {
  doubled, dropNote, INSTRUMENTS, instrumentLayout, instrumentOf, newLayer, newZone, noteAt, noteName, parseNote, partFromFiles, patternSecs, putNote, rowsOf, soundInUse, SOUND_PRESETS, STARTERS,
  withLayerValue, withSteps, zonesFor, type Layer, type Pattern,
} from "./instruments";

const valid = (l: Layer) => {
  const e = instrumentOf(l.kind);
  for (const [id, v] of Object.entries(l.values ?? {})) {
    const s = e.settings.find((x) => x.id === id);
    expect(s, `${l.kind} ${l.preset} ${id}`).toBeDefined();
    expect(v >= s!.min && v <= s!.max && (!s!.choices || Number.isInteger(v)), `${l.kind} ${l.preset} ${id} = ${v}`).toBe(true);
  }
};
const p = (...notes: Pattern["notes"]): Pattern => ({ steps: 16, perBeat: 4, repeats: 1, swing: 0, notes });

describe("instruments", () => {
  it("lays out every setting of each once, with a text for its value", () => {
    for (const e of INSTRUMENTS) {
      const shown = instrumentLayout(e).flatMap((b) => b.items.map((i) => i.s.id));
      expect([...shown].sort()).toEqual(e.settings.map((s) => s.id).sort());
      for (const s of e.settings) expect(showSetting(s, s.default), `${e.id} ${s.id}`).not.toBe("");
    }
  });
  it("has presets and starting parts that only use settings there are, in their range", () => {
    for (const [kind, list] of Object.entries(SOUND_PRESETS)) for (const x of list) {
      const l = newLayer(kind, x.values, { preset: x.name });
      valid(l);
      expect(soundInUse(l)).toEqual({ name: x.name, changed: false });
    }
    for (const s of STARTERS) {
      const r = s.make();
      r.layers.forEach(valid);
      for (const n of r.pattern.notes) {
        expect(n.step + n.length <= r.pattern.steps, `${s.name} ${n.step}`).toBe(true);
        expect(r.layers.some((l) => n.pitch >= l.low && n.pitch <= l.high), `${s.name} plays ${n.pitch}`).toBe(true);
      }
      expect(s.make().layers).not.toBe(r.layers);
    }
  });
  it("says a preset was changed, and forgets a setting put back", () => {
    const l = newLayer("fm", SOUND_PRESETS.fm[0].values, { preset: "Electric piano" });
    const s = instrumentOf("fm").settings.find((x) => x.id === "feedback")!;
    const n = withLayerValue(l, s, 0.5);
    expect(soundInUse(n)).toEqual({ name: "Electric piano", changed: true });
    expect(soundInUse(withLayerValue(n, s, 0))).toEqual({ name: "Electric piano", changed: false });
    expect(soundInUse(newLayer("fm"))).toBeNull();
  });
});

describe("a pattern", () => {
  it("gives way on the same key, and only there", () => {
    const a = p({ step: 0, length: 8, pitch: 60, velocity: 1 }, { step: 4, length: 1, pitch: 62, velocity: 1 });
    const b = putNote(a, { step: 4, length: 2, pitch: 60, velocity: 0.5 });
    expect(b.notes.map((n) => [n.step, n.length, n.pitch])).toEqual([[0, 4, 60], [4, 2, 60], [4, 1, 62]]);
    expect(noteAt(b, 5, 60)).toBe(1);
    expect(noteAt(b, 6, 60)).toBe(-1);
    expect(dropNote(b, 1).notes).toHaveLength(2);
    expect(putNote(p(), { step: 14, length: 9, pitch: 1, velocity: 1 }).notes[0].length).toBe(2);
  });
  it("is cut, doubled and timed", () => {
    const a = p({ step: 0, length: 8, pitch: 60, velocity: 1 }, { step: 12, length: 1, pitch: 60, velocity: 1 });
    expect(withSteps(a, 4).notes).toEqual([{ step: 0, length: 4, pitch: 60, velocity: 1 }]);
    expect(doubled(a).notes.map((n) => n.step)).toEqual([0, 12, 16, 28]);
    expect(doubled({ ...a, steps: 200 }).steps).toBe(200);
    expect(patternSecs({ name: "", bpm: 120, layers: [], pattern: { ...a, repeats: 4 } })).toBe(8);
  });
  it("reads and writes notes by name", () => {
    for (let i = 0; i < 128; i++) expect(parseNote(noteName(i))).toBe(i);
    expect([parseNote("c#3"), parseNote("Bb2"), parseNote("60"), parseNote("H2"), parseNote("G9"), parseNote("A9"), parseNote("")]).toEqual([49, 46, 60, null, 127, null, null]);
  });
});

describe("the rows of the grid", () => {
  const file = (m: string) => m;
  it("are the sounds of a kit, or the keyboard", () => {
    const beat = STARTERS[0].make();
    const kit = rowsOf({ ...beat, bpm: 120 }, file);
    expect(kit.kit).toBe(true);
    expect(kit.rows.map((r) => r.label)).toEqual(["Open hat", "Tom", "Closed hat", "Clap", "Snare", "Kick"]);
    // a note nothing plays is still there to be taken away
    expect(rowsOf({ ...beat, bpm: 120, pattern: p({ step: 0, length: 1, pitch: 99, velocity: 1 }) }, file).rows[0]).toMatchObject({ pitch: 99, label: "D♯7" });
    const keys = rowsOf({ name: "", bpm: 120, pattern: p({ step: 0, length: 1, pitch: 110, velocity: 1 }), layers: [newLayer("fm")] }, file);
    expect([keys.kit, keys.rows[0].pitch, keys.rows.at(-1)!.pitch]).toEqual([false, 110, 24]);
  });
  it("spread several recordings over keys of their own and one over all", () => {
    const one = partFromFiles(["C:\\a\\Door.wav"]);
    expect([one.name, one.layers[0].zones![0].low, one.layers[0].zones![0].high]).toEqual(["Door", 0, 127]);
    const more = partFromFiles(["C:\\a\\1.wav", "C:\\a\\2.wav"]);
    expect(rowsOf({ ...more, bpm: 120 }, file).rows).toHaveLength(2);
    expect(zonesFor(["x"], more.layers[0].zones!)[0].root).toBe(38);
    expect(zonesFor(["x", "y"], [newZone("a")]).every((z) => z.low >= 0 && z.high <= 127)).toBe(true);
  });
});
