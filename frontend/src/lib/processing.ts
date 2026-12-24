import type { Mode, Params } from "../services/types";
import { channelCount, type CustomLayout } from "./layout";
import { effectiveOrder } from "./fxChain";

export interface Stage {
  id: string;
  label: string;
  /** True when the stage changes the signal (an inactive stage is a bit-exact pass-through). */
  active: boolean;
  detail: string;
}

const db = (v: number) => `${v > 0 ? "+" : ""}${v.toFixed(1)} dB`;

const SPATIAL_LABEL: Record<Mode["kind"], string> = {
  bypass: "Original (no spatial processing)",
  orbit: "Orbit: stereo pan trajectory",
  upmix: "Speaker upmix",
  binauralOrbit: "HRTF orbit (headphones)",
  virtualSurround: "Virtual surround (headphones)",
  space3d: "3D",
  objects: "Objects: each channel placed in 3D",
};

/**
 * The full processing graph in the order the engine runs it. Live playback and offline export run
 * this same graph, so the list is the same for both. The effects between the equaliser and the spatial
 * stage run in the order set on the DSP page; the rest is fixed. It is shown,
 * not configurable.
 */
export function processingStages(params: Params, mode: Mode, custom: CustomLayout | null = null): Stage[] {
  const fx = params.fx;
  const bands = params.eq.filter((b) => b.enabled !== false && Math.abs(b.gainDb) > 1e-6);
  const filt = [fx.filters.hpEnabled && `high-pass ${fx.filters.hpHz.toFixed(0)} Hz`, fx.filters.lpEnabled && `low-pass ${fx.filters.lpHz.toFixed(0)} Hz`].filter(Boolean) as string[];

  const spatialDetail = custom
    ? `Custom array: ${custom.speakers.length} speakers to ${channelCount(custom)} channels`
    : mode.kind === "upmix" && (mode.layout as string) === "stereo" ? "Speaker layout: stereo"
    : mode.kind === "upmix" || mode.kind === "virtualSurround" ? `${SPATIAL_LABEL[mode.kind]}, ${mode.layout}${mode.decode === "matrix" ? ", matrix decoding" : ""}`
    : mode.kind === "space3d" ? `3D, ${mode.scene} scene (${mode.target === "headphones" ? "headphones, HRTF" : `${mode.target} speakers, VBAP`})`
    : mode.kind === "objects" ? `${SPATIAL_LABEL.objects} (${mode.objects.length} sources to ${mode.target === "headphones" ? "headphones, HRTF" : `${mode.target} speakers, VBAP`})`
    : SPATIAL_LABEL[mode.kind];

  // Indexed by the engine's stage number (see lib/fxChain.ts).
  const rack: Stage[] = [
    { id: "filters", label: "High / low-pass", active: filt.length > 0, detail: filt.length ? filt.join(", ") : "off" },
    { id: "comp", label: "Compressor", active: fx.comp.enabled, detail: fx.comp.enabled ? `${fx.comp.thresholdDb.toFixed(0)} dB threshold, ${fx.comp.ratio}:1, ${db(fx.comp.makeupDb)} makeup` : "off" },
    { id: "sat", label: "Saturation", active: fx.sat.enabled, detail: fx.sat.enabled ? `${fx.sat.driveDb.toFixed(1)} dB drive, ${(fx.sat.mix * 100).toFixed(0)}% mix` : "off" },
    { id: "width", label: "Stereo width / mid-side", active: fx.width.enabled, detail: fx.width.enabled ? `width ${fx.width.width.toFixed(2)}, mid ${db(fx.width.midDb)}, side ${db(fx.width.sideDb)}` : "off" },
    { id: "crossfeed", label: "Crossfeed", active: fx.crossfeed.enabled, detail: fx.crossfeed.enabled ? `${db(fx.crossfeed.levelDb)} at ${fx.crossfeed.cutoffHz.toFixed(0)} Hz` : "off" },
    { id: "mod", label: "Modulation", active: fx.modulation.enabled, detail: fx.modulation.enabled ? `${fx.modulation.kind}, ${fx.modulation.rateHz.toFixed(2)} Hz, ${(fx.modulation.mix * 100).toFixed(0)}% mix` : "off" },
    { id: "delay", label: "Delay", active: fx.delay.enabled, detail: fx.delay.enabled ? `${fx.delay.timeMs.toFixed(0)} ms, ${(fx.delay.feedback * 100).toFixed(0)}% feedback${fx.delay.pingPong ? ", ping-pong" : ""}` : "off" },
    { id: "reverb", label: "Reverb", active: fx.reverb.enabled, detail: fx.reverb.enabled ? `${fx.reverb.decaySecs.toFixed(1)} s decay, ${(fx.reverb.mix * 100).toFixed(0)}% mix` : "off" },
  ];
  return [
    { id: "eq", label: "Equaliser", active: bands.length > 0, detail: bands.length ? `${bands.length} of ${params.eq.length} bands moved` : "flat" },
    ...effectiveOrder(fx).map((i) => rack[i]),
    { id: "spatial", label: "Spatial", active: custom !== null || mode.kind !== "bypass", detail: spatialDetail },
    { id: "bass", label: "Bass management", active: params.bassManagement, detail: params.bassManagement ? "on" : "off" },
    { id: "gain", label: "Output gain", active: Math.abs(params.gainDb) > 1e-6, detail: db(params.gainDb) },
    { id: "limiter", label: "True-peak limiter", active: params.limiterEnabled, detail: params.limiterEnabled ? `${params.limiterCeilingDb.toFixed(1)} dBTP ceiling` : "off" },
  ];
}

/** The layout an export of this mode produces for a given source channel count. */
export function exportLayout(mode: Mode, sourceChannels: number, custom: CustomLayout | null = null): string {
  if (custom) return `${channelCount(custom)}-channel array`;
  if (mode.kind === "upmix") return mode.layout;
  if (mode.kind === "binauralOrbit" || mode.kind === "virtualSurround" || mode.kind === "orbit") return "stereo";
  if (mode.kind === "objects" || mode.kind === "space3d") return mode.target === "headphones" ? "stereo" : mode.target;
  return sourceChannels === 6 ? "5.1" : sourceChannels === 8 ? "7.1" : sourceChannels === 1 ? "mono" : "stereo";
}
