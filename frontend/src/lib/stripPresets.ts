import { newInsert } from "./effects";
import { defaultStrip, type StudioStrip } from "./studio";

/** A channel strip kept under a name. */
export interface StripPreset { name: string; strip: StudioStrip }

type Part = { [K in keyof StudioStrip]?: StudioStrip[K] extends object ? Partial<StudioStrip[K]> : StudioStrip[K] };

function make(name: string, group: string, hint: string, part: Part, bands: Partial<StudioStrip["eq"]["bands"][number]>[] = []) {
  const s = defaultStrip() as unknown as Record<string, unknown>;
  for (const [k, v] of Object.entries(part)) s[k] = typeof v === "object" ? { ...(s[k] as object), enabled: true, ...v } : v;
  const strip = s as unknown as StudioStrip;
  if (bands.length) strip.eq = { ...strip.eq, enabled: true, bands: strip.eq.bands.map((b, i) => ({ ...b, ...bands[i] })) };
  return { name, group, hint, strip };
}

/** Starting points that come with the application. */
export const FACTORY_STRIPS: (StripPreset & { group: string; hint: string })[] = [
  make("Lead vocal", "Voice", "Low cut, presence and steady compression", { eq: { lowCut: true, lowCutHz: 90 }, comp: { thresholdDb: -20, ratio: 3.5, attackMs: 6, releaseMs: 90, makeupDb: 3 } }, [{}, { freq: 300, gainDb: -2.5, q: 1.2 }, { freq: 3200, gainDb: 2.5, q: 0.9 }, { freq: 10_000, gainDb: 2 }]),
  make("Backing vocals", "Voice", "Thinner and denser, to sit behind the lead", { eq: { lowCut: true, lowCutHz: 160 }, comp: { thresholdDb: -24, ratio: 5, attackMs: 3, releaseMs: 80, makeupDb: 4 } }, [{}, { freq: 350, gainDb: -3, q: 1 }, { freq: 2500, gainDb: -1.5, q: 0.8 }, { freq: 9000, gainDb: 2.5 }]),
  make("Dialogue", "Voice", "Clear speech at an even level", { eq: { lowCut: true, lowCutHz: 80 }, gate: { thresholdDb: -52, rangeDb: -12, attackMs: 2, holdMs: 120, releaseMs: 250 }, comp: { thresholdDb: -22, ratio: 3, attackMs: 5, releaseMs: 150, makeupDb: 4 } }, [{}, { freq: 250, gainDb: -2, q: 1.1 }, { freq: 3500, gainDb: 2, q: 0.9 }, {}]),
  make("Kick", "Drums", "Weight below, click above, tight tail", { gate: { thresholdDb: -32, rangeDb: -30, attackMs: 0.2, holdMs: 60, releaseMs: 120 }, comp: { thresholdDb: -16, ratio: 4, attackMs: 20, releaseMs: 90, makeupDb: 2 } }, [{ freq: 65, gainDb: 3 }, { freq: 350, gainDb: -5, q: 1.2 }, { freq: 3500, gainDb: 3, q: 1 }, {}]),
  make("Snare", "Drums", "Body, crack and less spill", { eq: { lowCut: true, lowCutHz: 90 }, gate: { thresholdDb: -34, rangeDb: -20, attackMs: 0.2, holdMs: 80, releaseMs: 140 }, comp: { thresholdDb: -18, ratio: 4, attackMs: 12, releaseMs: 100, makeupDb: 3 } }, [{}, { freq: 200, gainDb: 2.5, q: 1 }, { freq: 4500, gainDb: 3, q: 0.9 }, { freq: 9000, gainDb: 1.5 }]),
  make("Drum bus", "Drums", "Glue with the attack let through", { comp: { thresholdDb: -16, ratio: 2.5, attackMs: 30, releaseMs: 120, kneeDb: 8, makeupDb: 2 } }, [{ freq: 80, gainDb: 1.5 }, { freq: 400, gainDb: -1.5, q: 0.9 }, {}, { freq: 10_000, gainDb: 1.5 }]),
  make("Bass", "Instruments", "Even notes and a clear low end", { eq: { lowCut: true, lowCutHz: 35 }, comp: { thresholdDb: -22, ratio: 5, attackMs: 15, releaseMs: 150, makeupDb: 4 } }, [{ freq: 90, gainDb: 1.5 }, { freq: 280, gainDb: -3, q: 1.1 }, { freq: 900, gainDb: 2, q: 0.9 }, {}]),
  make("Electric guitar", "Instruments", "Out of the way of bass and vocal", { eq: { lowCut: true, lowCutHz: 100 }, comp: { thresholdDb: -16, ratio: 2.5, attackMs: 15, releaseMs: 140, makeupDb: 1.5 } }, [{}, { freq: 350, gainDb: -2, q: 1 }, { freq: 2800, gainDb: 1.5, q: 0.8 }, {}]),
  make("Acoustic guitar", "Instruments", "Less boom, more string", { eq: { lowCut: true, lowCutHz: 90 }, comp: { thresholdDb: -20, ratio: 2.5, attackMs: 12, releaseMs: 160, makeupDb: 2 } }, [{ freq: 180, gainDb: -2 }, { freq: 500, gainDb: -1.5, q: 1 }, { freq: 3500, gainDb: 1.5, q: 0.8 }, { freq: 10_000, gainDb: 2.5 }]),
  make("Piano", "Instruments", "Open, with a light hold on the peaks", { eq: { lowCut: true, lowCutHz: 40 }, comp: { thresholdDb: -18, ratio: 2, attackMs: 25, releaseMs: 200, kneeDb: 10, makeupDb: 1.5 } }, [{}, { freq: 300, gainDb: -2, q: 0.9 }, { freq: 3000, gainDb: 1, q: 0.8 }, { freq: 9000, gainDb: 1.5 }]),
  make("Mix bus", "Bus", "Gentle glue and a true-peak ceiling", { comp: { thresholdDb: -14, ratio: 1.8, attackMs: 30, releaseMs: 180, kneeDb: 10, makeupDb: 1 }, limiter: { ceilingDb: -1 } }),
];

