import { describe, expect, it } from "vitest";
import { autoParams, laneRange } from "./automation";
import { EFFECT_PRESETS, EFFECTS, effectOf, layoutOf, newInsert, presetInUse, showSetting, stepOf, valueOf, withValue } from "./effects";
import { modValue, newModulator } from "./modulation";
import { applyStrip } from "./stripPresets";
import { cleanStrip, defaultStrip, keySources, type StudioDoc, type StudioTrack } from "./studio";

const track = (over: Partial<StudioTrack>): StudioTrack => ({ id: "t", name: "T", kind: "audio", channels: 2, gainDb: 0, pan: 0, mute: false, solo: false, colour: null, output: null, sends: [], clips: [], ...over });
const doc = (...tracks: StudioTrack[]) => ({ tracks }) as unknown as StudioDoc;

describe("the effects rack", () => {
  it("has presets only with settings that exist, inside their range", () => {
    for (const [kind, list] of Object.entries(EFFECT_PRESETS)) {
      const e = EFFECTS.find((x) => x.id === kind);
      expect(e, kind).toBeDefined();
      for (const p of list) for (const [id, v] of Object.entries(p.values)) {
        const s = e!.settings.find((x) => x.id === id);
        expect(s, `${kind} ${p.name} ${id}`).toBeDefined();
        expect(v >= s!.min && v <= s!.max && (!s!.choices || Number.isInteger(v)), `${kind} ${p.name} ${id}`).toBe(true);
      }
    }
  });

  it("shows every setting of every effect once, and a text for every value", () => {
    for (const e of EFFECTS) {
      const x = newInsert(e.id, e.id === "drive" ? { type: 2 } : {});
      expect(layoutOf(e, x).flatMap((b) => b.items.map((i) => i.s.id)).sort()).toEqual(e.settings.map((s) => s.id).sort());
      for (const b of layoutOf(e, x)) for (const { s, label } of b.items) {
        expect(label.length, `${e.id}.${s.id}`).toBeGreaterThan(0);
        for (const v of [s.min, s.default, s.max]) expect(showSetting(s, v), `${e.id}.${s.id}`).toMatch(/\S/);
        expect(showSetting(s, s.min)).not.toBe(showSetting(s, s.max));
        expect(stepOf(s)).toBeLessThan(s.max - s.min + 1);
      }
    }
    expect(layoutOf(effectOf("linearEq"), newInsert("linearEq")).map((b) => b.name)).toEqual([null, "Low", "Low mid", "Mid", "High mid", "High"]);
    expect(layoutOf(effectOf("drive"), newInsert("drive")).flatMap((b) => b.items).some((i) => i.s.id === "c1")).toBe(false);
    expect(showSetting(effectOf("formant").settings[0], 1.5)).toBe("E–I 50%");
  });

  it("keeps only what is not at its default", () => {
    const e = effectOf("filter"), freq = e.settings.find((s) => s.id === "freq")!;
    const x = withValue(newInsert("filter"), freq, 300);
    expect(valueOf(x, freq)).toBe(300);
    expect(withValue(x, freq, freq.default).values).toEqual({});
  });

  it("can be automated by effect, wherever it stands", () => {
    const a = newInsert("filter"), b = { ...newInsert("filter"), enabled: false }, c = newInsert("linearEq");
    const t = track({ strip: { ...defaultStrip(), rack: [a, b, c] } });
    const list = autoParams(doc(t), t).filter((q) => q.name.startsWith("rack."));
    expect(list.find((q) => q.name === `rack.${a.id}.freq`)).toMatchObject({ group: "Filter (1)", off: false, value: 1000, log: true });
    expect(list.find((q) => q.name === `rack.${b.id}.freq`)?.off).toBe(true);
    expect(list.some((q) => q.name.startsWith(`rack.${c.id}`))).toBe(false);
    expect(laneRange(t, `rack.${a.id}.res`)).toEqual([0, 1]);
    expect(laneRange(t, `rack.${a.id}.type`)).toBeNull();
    expect(laneRange(t, "rack.gone.freq")).toBeNull();
  });

  it("is part of the routing by its keys, and a preset brings effects of its own", () => {
    const key = { ...newInsert("vocoder"), key: "b" };
    const a = track({ id: "a", strip: { ...defaultStrip(), rack: [key] } }), b = track({ id: "b" });
    expect(keySources(doc(a, b), "b").map((x) => x.id)).toEqual([]);
    const strip = applyStrip(defaultStrip(), { ...defaultStrip(), rack: [key] });
    expect(strip.rack![0].kind).toBe("vocoder");
    expect(strip.rack![0].id).not.toBe(key.id);
    expect(cleanStrip(strip).rack).toHaveLength(1);
  });

  it("moves by modulators drawn as the engine plays them, and a preset keeps them on its effects", () => {
    const m = (shape: Parameters<typeof newModulator>[0]) => newModulator(shape, "x");
    expect([0, 0.25, 0.75].map((x) => modValue(m("triangle"), x, 2000))).toEqual([0, 1, -1]);
    expect(modValue(m("envelope"), 0.005, 2000)).toBeCloseTo(1);
    expect(modValue(m("envelope"), 0.3, 2000)).toBeCloseTo(0.5);
    expect(modValue(m("steps"), 0.3, 2000)).toBe(0.5);
    const x = newInsert("filter");
    const got = applyStrip(defaultStrip(), { ...defaultStrip(), rack: [x], mods: [newModulator("sine", `rack.${x.id}.freq`), newModulator("sine", "fx.input")] });
    expect(got.mods!.map((y) => y.target)).toEqual([`rack.${got.rack![0].id}.freq`, "fx.input"]);
  });

  it("says which preset an effect is set to, and when it was changed since", () => {
    for (const [kind, all] of Object.entries(EFFECT_PRESETS)) for (const p of all) {
      if (!Object.keys(p.values).length) continue;
      const x = { ...newInsert(kind, p.values), preset: p.name };
      expect(presetInUse(x)).toEqual({ name: p.name, changed: false });
      expect(presetInUse({ ...x, preset: undefined })).toEqual({ name: p.name, changed: false });
    }
    const x = { ...newInsert("tapeDelay", { ...EFFECT_PRESETS.tapeDelay[1].values, wear: 0.1 }), preset: "Vintage echo" };
    expect(presetInUse(x)).toEqual({ name: "Vintage echo", changed: true });
    expect(presetInUse(newInsert("tapeDelay"))).toBeNull();
  });
});
