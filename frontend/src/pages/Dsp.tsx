import { SlotBar } from "../components/SlotBar";
import { ArrowDown, ArrowUp } from "lucide-react";
import { useState, type ReactNode } from "react";
import { TransferPlot } from "../components/TransferPlot";
import { compressorOutDb, filterResponseDb, saturationOut } from "../lib/dspCurves";
import { DEFAULT_ORDER, effectiveOrder, FX_STAGES, stageEnabled, type FxStageKey } from "../lib/fxChain";
import { Panel, Segmented, Switch } from "../components/ui";
import { BypassSwitch, GainReductionMeter, ParamGroup, ParamKnob } from "../controls";
import { matchingVenue } from "../lib/venues";
import { actions, useStore } from "../lib/store";
import type { Fx, ModKindName } from "../services/types";


function Block({ fig, title, on, onToggle, children }: { fig: string; title: string; on: boolean; onToggle: (v: boolean) => void; children: ReactNode; note?: string }) {
  return (
    <Panel fig={fig} title={title} className="shrink-0" bodyClass="flex flex-col gap-2.5 p-3" aside={<BypassSwitch stage={title} active={on} onChange={onToggle} size="sm" />}>
      <div className={on ? "flex flex-col gap-3" : "pointer-events-none flex flex-col gap-3 opacity-45"} aria-disabled={!on}>{children}</div>
    </Panel>
  );
}

function Venues() {
  const params = useStore((s) => s.params);
  const venues = useStore((s) => s.venues);
  const current = matchingVenue(venues, params);
  const last = useStore((s) => s.used.venue);
  const changed = !current && last ? last : null;
  return (
    <Panel
      fig="Fig. 10" title="Venues" className="shrink-0" bodyClass="p-3"
      aside={<>{(current || changed) && <span className="chip chip-on" role="status">{current ? current.name : `${changed} · changed`}</span>}<button type="button" className="btn btn-sm shrink-0" onClick={() => actions.resetFx()}>All effects off</button></>}
    >
      <div className="grid grid-cols-4 gap-2">
        {venues.map((v) => {
          const active = current?.name === v.name;
          return (
            <button
              key={v.name} type="button" aria-pressed={active} title={v.description} onClick={() => actions.applyVenue(v)}
              className={`cursor-pointer border px-3 py-1.5 text-left font-[inherit] transition-colors ${active ? "border-signal bg-signal/10" : v.name === changed ? "border-signal/60 border-dashed bg-transparent" : "border-rule-strong bg-transparent hover:border-bone-dim"}`}
            >
              <span className="display-i block text-[16px] text-bone">{v.name}</span>
              <span className="label mt-0.5 block normal-case tracking-[0.03em] [@media(max-height:820px)]:hidden">RT60 {v.measuredRt60Secs.toFixed(2)} s · {v.bestOn}</span>
            </button>
          );
        })}
      </div>
    </Panel>
  );
}

function Chain({ sel, onSelect }: { sel: FxStageKey | null; onSelect: (k: FxStageKey | null) => void }) {
  const fx = useStore((s) => s.params.fx);
  const order = effectiveOrder(fx);
  const isDefault = order.every((v, i) => v === DEFAULT_ORDER[i]);
  return (
    <Panel
      fig="" title="Signal chain" className="min-h-fit flex-1 shrink-0" bodyClass="flex min-h-0 flex-1 flex-col p-3"
    >
      {/* a row of its own: beside the title it is wider than this column, more so once A and B differ */}
      <div className="mb-2"><SlotBar /></div>
      <ol className="m-0 grid max-h-[560px] flex-1 auto-rows-fr list-none grid-cols-1 gap-y-1 p-0" aria-label="Effect order">
        {order.map((stage, position) => {
          const meta = FX_STAGES[stage];
          const on = stageEnabled(fx, meta.key);
          return (
            <li key={meta.key} data-sel={sel === meta.key} className="flex cursor-pointer items-center gap-2 border border-rule py-1 pl-2 pr-1 data-[sel=true]:border-signal data-[sel=true]:bg-signal/5" onClick={() => onSelect(sel === meta.key ? null : meta.key)}>
              <span className="num w-4 text-mute">{position + 1}</span>
              <div className={`min-w-0 flex-1 ${on ? "" : "opacity-60"}`}><BypassSwitch stage={meta.label} label={meta.label} size="sm" active={on} onChange={(v) => { actions.setFxStageEnabled(meta.key, v); onSelect(meta.key); }} hint={on ? `${meta.label} is processing. Click to bypass.` : `${meta.label} is bypassed. Click to engage.`} /></div>
              <button type="button" className="btn btn-ghost h-[24px] w-[24px] p-0" aria-label={`Move ${meta.label} earlier`} disabled={position === 0} onClick={() => actions.moveFxStage(position, -1)}><ArrowUp size={12} /></button>
              <button type="button" className="btn btn-ghost h-[24px] w-[24px] p-0" aria-label={`Move ${meta.label} later`} disabled={position === order.length - 1} onClick={() => actions.moveFxStage(position, 1)}><ArrowDown size={12} /></button>
            </li>
          );
        })}
      </ol>
      <div className="mt-2 flex items-center justify-between gap-3">
        <button type="button" className="btn shrink-0" disabled={isDefault} onClick={() => actions.resetFxOrder()}>Default order</button>
      </div>
    </Panel>
  );
}

