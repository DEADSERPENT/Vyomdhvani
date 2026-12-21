import { AlertTriangle } from "lucide-react";
import { GlassReadout } from "../controls";
import { describeLevels } from "../lib/levels";
import { useStore } from "../lib/store";

const fmt = (db: number) => (db <= -100 ? "−∞" : `${db.toFixed(1)}`);

/** Input and output peaks, headroom, limiter gain reduction and a clip warning, all from the engine. */
export function LevelReadout() {
  const status = useStore((s) => s.status);
  const params = useStore((s) => s.params);
  const l = describeLevels(status, params);
  const tone = l.state === "clip" ? "text-signal" : l.state === "limiting" ? "text-amber" : "text-bone";
  const t = l.state === "clip" ? "bad" : l.state === "limiting" ? "warn" : undefined;
  const cell = (k: string, v: string, unit: string, t?: "warn" | "bad") => <GlassReadout label={k} value={v} unit={unit} tone={t} />;
  return (
    <div className="flex flex-col gap-2" aria-label="Signal levels">
      <div className="grid grid-cols-[repeat(auto-fit,minmax(112px,1fr))] gap-2.5">
        {cell("Input peak", fmt(l.inputDb), "dBFS")}
        {cell("Output peak", fmt(l.outputDb), "dBFS", t)}
        {cell("Headroom", Number.isFinite(l.headroomDb) && l.outputDb > -100 ? l.headroomDb.toFixed(1) : "—", "dB", l.outputDb > -100 && l.headroomDb < 1 ? "warn" : undefined)}
        {cell("Limiter", l.reductionDb > 0.05 ? `−${l.reductionDb.toFixed(1)}` : "0.0", "dB GR", l.reductionDb > 0.05 ? "warn" : undefined)}
      </div>
      <p className={`m-0 flex items-center gap-1.5 text-[12px] ${tone}`} role={l.state === "clip" ? "alert" : "status"}>
        {l.state === "clip" && <AlertTriangle size={13} />}
        {l.message}
      </p>
    </div>
  );
}