/** Whether a strip is set as a preset sets it. Keys belong to the session, and the ids of effects to the channel: neither counts. */
export function sameStrip(a: StudioStrip, b: StudioStrip): boolean {
  const plain = (s: StudioStrip) => {
    const ids = new Map((s.rack ?? []).map((x, i) => [x.id, `#${i}`]));
    return JSON.stringify(sorted({
      ...s, preset: null, gate: { ...s.gate, key: null }, comp: { ...s.comp, key: null },
      rack: (s.rack ?? []).map((x) => ({ kind: x.kind, enabled: x.enabled, values: x.values ?? {} })),
      mods: (s.mods ?? []).map((m) => ({ ...m, target: m.target.replace(/^rack\.([^.]+)/, (_, id: string) => `rack.${ids.get(id) ?? id}`) })),
    }));
  };
  return plain(a) === plain(b);
}
const sorted = (v: unknown): unknown => (Array.isArray(v) ? v.map(sorted) : v && typeof v === "object" ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => (a < b ? -1 : 1)).map(([k, x]) => [k, sorted(x)])) : typeof v === "number" ? Math.round(v * 1e6) / 1e6 : v);

/** Put a preset on a channel. The keys of its gate and compressor belong to this session, so the channel keeps its own. */
export const applyStrip = (now: StudioStrip, preset: StudioStrip, name?: string): StudioStrip => {
  const s = JSON.parse(JSON.stringify(preset)) as StudioStrip;
  // effects of its own, and the modulators that move them go along
  const ids = new Map((s.rack ?? []).map((x) => [x.id, newInsert(x.kind).id]));
  const rack = (s.rack ?? []).map((x) => ({ ...x, id: ids.get(x.id)! }));
  const mods = (s.mods ?? []).map((m) => ({ ...m, target: m.target.replace(/^rack\.([^.]+)/, (_, id: string) => `rack.${ids.get(id) ?? id}`) }));
  return { ...s, gate: { ...s.gate, key: now.gate.key }, comp: { ...s.comp, key: now.comp.key }, rack, mods, preset: name };
};
