import { ArrowDown, ArrowUp } from "lucide-react";
import type { ReactNode } from "react";
import { TransferPlot } from "../components/TransferPlot";
import { compressorOutDb, filterResponseDb, saturationOut } from "../lib/dspCurves";
import { DEFAULT_ORDER, effectiveOrder, FX_STAGES, stageEnabled } from "../lib/fxChain";
import { HelpLink, Panel, Segmented, Slider, Switch } from "../components/ui";
import { matchingVenue } from "../lib/venues";
import { actions, useStore } from "../lib/store";
import type { Fx, ModKindName } from "../services/types";

const pct = (v: number) => `${(v * 100).toFixed(0)} %`;
const db = (v: number) => `${v >= 0 ? "+" : ""}${v.toFixed(1)} dB`;
const ms = (v: number) => `${v.toFixed(v < 10 ? 1 : 0)} ms`;
const hz = (v: number) => (v >= 1000 ? `${(v / 1000).toFixed(2)} kHz` : `${v.toFixed(0)} Hz`);

function Block({ fig, title, on, onToggle, children, note }: { fig: string; title: string; on: boolean; onToggle: (v: boolean) => void; children: ReactNode; note?: string }) {
  return (
    <Panel fig={fig} title={title} className="shrink-0" bodyClass="flex flex-col gap-3 p-4" aside={<span className={`chip ${on ? "chip-on" : ""}`}>{on ? "on" : "off"}</span>}>
      <Switch label={`${title} enabled`} on={on} onChange={onToggle} />
      <div className={on ? "flex flex-col gap-3" : "pointer-events-none flex flex-col gap-3 opacity-45"} aria-disabled={!on}>{children}</div>
      {note && <p className="label m-0 leading-5 normal-case tracking-[0.03em]">{note}</p>}
    </Panel>
  );
}

function Venues() {
  const params = useStore((s) => s.params);
  const venues = useStore((s) => s.venues);
  const current = matchingVenue(venues, params);
  return (
    <Panel
      fig="Fig. 10" title="Venues" className="shrink-0" bodyClass="p-3"
      aside={<span className="label hidden xl:inline">Room character · RT60 measured</span>}
    >
      <div className="grid grid-cols-3 gap-2 xl:grid-cols-5">
        {venues.map((v) => {
          const active = current?.name === v.name;
          return (
            <button
              key={v.name} type="button" aria-pressed={active} title={v.description} onClick={() => actions.applyVenue(v)}
              className={`cursor-pointer border px-3 py-2 text-left font-[inherit] transition-colors ${active ? "border-signal bg-signal/10" : "border-rule-strong bg-transparent hover:border-bone-dim"}`}
            >
              <span className="display-i block text-[16px] text-bone">{v.name}</span>
              <span className="label mt-0.5 block normal-case tracking-[0.03em]">RT60 {v.measuredRt60Secs.toFixed(2)} s · {v.bestOn}</span>
            </button>
          );
        })}
      </div>
      <div className="mt-3 flex items-center justify-between gap-3">
        <p className="label m-0 normal-case tracking-[0.03em]">Sets reverb, EQ, width and dynamics. <HelpLink topic="dsp" /></p>
        <button type="button" className="btn shrink-0" onClick={() => actions.resetFx()}>All effects off</button>
      </div>
    </Panel>
  );
}

