import { AnimatePresence, motion } from "motion/react";
import { useEffect, useRef, useState } from "react";
import { bridge } from "../services/audioBridge";
import { usePoll } from "../hooks/usePoll";
import { peakFraction } from "../lib/health";
import { fmtDb } from "../lib/format";
import { actions, useStore, type PageId } from "../lib/store";

const chText = (n: number) => (n === 0 ? "" : n === 1 ? "mono" : n === 2 ? "stereo" : n === 6 ? "5.1" : n === 8 ? "7.1" : `${n} ch`);

/** Where each stage is edited. */
const EDITOR: Record<string, { page: PageId; label: string }> = {
  Input: { page: "library", label: "Open the library" },
  "Meters and widening": { page: "dsp", label: "Open DSP" },
  Equaliser: { page: "eq", label: "Open the equaliser" },
  "Effects rack": { page: "dsp", label: "Open DSP" },
  "Spatial mode": { page: "spatial", label: "Open Spatial" },
  "Output stage": { page: "eq", label: "Open the limiter" },
  Output: { page: "devices", label: "Open Devices" },
};

const HOLD_DECAY_DB_PER_SEC = 18;

/**
 * The engine's graph as it is running: each stage with its channels, latency and the peak it is producing now.
 * Read about ten times a second from the engine's shared meters; it never touches the render thread.
 * A stage opens to show its peak hold and a way into its editor; signal visibly flows down the line while audio plays.
 */
export function GraphView() {
  const g = usePoll(() => bridge.graphStatus(), 100);
  const playing = useStoreState();
  const [open, setOpen] = useState<string | null>(null);
  const [hold, setHold] = useState<Record<string, number>>({});
  const held = useRef<Record<string, { db: number; at: number }>>({});

  useEffect(() => {
    if (!g) return;
    const now = performance.now();
    const next: Record<string, number> = {};
    for (const s of g.stages) {
      const prev = held.current[s.name];
      const decayed = prev ? prev.db - ((now - prev.at) / 1000) * HOLD_DECAY_DB_PER_SEC : -120;
      const db = Math.max(s.peakDb, decayed);
      if (!prev || db !== decayed) held.current[s.name] = { db, at: now };
      next[s.name] = db;
    }
    setHold(next);
  }, [g]);

  if (!g) return null;
  return (
    <div className="pt-3" aria-label="Signal graph">
      <div className="mb-2 flex items-baseline justify-between">
        <span className="label-b">Graph</span>
        <span className="label num">{g.latencyFrames} fr · {g.latencyMs.toFixed(1)} ms latency</span>
      </div>
      <ol className="m-0 list-none p-0">
        {g.stages.map((s, i) => {
          const last = i === g.stages.length - 1;
          const f = peakFraction(s.peakDb);
          const isOpen = open === s.name;
          const editor = EDITOR[s.name];
          const h = hold[s.name] ?? -120;
          return (
            <li key={s.name} className="grid grid-cols-[14px_1fr] gap-2">
              <span className="relative flex justify-center" aria-hidden>
                <span className={`mt-[9px] h-[7px] w-[7px] rounded-full transition-colors ${isOpen ? "bg-bone" : "bg-signal"}`} />
                {!last && (
                  <span className="absolute top-[18px] bottom-[-9px] w-px overflow-hidden bg-rule-strong">
                    {playing && <span className="flow absolute left-0 h-[10px] w-px bg-signal" style={{ animationDelay: `${i * 0.18}s` }} />}
                  </span>
                )}
              </span>
              <div className="pb-[9px]">
                <button
                  type="button" aria-expanded={isOpen} onClick={() => setOpen(isOpen ? null : s.name)}
                  className="block w-full cursor-pointer border-0 bg-transparent p-0 text-left font-[inherit] transition-colors hover:bg-bone/5"
                >
                  <span className="flex items-baseline justify-between gap-2">
                    <span className="text-[12.5px] text-bone">{s.name}</span>
                    <span className="label num normal-case tracking-[0.02em]">
                      {s.inChannels > 0 && s.outChannels > 0 ? `${chText(s.inChannels)} → ${chText(s.outChannels)}` : chText(s.inChannels || s.outChannels)}
                      {s.latencyFrames > 0 ? ` · ${s.latencyFrames} fr` : ""}
                    </span>
                  </span>
                  <span className="mt-1 flex items-center gap-2" role="meter" aria-label={`${s.name} peak`} aria-valuemin={-60} aria-valuemax={0} aria-valuenow={Math.max(-60, Math.round(s.peakDb))}>
                    <span className="relative h-[3px] flex-1 overflow-hidden rounded-full bg-rule">
                      <span className="absolute inset-y-0 left-0 rounded-full bg-signal transition-[width] duration-100" style={{ width: `${f * 100}%` }} />
                    </span>
                    <span className="label num w-[42px] text-right normal-case tracking-normal">{s.peakDb <= -119 ? "—" : fmtDb(s.peakDb)}</span>
                  </span>
                </button>
                <AnimatePresence initial={false}>
                  {isOpen && (
                    <motion.div
                      initial={{ height: 0, opacity: 0 }} animate={{ height: "auto", opacity: 1 }} exit={{ height: 0, opacity: 0 }}
                      transition={{ duration: 0.22, ease: [0.2, 0.7, 0.2, 1] }} className="overflow-hidden"
                    >
                      <dl className="m-0 mt-2 grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 border-l border-rule-strong pl-3 text-[11.5px]">
                        <dt className="label">Channels</dt>
                        <dd className="num m-0 text-bone">{s.inChannels > 0 ? chText(s.inChannels) : "—"} in · {s.outChannels > 0 ? chText(s.outChannels) : "—"} out</dd>
                        <dt className="label">Latency</dt>
                        <dd className="num m-0 text-bone">{s.latencyFrames} fr · {((s.latencyFrames * 1000) / g.sampleRate).toFixed(2)} ms</dd>
                        <dt className="label">Peak hold</dt>
                        <dd className="num m-0 text-bone">{h <= -119 ? "—" : `${fmtDb(h)} dBFS`}</dd>
                      </dl>
                      {editor && (
                        <button type="button" onClick={() => actions.setPage(editor.page)} className="label mt-2 ml-3 cursor-pointer border-0 bg-transparent p-0 font-[inherit] text-signal hover:text-bone">
                          {editor.label} ›
                        </button>
                      )}
                    </motion.div>
                  )}
                </AnimatePresence>
              </div>
            </li>
          );
        })}
      </ol>
    </div>
  );
}

/** True while the engine is playing, which is when signal is actually flowing. */
function useStoreState(): boolean {
  const s = useStore((x) => x.status?.state);
  return s === "playing";
}
