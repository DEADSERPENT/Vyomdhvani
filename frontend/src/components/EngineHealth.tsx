import { bridge } from "../services/audioBridge";
import { usePoll } from "../hooks/usePoll";
import { assessHealth } from "../lib/health";
import { Spec } from "./ui";

const TONE = { idle: "text-mute", ok: "text-oxide", warn: "text-signal", bad: "text-signal" } as const;

/** How the real-time side is doing, and the threads the engine runs. Numbers only: no audio crosses this boundary. */
export function EngineHealth() {
  const h = usePoll(() => bridge.engineHealth(), 1000);
  const a = assessHealth(h);
  return (
    <div className="flex flex-col gap-3">
      <p className={`m-0 text-[13px] ${TONE[a.level]}`} role="status">{a.headline}</p>
      {a.notes.length > 0 && <ul className="m-0 list-disc pl-5 text-[12px] leading-[1.6] text-bone-dim">{a.notes.map((n) => <li key={n}>{n}</li>)}</ul>}
      {h && (
        <dl className="m-0">
          <Spec k="Blocks rendered" v={h.blocks.toLocaleString()} />
          <Spec k="Block time (mean · p99 · max)" v={`${h.blockMeanUs.toFixed(0)} · ${h.blockP99Us.toFixed(0)} · ${h.blockMaxUs.toFixed(0)} µs`} />
          <Spec k="Late blocks" v={String(h.deadlineMisses)} />
          <Spec k="Underruns" v={`${h.underruns}${h.underrunFrames ? ` (${h.underrunFrames} fr)` : ""}`} />
          <Spec k="Graph changes" v={`${h.graphSwaps}${h.swapsRejected ? ` · ${h.swapsRejected} refused` : ""}`} />
        </dl>
      )}
      {h && (
        <details className="group">
          <summary className="label cursor-pointer select-none">Threads ({h.threads.length})</summary>
          <ul className="m-0 mt-2 flex list-none flex-col gap-2 p-0">
            {h.threads.map((t) => (
              <li key={t.name} className="grid grid-cols-[116px_1fr] items-start gap-2 text-[12px] leading-[1.5]">
                <span className={`num ${t.realTime ? "text-signal" : "text-bone"}`}>{t.name}{t.realTime ? " ●" : ""}</span>
                <span className="text-bone-dim">{t.role}</span>
              </li>
            ))}
          </ul>
        </details>
      )}
    </div>
  );
}