const hz = (v: number) => (v >= 1000 ? `${(v / 1000).toFixed(1)} kHz` : `${v.toFixed(0)} Hz`);
const pc = (v: number) => `${Math.round(v * 100)} %`;
const dbs = (v: number) => `${v > 0 ? "+" : v < 0 ? "−" : ""}${Math.abs(v).toFixed(1)} dB`;

/** What an effect does and the settings that matter most, for the overview. */
const ABOUT: Record<FxStageKey, { does: string; set: (fx: Fx) => [string, string][] }> = {
  filters: { does: "Takes away the lows, the highs or both", set: ({ filters: f }) => [["High-pass", f.hpEnabled ? hz(f.hpHz) : "off"], ["Low-pass", f.lpEnabled ? hz(f.lpHz) : "off"]] },
  comp: { does: "Evens out loud and quiet", set: ({ comp: c }) => [["Threshold", dbs(c.thresholdDb)], ["Ratio", `${c.ratio.toFixed(1)}:1`]] },
  sat: { does: "Adds warmth with odd harmonics", set: ({ sat: s }) => [["Drive", dbs(s.driveDb)], ["Mix", pc(s.mix)]] },
  width: { does: "Narrows or widens the stereo image", set: ({ width: w }) => [["Width", pc(w.width)], ["Side", dbs(w.sideDb)]] },
  crossfeed: { does: "Brings the two sides together on headphones", set: ({ crossfeed: c }) => [["Level", dbs(c.levelDb)], ["Cut-off", hz(c.cutoffHz)]] },
  modulation: { does: "Chorus, flanger or phaser", set: ({ modulation: m }) => [["Kind", m.kind], ["Rate", `${m.rateHz.toFixed(2)} Hz`]] },
  delay: { does: "Repeats that fade behind the sound", set: ({ delay: d }) => [["Time", `${d.timeMs.toFixed(0)} ms`], ["Mix", pc(d.mix)]] },
  reverb: { does: "Puts the sound in a room", set: ({ reverb: r }) => [["Decay", `${r.decaySecs.toFixed(1)} s`], ["Mix", pc(r.mix)]] },
};

/** The shape of an effect with its present settings: x and y run from 0 to 1. */
const SHAPE: Record<FxStageKey, (x: number, fx: Fx, rate: number) => number> = {
  filters: (x, fx, rate) => (filterResponseDb(20 * 1000 ** x, rate, fx.filters) + 36) / 42,
  comp: (x, fx) => (compressorOutDb(x * 60 - 60, fx.comp) + 60) / 72,
  sat: (x, fx) => (saturationOut(x * 2 - 1, fx.sat) + 1) / 2,
  // the level of the sides at each width of the image
  width: (x, fx) => 0.1 + 0.8 * Math.exp(-(((x - 0.5) / (0.08 + 0.16 * fx.width.width)) ** 2)),
  // how much of one side reaches the other, over frequency
  crossfeed: (x, fx) => 0.9 * 10 ** (fx.crossfeed.levelDb / 20) / Math.sqrt(1 + ((20 * 1000 ** x) / fx.crossfeed.cutoffHz) ** 2),
  modulation: (x, fx) => 0.5 + 0.42 * fx.modulation.depth * Math.sin(x * 2 * Math.PI * Math.max(1, fx.modulation.rateHz * 4)),
  // two seconds of repeats
  delay: (x, fx) => { const t = (x * 2000) / fx.delay.timeMs, n = Math.floor(t); return 0.04 + 0.9 * (t - n < 0.12 ? (n === 0 ? 1 : fx.delay.mix * fx.delay.feedback ** (n - 1)) : 0); },
  // three seconds of the tail, falling 60 dB over the decay time
  reverb: (x, fx) => Math.max(0.04, 0.94 * (1 - (x * 3) / fx.reverb.decaySecs)),
};

