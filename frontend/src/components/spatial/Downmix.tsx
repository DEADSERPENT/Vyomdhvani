// How a source with more channels than the output is folded into it.

import { Knob } from "../../controls";
import { actions, DEFAULT_DOWNMIX, useStore } from "../../lib/store";
import type { Downmix } from "../../services/types";
import { Switch } from "../ui";

const level = (v: number) => (v <= -60 ? "Off" : `${v > 0 ? "+" : v < 0 ? "−" : ""}${Math.abs(v).toFixed(1)} dB`);
const KNOBS: { id: "centreDb" | "surroundDb" | "heightDb" | "lfeDb"; label: string; max: number; hint: string }[] = [
  { id: "centreDb", label: "Centre", max: 0, hint: "Centre channel into left and right." },
  { id: "surroundDb", label: "Surround", max: 0, hint: "Surround channels into the front of their side." },
  { id: "heightDb", label: "Height", max: 0, hint: "Overhead channels into the speakers below them." },
  { id: "lfeDb", label: "LFE", max: 10, hint: "Subwoofer channel into left and right." },
];

export function DownmixParams({ channels }: { channels: number }) {
  const d = useStore((s) => s.params.downmix) ?? DEFAULT_DOWNMIX;
  const set = (v: Partial<Downmix>) => actions.patchParams({ downmix: { ...d, ...v } });
  return (
    <div role="group" aria-label="Downmix">
      <div className="mb-1.5 flex justify-between"><span className="label">Downmix</span><span className="cap">ITU-R BS.775 levels to start from</span></div>
      <div className="flex justify-around">
        {KNOBS.filter((k) => k.id !== "heightDb" || channels > 8).map((k) => (
          <Knob key={k.id} label={k.label} value={d[k.id]} min={-60} max={k.max} step={0.1} defaultValue={DEFAULT_DOWNMIX[k.id]} size={34} format={level} hint={k.hint} onChange={(v) => set({ [k.id]: Math.round(v * 10) / 10 })} />
        ))}
      </div>
      <div className="mt-1.5"><Switch label="Keep headroom" on={d.headroom} onChange={(headroom) => set({ headroom })} hint="Turns the mix down so full-scale channels fit together" /></div>
    </div>
  );
}
