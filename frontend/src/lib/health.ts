import type { EngineHealth } from "../services/types";

export type HealthLevel = "idle" | "ok" | "warn" | "bad";

export interface HealthAssessment {
  level: HealthLevel;
  headline: string;
  notes: string[];
}

/** Plain words for the real-time counters. Rare late blocks are a warning; a pattern of them, or repeated underruns, is a fault. */
export function assessHealth(h: EngineHealth | null): HealthAssessment {
  if (!h) return { level: "idle", headline: "Engine health is not available", notes: [] };
  if (h.blocks === 0) return { level: "idle", headline: "The engine has not rendered yet", notes: [] };
  const notes: string[] = [];
  let level: HealthLevel = "ok";
  const raise = (l: HealthLevel) => {
    const order: HealthLevel[] = ["idle", "ok", "warn", "bad"];
    if (order.indexOf(l) > order.indexOf(level)) level = l;
  };
  if (h.deadlineMisses > 0) {
    notes.push(`${h.deadlineMisses} block${h.deadlineMisses === 1 ? "" : "s"} took longer than the audio they carried (slowest ${(h.blockMaxUs / 1000).toFixed(1)} ms).`);
    raise(h.deadlineMisses / h.blocks > 1e-3 ? "bad" : "warn");
  }
  if (h.underruns > 0) {
    notes.push(`${h.underruns} underrun${h.underruns === 1 ? "" : "s"}: the decoder was late with ${h.underrunFrames} frames.`);
    raise(h.underruns > 10 ? "bad" : "warn");
  }
  if (h.swapsRejected > 0) {
    notes.push(`${h.swapsRejected} graph change${h.swapsRejected === 1 ? " was" : "s were"} refused because it did not fit the running graph.`);
    raise("warn");
  }
  if (h.retireBacklog > 0) notes.push("A change waited for the controller to free the previous graph. Nothing was dropped.");
  if (h.eventsDropped > 0) notes.push(`${h.eventsDropped} diagnostic event${h.eventsDropped === 1 ? " was" : "s were"} dropped under load. Totals above are still exact.`);
  const headline = level === "ok" ? "Rendering on time" : level === "warn" ? "Rendering, with late blocks or underruns to look at" : "Rendering is missing its deadlines";
  return { level, headline, notes };
}

/** Where a peak sits on a meter that runs from -60 dBFS to 0. */
export function peakFraction(db: number): number {
  if (!Number.isFinite(db)) return 0;
  return Math.min(1, Math.max(0, (db + 60) / 60));
}