function Shape({ k, fx, rate, lit }: { k: FxStageKey; fx: Fx; rate: number; lit: boolean }) {
  const N = 240;
  const d = Array.from({ length: N + 1 }, (_, i) => `${i ? "L" : "M"}${((i / N) * 100).toFixed(2)} ${(100 - Math.min(1, Math.max(0, SHAPE[k](i / N, fx, rate))) * 100).toFixed(2)}`).join("");
  return (
    <svg viewBox="0 0 100 100" preserveAspectRatio="none" className="block min-h-[34px] w-full flex-1 basis-0 border border-rule bg-[#0d0c0a]" aria-hidden>
      <path d="M0 50H100M25 0V100M50 0V100M75 0V100" className="stroke-rule" fill="none" vectorEffect="non-scaling-stroke" />
      <path d={d} className={lit ? "stroke-signal" : "stroke-bone-dim"} fill="none" strokeWidth={1.5} vectorEffect="non-scaling-stroke" />
    </svg>
  );
}

/** Every effect at a glance, before one is chosen. */
function Overview({ onSelect }: { onSelect: (k: FxStageKey) => void }) {
  const fx = useStore((s) => s.params.fx);
  const rate = useStore((s) => s.track?.outputRate ?? 48000);
  const on = FX_STAGES.filter((m) => stageEnabled(fx, m.key)).length;
  return (
    <Panel fig="Fig. 11" title="Effects" className="min-h-fit flex-1 shrink-0" bodyClass="flex min-h-0 flex-1 flex-col p-3" aside={<span className={`chip ${on ? "chip-on" : ""}`}>{on ? `${on} on` : "all bypassed"}</span>}>
      <div className="grid flex-1 auto-rows-fr grid-cols-4 gap-2 max-[1100px]:grid-cols-2">
        {effectiveOrder(fx).map((stage, i) => {
          const m = FX_STAGES[stage], a = ABOUT[m.key], lit = stageEnabled(fx, m.key);
          return (
            <button key={m.key} type="button" onClick={() => onSelect(m.key)} className="flex cursor-pointer flex-col gap-2 border border-rule-strong bg-transparent px-3 py-3 text-left font-[inherit] transition-colors hover:border-bone-dim">
              <span className="flex items-center gap-2"><span className="num text-[12px] text-mute">{i + 1}</span><span className="label-b min-w-0 flex-1 truncate">{m.label}</span><span aria-hidden className={`led ${lit ? "led-r" : ""}`} /><span className="sr-only">{lit ? "on" : "bypassed"}</span></span>
              <span className="text-[12.5px] leading-[1.45] text-bone-dim">{a.does}</span>
              <Shape k={m.key} fx={fx} rate={rate} lit={lit} />
              <span className={`flex flex-col gap-1 ${lit ? "" : "opacity-60"}`}>{a.set(fx).map(([k, v]) => <span key={k} className="flex justify-between gap-2"><span className="label">{k}</span><span className="num text-[12px] text-bone">{v}</span></span>)}</span>
            </button>
          );
        })}
      </div>
    </Panel>
  );
}

