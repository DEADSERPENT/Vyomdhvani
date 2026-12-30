// The modulators of a channel: LFOs, envelopes and step patterns, each moving one setting of the strip or of an effect.

import { Plus, Trash2 } from "lucide-react";
import { useRef, useState } from "react";
import { BypassSwitch, Knob } from "../controls";
import { autoParams } from "../lib/automation";
import { CYCLES, MAX_MODULATORS, MAX_STEPS, modValue, newModulator, SHAPES, type Modulator, type ModShape } from "../lib/modulation";
import type { StudioDoc, StudioTrack } from "../lib/studio";

const pc = (v: number) => `${v < 0 ? "−" : ""}${Math.abs(Math.round(v * 100))}%`;
const ms = (v: number) => (v < 10 ? `${v.toFixed(1)} ms` : `${Math.round(v)} ms`);
const NAME: Record<string, string> = { envelope: "Envelope", steps: "Steps" };
const W = 220, H = 56;

/** Two cycles of what it gives. */
function Curve({ m, cycle }: { m: Modulator; cycle: number }) {
  const y = (v: number) => (m.shape === "envelope" ? H - 5 - v * (H - 10) : H / 2 - v * (H / 2 - 5));
  let d = "";
  for (let x = 0; x <= W; x++) d += `${x ? "L" : "M"}${x} ${y(modValue(m, (x / W) * 2, cycle) * Math.sign(m.amount || 1)).toFixed(1)}`;
  return (
    <svg className="mod-curve" width={W} height={H} viewBox={`0 0 ${W} ${H}`} aria-hidden>
      <path d={`M0 ${y(0)}H${W}M${W / 2} 0V${H}`} className="mod-axis" /><path d={d} className="mod-line" />
    </svg>
  );
}