function Chain() {
  const fx = useStore((s) => s.params.fx);
  const order = effectiveOrder(fx);
  const isDefault = order.every((v, i) => v === DEFAULT_ORDER[i]);
  return (
    <Panel
      fig="" title="Signal chain" className="shrink-0" bodyClass="p-3"
      aside={<span className="label hidden xl:inline">Equaliser first · spatial stage, gain and limiter after</span>}
    >
      <ol className="m-0 grid list-none grid-cols-2 gap-x-6 gap-y-1 p-0 xl:grid-cols-4" aria-label="Effect order">
        {order.map((stage, position) => {
          const meta = FX_STAGES[stage];
          const on = stageEnabled(fx, meta.key);
          return (
            <li key={meta.key} className="flex items-center gap-2 border border-rule py-1 pl-2 pr-1">
              <span className="num w-4 text-mute">{position + 1}</span>
              <div className={`min-w-0 flex-1 ${on ? "" : "opacity-60"}`}><Switch label={meta.label} on={on} onChange={(v) => actions.setFxStageEnabled(meta.key, v)} hint={on ? "Click to bypass" : "Bypassed: click to engage"} /></div>
              <button type="button" className="btn btn-ghost h-[24px] w-[24px] p-0" aria-label={`Move ${meta.label} earlier`} disabled={position === 0} onClick={() => actions.moveFxStage(position, -1)}><ArrowUp size={12} /></button>
              <button type="button" className="btn btn-ghost h-[24px] w-[24px] p-0" aria-label={`Move ${meta.label} later`} disabled={position === order.length - 1} onClick={() => actions.moveFxStage(position, 1)}><ArrowDown size={12} /></button>
            </li>
          );
        })}
      </ol>
      <div className="mt-2 flex items-center justify-between gap-3">
        <p className="label m-0 normal-case tracking-[0.03em]">Order changes the sound. A switch off keeps the settings. <HelpLink topic="dsp" /></p>
        <button type="button" className="btn shrink-0" disabled={isDefault} onClick={() => actions.resetFxOrder()}>Default order</button>
      </div>
    </Panel>
  );
}