export default function Dsp() {
  const fx = useStore((s) => s.params.fx);
  // the filters run at the rate the engine renders at, which is what the curve must be drawn for
  const outputRate = useStore((s) => s.track?.outputRate ?? 48000);
  const set = <K extends keyof Fx>(section: K, patch: Partial<Fx[K]>) => actions.patchFx(section, patch);
  const filtersOn = fx.filters.hpEnabled || fx.filters.lpEnabled;
  const [sel, setSel] = useState<FxStageKey | null>(null);

  return (
    <div className="grid h-full min-h-0 grid-cols-[344px_minmax(0,1fr)] gap-[8px] p-[8px]">
      <div className="flex min-h-0 flex-col gap-[8px] overflow-y-auto">
        <Chain sel={sel} onSelect={setSel} />
      </div>

      <div className="flex min-h-0 flex-col gap-[8px] overflow-y-auto">
        {sel === null && <Overview onSelect={setSel} />}
        {sel === "comp" && (
        <Block fig="Fig. 11" title="Compressor" on={fx.comp.enabled} onToggle={(v) => set("comp", { enabled: v })} note="Feed-forward. Gain reduction is measured by the engine.">
          <TransferPlot
            ariaLabel="Compressor transfer curve: output level against input level"
            fn={(x) => compressorOutDb(x, fx.comp)} x0={-60} x1={0} y0={-60} y1={12} unity
            xTicks={[-60, -48, -36, -24, -12, 0].map((v) => ({ v, label: String(v) }))} yTicks={[-48, -24, 0].map((v) => ({ v, label: String(v) }))}
            marks={[{ x: fx.comp.thresholdDb, label: `${fx.comp.thresholdDb.toFixed(0)} dB` }]}
            caption={`Input dB on the bottom, output dB up the side. ${fx.comp.ratio.toFixed(1)}:1 above the threshold${fx.comp.kneeDb > 0 ? `, ${fx.comp.kneeDb.toFixed(0)} dB knee` : ", hard knee"}.`}
          />
          <div>
            <div className="label-b mb-0.5 flex justify-between"><span>Gain reduction</span><span className="label">dB</span></div>
            <GainReductionMeter source="compressor" rangeDb={18} className="h-[34px] w-full" label="Compressor gain reduction" />
          </div>
          <ParamGroup>
            <ParamKnob id="fx.comp.thresholdDb" value={fx.comp.thresholdDb} onChange={(v) => set("comp", { thresholdDb: v })} />
            <ParamKnob id="fx.comp.ratio" value={fx.comp.ratio} onChange={(v) => set("comp", { ratio: v })} />
            <ParamKnob id="fx.comp.attackMs" value={fx.comp.attackMs} onChange={(v) => set("comp", { attackMs: v })} />
            <ParamKnob id="fx.comp.releaseMs" value={fx.comp.releaseMs} onChange={(v) => set("comp", { releaseMs: v })} />
            <ParamKnob id="fx.comp.kneeDb" value={fx.comp.kneeDb} onChange={(v) => set("comp", { kneeDb: v })} />
            <ParamKnob id="fx.comp.makeupDb" value={fx.comp.makeupDb} onChange={(v) => set("comp", { makeupDb: v })} />
          </ParamGroup>
        </Block>
        )}

        {sel === "filters" && (
        <Block fig="Fig. 12" title="Filters" on={filtersOn} onToggle={(v) => set("filters", { hpEnabled: v, lpEnabled: v })} note="12 dB per octave.">
          <TransferPlot
            ariaLabel="Filter response: level against frequency"
            fn={(f) => filterResponseDb(f, outputRate, fx.filters)} x0={20} x1={20000} y0={-36} y1={6} logX
            xTicks={[100, 1000, 10000].map((v) => ({ v, label: v >= 1000 ? `${v / 1000}k` : String(v) }))} yTicks={[-30, -18, -6, 0].map((v) => ({ v, label: String(v) }))}
            caption="12 dB per octave, 3 dB down at the corner."
          />
          <BypassSwitch stage="High-pass" label="High-pass" size="sm" active={fx.filters.hpEnabled} onChange={(v) => set("filters", { hpEnabled: v })} />
          <ParamGroup>
            <ParamKnob id="fx.filters.hpHz" value={fx.filters.hpHz} onChange={(v) => set("filters", { hpHz: v })} />
          </ParamGroup>
          <BypassSwitch stage="Low-pass" label="Low-pass" size="sm" active={fx.filters.lpEnabled} onChange={(v) => set("filters", { lpEnabled: v })} />
          <ParamGroup>
            <ParamKnob id="fx.filters.lpHz" value={fx.filters.lpHz} onChange={(v) => set("filters", { lpHz: v })} />
          </ParamGroup>
        </Block>
        )}

        {sel === "sat" && (
        <Block fig="Fig. 13" title="Saturation" on={fx.sat.enabled} onToggle={(v) => set("sat", { enabled: v })} note="tanh waveshaper. Odd harmonics.">
          <TransferPlot
            ariaLabel="Saturation transfer curve: output against input"
            fn={(x) => saturationOut(x, fx.sat)} x0={-1} x1={1} y0={-1} y1={1} unity
            xTicks={[-1, -0.5, 0, 0.5, 1].map((v) => ({ v, label: String(v) }))} yTicks={[-1, 0, 1].map((v) => ({ v, label: String(v) }))}
            caption="Input on the bottom, output up the side. Louder inputs flatten."
          />
          <ParamGroup>
            <ParamKnob id="fx.sat.driveDb" value={fx.sat.driveDb} onChange={(v) => set("sat", { driveDb: v })} />
            <ParamKnob id="fx.sat.mix" value={fx.sat.mix} onChange={(v) => set("sat", { mix: v })} />
          </ParamGroup>
        </Block>
        )}

        {sel === "width" && (
        <Block fig="Fig. 14" title="Stereo width" on={fx.width.enabled} onToggle={(v) => set("width", { enabled: v })} note="Two-channel material only.">
          <ParamGroup>
            <ParamKnob id="fx.width.width" value={fx.width.width} onChange={(v) => set("width", { width: v })} />
            <ParamKnob id="fx.width.midDb" value={fx.width.midDb} onChange={(v) => set("width", { midDb: v })} />
            <ParamKnob id="fx.width.sideDb" value={fx.width.sideDb} onChange={(v) => set("width", { sideDb: v })} />
          </ParamGroup>
        </Block>
        )}

        {sel === "crossfeed" && (
        <Block fig="Fig. 15" title="Crossfeed" on={fx.crossfeed.enabled} onToggle={(v) => set("crossfeed", { enabled: v })} note="For headphones.">
          <ParamGroup>
            <ParamKnob id="fx.crossfeed.levelDb" value={fx.crossfeed.levelDb} onChange={(v) => set("crossfeed", { levelDb: v })} />
            <ParamKnob id="fx.crossfeed.cutoffHz" value={fx.crossfeed.cutoffHz} onChange={(v) => set("crossfeed", { cutoffHz: v })} />
          </ParamGroup>
        </Block>
        )}

        {sel === "modulation" && (
        <Block fig="Fig. 16" title="Modulation" on={fx.modulation.enabled} onToggle={(v) => set("modulation", { enabled: v })}>
          <Segmented<ModKindName>
            id="mod-kind" value={fx.modulation.kind} onChange={(k) => set("modulation", { kind: k })}
            options={[{ value: "chorus", label: "Chorus" }, { value: "flanger", label: "Flanger" }, { value: "phaser", label: "Phaser" }]}
          />
          <ParamGroup>
            <ParamKnob id="fx.modulation.rateHz" value={fx.modulation.rateHz} onChange={(v) => set("modulation", { rateHz: v })} />
            <ParamKnob id="fx.modulation.depth" value={fx.modulation.depth} onChange={(v) => set("modulation", { depth: v })} />
            <ParamKnob id="fx.modulation.feedback" value={fx.modulation.feedback} onChange={(v) => set("modulation", { feedback: v })} />
            <ParamKnob id="fx.modulation.mix" value={fx.modulation.mix} onChange={(v) => set("modulation", { mix: v })} />
          </ParamGroup>
        </Block>
        )}

        {sel === "delay" && (
        <Block fig="Fig. 17" title="Delay" on={fx.delay.enabled} onToggle={(v) => set("delay", { enabled: v })} note="Up to 2 s.">
          <ParamGroup>
            <ParamKnob id="fx.delay.timeMs" value={fx.delay.timeMs} onChange={(v) => set("delay", { timeMs: v })} />
            <ParamKnob id="fx.delay.feedback" value={fx.delay.feedback} onChange={(v) => set("delay", { feedback: v })} />
            <ParamKnob id="fx.delay.mix" value={fx.delay.mix} onChange={(v) => set("delay", { mix: v })} />
          </ParamGroup>
          <Switch label="Ping-pong (stereo)" on={fx.delay.pingPong} onChange={(v) => set("delay", { pingPong: v })} />
        </Block>
        )}

        {sel === "reverb" && (
        <Block fig="Fig. 18" title="Reverb" on={fx.reverb.enabled} onToggle={(v) => set("reverb", { enabled: v })} note="Early reflections and diffuse tail.">
          <ParamGroup>
            <ParamKnob id="fx.reverb.decaySecs" value={fx.reverb.decaySecs} onChange={(v) => set("reverb", { decaySecs: v })} />
            <ParamKnob id="fx.reverb.damping" value={fx.reverb.damping} onChange={(v) => set("reverb", { damping: v })} />
            <ParamKnob id="fx.reverb.predelayMs" value={fx.reverb.predelayMs} onChange={(v) => set("reverb", { predelayMs: v })} />
            <ParamKnob id="fx.reverb.early" value={fx.reverb.early} onChange={(v) => set("reverb", { early: v })} />
            <ParamKnob id="fx.reverb.mix" value={fx.reverb.mix} onChange={(v) => set("reverb", { mix: v })} />
          </ParamGroup>
        </Block>
        )}
        <Venues />
      </div>
    </div>
  );
}