function Steps({ m, set }: { m: Modulator; set: (m: Modulator, now?: boolean) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const put = (i: number, v: number) => set({ ...m, steps: m.steps.map((s, k) => (k === i ? Math.round(Math.max(-1, Math.min(1, v)) * 100) / 100 : s)) });
  const draw = (e: React.PointerEvent) => {
    const r = box.current!.getBoundingClientRect(), n = m.steps.length;
    const v = 1 - (2 * (e.clientY - r.top)) / r.height;
    put(Math.max(0, Math.min(n - 1, Math.floor(((e.clientX - r.left) / r.width) * n))), Math.abs(v) < 0.06 ? 0 : v);
  };
  return (
    <div className="mod-steps-wrap">
      <div ref={box} className="mod-steps" onPointerDown={(e) => { e.currentTarget.setPointerCapture(e.pointerId); draw(e); }} onPointerMove={(e) => { if (e.buttons & 1) draw(e); }}>
        {m.steps.map((v, i) => (
          <div
            key={i} role="slider" tabIndex={0} aria-label={`Step ${i + 1}`} aria-orientation="vertical" aria-valuemin={-100} aria-valuemax={100} aria-valuenow={Math.round(v * 100)}
            onKeyDown={(e) => { const by = e.key === "ArrowUp" ? 0.05 : e.key === "ArrowDown" ? -0.05 : 0; if (by) { e.preventDefault(); put(i, v + by); } }}
          ><i style={{ top: `${50 - Math.max(0, v) * 50}%`, height: `${Math.max(1.5, Math.abs(v) * 50)}%` }} /></div>
        ))}
      </div>
      <label className="cs-key"><span>Steps</span>
        <select className="field !w-[54px]" aria-label="Number of steps" value={m.steps.length} onChange={(e) => { const n = Number(e.target.value); set({ ...m, steps: Array.from({ length: n }, (_, i) => m.steps[i % m.steps.length]) }, true); }}>
          {[...new Set([3, 4, 5, 6, 7, 8, 12, 16, 24, MAX_STEPS, m.steps.length])].sort((a, b) => a - b).map((n) => <option key={n}>{n}</option>)}
        </select>
      </label>
    </div>
  );
}

export function Mods({ doc, t, mods, bpm, onChange }: { doc: StudioDoc; t: StudioTrack; mods: Modulator[]; bpm: number; onChange: (edit: (now: Modulator[]) => Modulator[], now?: boolean) => void }) {
  const [picked, setPicked] = useState<string | null>(null);
  const m = mods.find((x) => x.id === picked) ?? mods[0];
  const params = autoParams(doc, t).filter((p) => p.group !== "Channel" && p.group !== "Sends");
  const groups = [...new Set(params.map((p) => p.group))];
  const put = (n: Modulator, now = false) => onChange((all) => all.map((o) => (o.id === n.id ? n : o)), now);
  // a new one takes a setting that is heard, so it does something at once
  const add = (shape: ModShape) => { const n = newModulator(shape, (params.find((p) => p.name.startsWith("rack.") && !p.off) ?? params[0]).name); onChange((all) => [...all, n], true); setPicked(n.id); };
  const aim = m && params.find((p) => p.name === m.target);
  const cycle = m ? (m.sync ? (m.beats * 60_000) / bpm : 1000 / m.hz) : 0;
  const knob = (label: string, value: number, min: number, max: number, start: number, format: (v: number) => string, to: (v: number) => Partial<Modulator>, more: { log?: boolean; bipolar?: boolean; step?: number; hint?: string } = {}) =>
    <Knob label={label} value={value} min={min} max={max} step={more.step ?? 0.01} taper={more.log ? "log" : "linear"} bipolar={more.bipolar} defaultValue={start} size={38} format={format} hint={more.hint} onChange={(v) => put({ ...m, ...to(v) })} />;
  return (
    <section className="cs-sec fx-rack" aria-label="Modulation">
      <header className="cs-head">
        <span className="label-b text-[10.5px]">Modulation</span>
        {(["sine", "envelope", "steps"] as const).map((s) => <button key={s} type="button" className="btn btn-sm" disabled={mods.length >= MAX_MODULATORS} aria-label={`Add ${s === "sine" ? "LFO" : s === "steps" ? "step pattern" : "envelope"}`} onClick={() => add(s)}><Plus size={12} aria-hidden /> {NAME[s] ?? "LFO"}</button>)}
      </header>
      {mods.length > 0 && (
        <div className="fx-chain mod-chain">
          {mods.map((x) => {
            const to = params.find((p) => p.name === x.target)?.full ?? "Nothing";
            return (
              <div key={x.id} className="fx-chip" data-on={x.enabled} data-picked={x === m}>
                <button type="button" role="switch" aria-checked={x.enabled} aria-label={`${NAME[x.shape] ?? "LFO"} on ${to}`} className="fx-lamp" onClick={() => put({ ...x, enabled: !x.enabled }, true)}><span className={`led ${x.enabled ? "led-r" : ""}`} /></button>
                <button type="button" className="fx-name" aria-pressed={x === m} onClick={() => setPicked(x.id)}>{NAME[x.shape] ?? "LFO"} → {to}</button>
              </div>
            );
          })}
        </div>
      )}
      {m && (
        <div className="fx-body" data-off={!m.enabled} role="group" aria-label="Modulator settings">
          <div className="fx-bar">
            <label className="cs-key"><span>Moves</span>
              <select className="field mod-target" aria-label="What it moves" value={aim ? m.target : ""} onChange={(e) => put({ ...m, target: e.target.value }, true)}>
                {!aim && <option value="" disabled>Choose a setting</option>}
                {groups.map((g) => { const of = params.filter((p) => p.group === g); return <optgroup key={g} label={of.every((p) => p.off) ? `${g} (off)` : g}>{of.map((p) => <option key={p.name} value={p.name}>{p.full}</option>)}</optgroup>; })}
              </select>
            </label>
            <div className="mod-shapes" role="group" aria-label="Shape">{SHAPES.map((s) => <button key={s.id} type="button" className="tl-ms cs-cut" aria-pressed={m.shape === s.id} data-on={m.shape === s.id} onClick={() => put({ ...m, shape: s.id }, true)}>{s.name}</button>)}</div>
            <span className="flex-1" />
            <button type="button" className="tl-x !opacity-100" aria-label="Remove the modulator" title="Remove the modulator" onClick={() => onChange((all) => all.filter((o) => o.id !== m.id), true)}><Trash2 size={12} /></button>
            <BypassSwitch stage="Modulator" active={m.enabled} label={m.enabled ? "On" : "Off"} onChange={(enabled) => put({ ...m, enabled }, true)} size="sm" />
          </div>
          <div className="fx-set">
            {m.shape === "steps" ? <Steps m={m} set={put} /> : <Curve m={m} cycle={cycle} />}
            <div className="cs-knobs">
              {knob("Amount", m.amount, -1, 1, 0.25, pc, (amount) => ({ amount }), { bipolar: true, hint: "How far it moves the setting, as a share of its whole travel. Below zero it goes the other way." })}
              <div className="fx-pick mod-rate">
                <div role="group" aria-label="Speed from"><button type="button" className="tl-ms cs-cut" aria-pressed={m.sync} data-on={m.sync} onClick={() => put({ ...m, sync: true }, true)}>Tempo</button><button type="button" className="tl-ms cs-cut" aria-pressed={!m.sync} data-on={!m.sync} onClick={() => put({ ...m, sync: false }, true)}>Free</button></div>
                {m.sync && <select className="field fx-pre" aria-label="Length of a cycle" value={CYCLES.findIndex((c) => Math.abs(c[1] - m.beats) < 1e-3)} onChange={(e) => put({ ...m, beats: CYCLES[Number(e.target.value)][1] }, true)}>{CYCLES.map(([n], i) => <option key={n} value={i}>{n}</option>)}</select>}
              </div>
              {!m.sync && knob("Rate", m.hz, 0.01, 40, 1, (v) => `${v.toFixed(v < 10 ? 2 : 1)} Hz`, (hz) => ({ hz }), { log: true })}
              {knob("Phase", m.phase, 0, 1, 0, (v) => `${Math.round(v * 360)}°`, (phase) => ({ phase }), { hint: "Where in the cycle it starts." })}
              {m.shape === "steps" && knob("Glide", m.glide, 0, 1, 0, pc, (glide) => ({ glide }), { hint: "How much of a step goes into reaching the next." })}
              {m.shape === "envelope" && <>
                {knob("Attack", m.attackMs, 0, 2000, 10, ms, (attackMs) => ({ attackMs }), { step: 1 })}
                {knob("Decay", m.decayMs, 0, 5000, 200, ms, (decayMs) => ({ decayMs }), { step: 1 })}
                {knob("Sustain", m.sustain, 0, 1, 0.5, pc, (sustain) => ({ sustain }))}
                {knob("Release", m.releaseMs, 0, 5000, 300, ms, (releaseMs) => ({ releaseMs }), { step: 1 })}
                {knob("Hold", m.hold, 0, 1, 0.5, pc, (hold) => ({ hold }), { hint: "The share of the cycle after which it lets go." })}
              </>}
            </div>
          </div>
        </div>
      )}
    </section>
  );
}
