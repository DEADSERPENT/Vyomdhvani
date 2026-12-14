// The diagnostics report as text. The engine has already removed paths and file names; this only formats it,
// and removes them again if any slipped through, so what is copied is safe to paste into a bug report.

import type { DiagnosticsReport } from "../services/types";

const WIN_PATH = /(?:[A-Za-z]:[\\/]|\\\\)[^\s"'<>|)\]}]*/g;

/** Replace anything that looks like a Windows path with `<path>`. */
export const scrubPaths = (s: string): string => s.replace(WIN_PATH, "<path>");

export function formatDiagnostics(r: DiagnosticsReport): string {
  const e = r.engine;
  const lines = [
    `Vyomdhvani ${r.appVersion}`,
    `Windows: ${scrubPaths(r.os)}`,
    `Architecture: ${r.arch}, ${r.cpuThreads} threads`,
    `Output devices: ${r.devices.length ? r.devices.map(scrubPaths).join("; ") : "none"}`,
    e
      ? `Engine: ${e.state}, underruns ${e.underruns}, buffer ${e.bufferedMs.toFixed(0)} ms, latency ${e.latencyFrames} frames${e.stream ? `, ${scrubPaths(e.stream)}` : ""}${e.error ? `, error: ${scrubPaths(e.error)}` : ""}`
      : "Engine: no track loaded",
    "",
    "Recent log:",
    ...r.logLines.map(scrubPaths),
  ];
  return lines.join("\n");
}