export default function Dsp() {
  const fx = useStore((s) => s.params.fx);
  const set = <K extends keyof Fx>(section: K, patch: Partial<Fx[K]>) => actions.patchFx(section, patch);
  const filtersOn = fx.filters.hpEnabled || fx.filters.lpEnabled;

  return (
    <div className="flex h-full flex-col gap-2.5 overflow-y-auto p-3">
      <Chain />
      <Venues />

      <div className="grid shrink-0 grid-cols-3 gap-2.5">
        <Block fig="Fig. 11" title="Compressor" on={fx.comp.enabled} onToggle={(v) => set("comp", { enabled: v })} note="Feed-forward. No added latency.">
          <TransferPlot
            ariaLabel="Compressor transfer curve: output level against input level"
            fn={(x) => compressorOutDb(x, fx.comp)} x0={-60} x1={0} y0={-60} y1={12} unity
            xTicks={[-60, -48, -36, -24, -12, 0].map((v) => ({ v, label: String(v) }))} yTicks={[-48, -24, 0].map((v) => ({ v, label: String(v) }))}
            marks={[{ x: fx.comp.thresholdDb, label: `${fx.comp.thresholdDb.toFixed(0)} dB` }]}
            caption={`Input dB on the bottom, output dB up the side. ${fx.comp.ratio.toFixed(1)}:1 above the threshold${fx.comp.kneeDb > 0 ? `, ${fx.comp.kneeDb.toFixed(0)} dB knee` : ", hard knee"}.`}
          />
          <Slider label="Threshold" value={fx.comp.thresholdDb} min={-60} max={0} step={0.5} defaultValue={-18} format={db} onChange={(v) => set("comp", { thresholdDb: v })} />
          <Slider label="Ratio" value={fx.comp.ratio} min={1} max={20} step={0.1} defaultValue={3} format={(v) => `${v.toFixed(1)} : 1`} onChange={(v) => set("comp", { ratio: v })} />
          <Slider label="Attack" value={fx.comp.attackMs} min={0.1} max={200} step={0.1} defaultValue={10} format={ms} onChange={(v) => set("comp", { attackMs: v })} />
          <Slider label="Release" value={fx.comp.releaseMs} min={5} max={2000} step={1} defaultValue={120} format={ms} onChange={(v) => set("comp", { releaseMs: v })} />
          <Slider label="Knee" value={fx.comp.kneeDb} min={0} max={24} step={0.5} defaultValue={6} format={(v) => `${v.toFixed(1)} dB`} onChange={(v) => set("comp", { kneeDb: v })} />
          <Slider label="Make-up gain" value={fx.comp.makeupDb} min={0} max={24} step={0.1} defaultValue={0} format={db} onChange={(v) => set("comp", { makeupDb: v })} />
        </Block>

        <Block fig="Fig. 12" title="Filters" on={filtersOn} onToggle={(v) => set("filters", { hpEnabled: v, lpEnabled: v })} note="12 dB per octave.">
          <TransferPlot
            ariaLabel="Filter response: level against frequency"
            fn={(f) => filterResponseDb(f, 48000, fx.filters)} x0={20} x1={20000} y0={-36} y1={6} logX
            xTicks={[100, 1000, 10000].map((v) => ({ v, label: v >= 1000 ? `${v / 1000}k` : String(v) }))} yTicks={[-30, -18, -6, 0].map((v) => ({ v, label: String(v) }))}
            caption="12 dB per octave, 3 dB down at the corner."
          />
          <Switch label="High-pass" on={fx.filters.hpEnabled} onChange={(v) => set("filters", { hpEnabled: v })} />
          <Slider label="High-pass frequency" value={fx.filters.hpHz} min={20} max={2000} step={1} defaultValue={80} format={hz} onChange={(v) => set("filters", { hpHz: v })} />
          <Switch label="Low-pass" on={fx.filters.lpEnabled} onChange={(v) => set("filters", { lpEnabled: v })} />
          <Slider label="Low-pass frequency" value={fx.filters.lpHz} min={1000} max={20000} step={10} defaultValue={16000} format={hz} onChange={(v) => set("filters", { lpHz: v })} />
        </Block>

        <Block fig="Fig. 13" title="Saturation" on={fx.sat.enabled} onToggle={(v) => set("sat", { enabled: v })} note="tanh waveshaper. Odd harmonics.">
          <TransferPlot
            ariaLabel="Saturation transfer curve: output against input"
            fn={(x) => saturationOut(x, fx.sat)} x0={-1} x1={1} y0={-1} y1={1} unity
            xTicks={[-1, -0.5, 0, 0.5, 1].map((v) => ({ v, label: String(v) }))} yTicks={[-1, 0, 1].map((v) => ({ v, label: String(v) }))}
            caption="Input on the bottom, output up the side. Louder inputs flatten."
          />
          <Slider label="Drive" value={fx.sat.driveDb} min={0} max={36} step={0.5} defaultValue={6} format={(v) => `${v.toFixed(1)} dB`} onChange={(v) => set("sat", { driveDb: v })} />
          <Slider label="Mix" value={fx.sat.mix} min={0} max={1} step={0.01} defaultValue={1} format={pct} onChange={(v) => set("sat", { mix: v })} />
        </Block>

        <Block fig="Fig. 14" title="Stereo width" on={fx.width.enabled} onToggle={(v) => set("width", { enabled: v })} note="Two-channel material only.">
          <Slider label="Width" value={fx.width.width} min={0} max={2} step={0.01} defaultValue={1} format={(v) => `${(v * 100).toFixed(0)} %`} onChange={(v) => set("width", { width: v })} hint="0 % is mono, 100 % unchanged, 200 % twice as wide" />
          <Slider label="Mid level" value={fx.width.midDb} min={-24} max={12} step={0.1} defaultValue={0} format={db} onChange={(v) => set("width", { midDb: v })} />
          <Slider label="Side level" value={fx.width.sideDb} min={-24} max={12} step={0.1} defaultValue={0} format={db} onChange={(v) => set("width", { sideDb: v })} />
        </Block>

        <Block fig="Fig. 15" title="Crossfeed" on={fx.crossfeed.enabled} onToggle={(v) => set("crossfeed", { enabled: v })} note="For headphones.">
          <Slider label="Level" value={fx.crossfeed.levelDb} min={-20} max={0} step={0.5} defaultValue={-6} format={(v) => `${v.toFixed(1)} dB`} onChange={(v) => set("crossfeed", { levelDb: v })} />
          <Slider label="Cutoff" value={fx.crossfeed.cutoffHz} min={200} max={2000} step={10} defaultValue={700} format={hz} onChange={(v) => set("crossfeed", { cutoffHz: v })} />
        </Block>

        <Block fig="Fig. 16" title="Modulation" on={fx.modulation.enabled} onToggle={(v) => set("modulation", { enabled: v })}>
          <Segmented<ModKindName>
            id="mod-kind" value={fx.modulation.kind} onChange={(k) => set("modulation", { kind: k })}
            options={[{ value: "chorus", label: "Chorus" }, { value: "flanger", label: "Flanger" }, { value: "phaser", label: "Phaser" }]}
          />
          <Slider label="Rate" value={fx.modulation.rateHz} min={0.05} max={10} step={0.05} defaultValue={0.8} format={(v) => `${v.toFixed(2)} Hz`} onChange={(v) => set("modulation", { rateHz: v })} />
          <Slider label="Depth" value={fx.modulation.depth} min={0} max={1} step={0.01} defaultValue={0.5} format={pct} onChange={(v) => set("modulation", { depth: v })} />
          <Slider label="Feedback" value={fx.modulation.feedback} min={-0.9} max={0.9} step={0.01} defaultValue={0.2} format={(v) => v.toFixed(2)} onChange={(v) => set("modulation", { feedback: v })} hint="Flanger and phaser only" />
          <Slider label="Mix" value={fx.modulation.mix} min={0} max={1} step={0.01} defaultValue={0.5} format={pct} onChange={(v) => set("modulation", { mix: v })} />
        </Block>

        <Block fig="Fig. 17" title="Delay" on={fx.delay.enabled} onToggle={(v) => set("delay", { enabled: v })} note="Up to 2 s.">
          <Slider label="Time" value={fx.delay.timeMs} min={1} max={2000} step={1} defaultValue={350} format={(v) => `${v.toFixed(0)} ms`} onChange={(v) => set("delay", { timeMs: v })} />
          <Slider label="Feedback" value={fx.delay.feedback} min={0} max={0.95} step={0.01} defaultValue={0.35} format={pct} onChange={(v) => set("delay", { feedback: v })} />
          <Slider label="Mix" value={fx.delay.mix} min={0} max={1} step={0.01} defaultValue={0.25} format={pct} onChange={(v) => set("delay", { mix: v })} />
          <Switch label="Ping-pong (stereo)" on={fx.delay.pingPong} onChange={(v) => set("delay", { pingPong: v })} />
        </Block>

        <Block fig="Fig. 18" title="Reverb" on={fx.reverb.enabled} onToggle={(v) => set("reverb", { enabled: v })} note="Early reflections and diffuse tail.">
          <Slider label="Decay (RT60)" value={fx.reverb.decaySecs} min={0.1} max={12} step={0.05} defaultValue={1.8} format={(v) => `${v.toFixed(2)} s`} onChange={(v) => set("reverb", { decaySecs: v })} />
          <Slider label="Damping" value={fx.reverb.damping} min={0} max={1} step={0.01} defaultValue={0.5} format={pct} onChange={(v) => set("reverb", { damping: v })} />
          <Slider label="Pre-delay" value={fx.reverb.predelayMs} min={0} max={190} step={1} defaultValue={20} format={(v) => `${v.toFixed(0)} ms`} onChange={(v) => set("reverb", { predelayMs: v })} />
          <Slider label="Early reflections" value={fx.reverb.early} min={0} max={1} step={0.01} defaultValue={0.5} format={pct} onChange={(v) => set("reverb", { early: v })} />
          <Slider label="Mix" value={fx.reverb.mix} min={0} max={1} step={0.01} defaultValue={0.2} format={pct} onChange={(v) => set("reverb", { mix: v })} />
        </Block>
      </div>
    </div>
  );
}
