import { AlertTriangle } from "lucide-react";
import { describeLevels } from "../lib/levels";
import { useStore } from "../lib/store";

const fmt = (db: number) => (db <= -100 ? "−∞" : `${db.toFixed(1)}`);

/** Input and output peaks, headroom, limiter gain reduction and a clip warning, all from the engine. */
export function LevelReadout() {
  const status = useStore((s) => s.status);
  const params = useStore((s) => s.params);
  const l = describeLevels(status, params);
  const tone = l.state === "clip" ? "text-signal" : l.state === "limiting" ? "text-amber" : "text-bone";
  const cell = (k: string, v: string, unit: string, cls = "text-bone") => (
    <div>
      <div className="label">{k}</div>
      <div className={`num text-[17px] ${cls}`}>{v}<span className="ml-1 text-[11px] text-mute">{unit}</span></div>
    </div>
  );
  return (
    <div className="flex flex-col gap-2" aria-label="Signal levels">
      <div className="grid grid-cols-[repeat(auto-fit,minmax(150px,1fr))] gap-3">
        {cell("Input peak", fmt(l.inputDb), "dBFS")}
        {cell("Output peak", fmt(l.outputDb), "dBFS", tone)}
        {cell("Headroom", Number.isFinite(l.headroomDb) && l.outputDb > -100 ? l.headroomDb.toFixed(1) : "—", "dB", l.outputDb > -100 && l.headroomDb < 1 ? "text-amber" : "text-bone")}
        {cell("Limiter", l.reductionDb > 0.05 ? `−${l.reductionDb.toFixed(1)}` : "0.0", "dB GR", l.reductionDb > 0.05 ? "text-amber" : "text-bone")}
      </div>
      <p className={`m-0 flex items-center gap-1.5 text-[12.5px] ${tone}`} role={l.state === "clip" ? "alert" : "status"}>
        {l.state === "clip" && <AlertTriangle size={13} />}
        {l.message}
      </p>
    </div>
  );
}
