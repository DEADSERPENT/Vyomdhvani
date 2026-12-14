import type { Params, Status } from "../services/types";

export interface Levels {
  inputDb: number;
  outputDb: number;
  /** Distance from the output peak to the ceiling (the limiter ceiling, or full scale with no limiter). */
  headroomDb: number;
  /** Limiter gain reduction right now, dB (>= 0). */
  reductionDb: number;
  clipped: number;
  /** "ok" | "limiting" | "clip" | "idle" */
  state: "idle" | "ok" | "limiting" | "clip";
  message: string;
}

const FLOOR = -120;

/** Turn engine telemetry into what a level readout shows, including a plain statement of what is happening. */
export function describeLevels(status: Status | null, params: Params): Levels {
  if (!status || status.state === "stopped" || status.peaksDb.length === 0) {
    return { inputDb: FLOOR, outputDb: FLOOR, headroomDb: Infinity, reductionDb: 0, clipped: status?.clippedSamples ?? 0, state: "idle", message: "No signal" };
  }
  const outputDb = Math.max(FLOOR, ...status.peaksDb);
  const ceiling = params.limiterEnabled ? params.limiterCeilingDb : 0;
  const headroomDb = ceiling - outputDb;
  const reductionDb = Math.max(0, status.gainReductionDb);
  const clipped = status.clippedSamples;
  let state: Levels["state"] = "ok";
  let message = `${headroomDb.toFixed(1)} dB headroom to ${params.limiterEnabled ? "the limiter ceiling" : "full scale"}`;
  if (reductionDb > 0.05) {
    state = "limiting";
    message = `Limiter is reducing gain by ${reductionDb.toFixed(1)} dB`;
  }
  if (clipped > 0) {
    state = "clip";
    message = params.limiterEnabled
      ? `${clipped} output samples reached full scale since this track was loaded`
      : `Clipping: ${clipped} output samples reached full scale and the limiter is off`;
  }
  return { inputDb: Math.max(FLOOR, status.inputPeakDb), outputDb, headroomDb, reductionDb, clipped, state, message };
}
