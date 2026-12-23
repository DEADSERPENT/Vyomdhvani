// What an export does to the audio, in plain terms, from the settings chosen. The claims here are the ones the
// engine's tests measure (crates/audio-resample/tests/quality.rs and crates/audio-export/tests/fidelity.rs).

import type { ExportFormat, Track } from "../services/types";

export interface QualityReport {
  /** `exact` means the output is a sample-for-sample copy of the source. */
  verdict: "exact" | "transparent" | "reduced";
  headline: string;
  lines: string[];
}

/** The limiter's ceiling until the user sets one. While nothing else is on, the export leaves a limiter at this ceiling out. */
export const DEFAULT_CEILING_DB = -1;

const LOSSY = /^(mp3|mp2|mp1|aac|vorbis|opus)/i;

const depthOf = (f: ExportFormat): number => (f === "pcm16" || f === "flac16" ? 16 : f === "pcm24" || f === "flac24" ? 24 : 32);
const khz = (hz: number) => `${(hz / 1000).toFixed(hz % 1000 === 0 ? 0 : 1)} kHz`;

export function describeExportQuality(a: {
  format: ExportFormat;
  /** Target sample rate; null keeps the source rate. */
  rateHz: number | null;
  track: Pick<Track, "codec" | "bits" | "sampleRate"> | null;
  /** How many processing stages change the signal (EQ, effects, spatial). */
  activeStages: number;
  limiterOn: boolean;
  limiterCeilingDb: number;
  /** The source is the Studio's mix: 32-bit float at the session's rate. */
  mix?: boolean;
}): QualityReport {
  const { format, track } = a;
  const lines: string[] = [];
  const depth = depthOf(format);
  const isFloat = format === "float32";
  const isInt32 = format === "pcm32";
  const lossy = !!track && LOSSY.test(track.codec);
  const srcRate = track?.sampleRate ?? null;
  const resampling = a.rateHz !== null && srcRate !== null && a.rateHz !== srcRate;
  const limiterIn = a.limiterOn && (a.activeStages > 0 || a.limiterCeilingDb !== DEFAULT_CEILING_DB);
  const untouched = a.activeStages === 0 && !resampling && !limiterIn;
  const srcBits = track?.bits ?? null;

  // bit depth
  if (isFloat) lines.push("32-bit float: the audio is stored as the engine produced it. No requantisation, no dither.");
  else if (isInt32) lines.push("32-bit integer: holds the engine's 24-bit-accurate result exactly. No dither needed.");
  else if (depth === 24) lines.push("24-bit: audio already at 24 bits or less is copied exactly, including digital silence. Processed audio gets TPDF dither (noise floor about −144 dBFS).");
  else lines.push("16-bit: audio already at 16 bits is copied exactly. Higher-depth or processed audio is reduced with TPDF dither (noise floor about −96 dBFS), which turns rounding error into steady noise instead of distortion.");

  // sample rate
  if (resampling && a.rateHz !== null && srcRate !== null) {
    lines.push(
      a.rateHz > srcRate
        ? `Sample rate ${khz(srcRate)} to ${khz(a.rateHz)}: a sinc converter, flat within 0.01 dB to 20 kHz, images and noise below −130 dB (measured). It adds no content above ${khz(srcRate)}.`
        : `Sample rate ${khz(srcRate)} to ${khz(a.rateHz)}: a sinc converter, flat within 0.01 dB to 20 kHz, aliasing below −130 dB (measured). Content above ${khz(a.rateHz / 2)} is removed.`,
    );
  } else {
    lines.push("Sample rate unchanged: no conversion.");
  }

  // processing and the limiter
  lines.push(a.activeStages === 0 ? (a.mix ? "No processing after the mix: the output is the master, as the Studio plays it." : "No processing: the output is the source.") : `${a.activeStages} processing stage${a.activeStages === 1 ? "" : "s"} active; the processing runs in 32-bit float.`);
  lines.push(a.limiterOn && !limiterIn ? isFloat ? "Nothing is processed, so the limiter is left out: every peak is copied as it is." : "Nothing is processed, so the limiter is left out. It steps in only if a peak would clip in this format." : a.limiterOn ? `True-peak limiter at ${a.limiterCeilingDb.toFixed(1)} dBTP: audio below the ceiling is untouched; only peaks above it are reduced.` : "Limiter off: peaks are not controlled. Check the reported true peak.");

  // the source
  if (lossy && track) lines.push(`The source is ${track.codec}, a lossy format. An export cannot restore detail that was already discarded; a lossless format only avoids losing more.`);

  // A lossy or unknown source decodes to full-resolution float, so only 24-bit and up keeps all of it.
  const depthKeepsSource = isFloat || isInt32 || depth >= (srcBits ?? 24);
  let verdict: QualityReport["verdict"];
  let headline: string;
  if (a.mix && untouched && isFloat) {
    verdict = "exact";
    headline = "Bit-exact copy of the mix";
  } else if (a.mix && depth >= 24) {
    verdict = "transparent";
    headline = "Full resolution render";
  } else if (untouched && depthKeepsSource && !lossy) {
    verdict = "exact";
    headline = "Bit-exact copy of the source";
  } else if (depthKeepsSource) {
    verdict = "transparent";
    headline = untouched ? "Lossless container (the source is already lossy)" : "Full resolution render";
  } else {
    verdict = "reduced";
    headline = `Reduced to ${depth}-bit with dither`;
  }
  return { verdict, headline, lines };
}
