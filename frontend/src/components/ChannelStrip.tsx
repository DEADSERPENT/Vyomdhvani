import { GripVertical, MonitorUp, X } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { useFloating } from "../hooks/useFloating";
import { useWin } from "../hooks/useWin";
import { fxOnSecond } from "../lib/secondScreen";
import { createPortal } from "react-dom";
import { BypassSwitch, Knob } from "../controls";
import { actions, useStore } from "../lib/store";
import { bridge } from "../services/audioBridge";
import { Mods } from "./Mods";
import { AutoKnob } from "./AutoKnob";
import { KeyPick, Rack } from "./Rack";
import { StripPresets } from "./StripPresets";
import { cleanStrip, defaultStrip, keySources, switchSection, type StripBand, type StudioStrip, type StudioTrack } from "../lib/studio";

const db = (v: number) => `${v > 0 ? "+" : v < 0 ? "−" : ""}${Math.abs(v).toFixed(1)} dB`;
const ms = (v: number) => (v < 10 ? `${v.toFixed(1)} ms` : `${Math.round(v)} ms`);
const hz = (v: number) => (v < 1000 ? `${Math.round(v)} Hz` : `${(v / 1000).toFixed(v < 10_000 ? 2 : 1)} kHz`);
const side = (v: number) => (Math.abs(v) < 0.005 ? "C" : v < 0 ? `L${Math.round(-v * 100)}` : `R${Math.round(v * 100)}`);
const BAND_NAMES = ["Low", "Low mid", "High mid", "High"];

const pc = (v: number) => `${Math.round(v * 100)}%`;
/** Note lengths for the delay, in quarter notes. */
const NOTES: [string, string, number][] = [["1/2", "Half note", 2], ["1/4", "Quarter note", 1], ["1/8D", "Dotted eighth", 0.75], ["1/8", "Eighth note", 0.5], ["1/16", "Sixteenth note", 0.25]];

type Register = (id: string, el: HTMLElement | null) => void;

function Section({ title, on, onToggle, meter, tool, children }: { title: string; on?: boolean; onToggle?: (on: boolean) => void; meter?: ReactNode; tool?: ReactNode; children: ReactNode }) {
  return (
    <section className="cs-sec" aria-label={title} data-off={on === false}>
      <header className="cs-head">
        <span className="label-b text-[10.5px]">{title}</span>
        {meter}
        {tool}
        {onToggle && <BypassSwitch stage={title} active={!!on} label={on ? "On" : "Off"} onChange={onToggle} size="sm" />}
      </header>
      <div className="cs-knobs">{children}</div>
    </section>
  );
}

/** The channel strip of a track, bus or the master, in the order the signal takes: input, gate, EQ, compressor, effects, delay, reverb, limiter, balance. */
/** Over a mixer it is a panel that can be moved; `embedded` it fills a view of its own. */
export function ChannelStrip({ t, register, onClose, embedded = false }: { t: StudioTrack; register: Register; onClose?: () => void; embedded?: boolean }) {
  const win = useWin();
  const ref = useRef<HTMLDivElement>(null);
  const float = useFloating(ref, "strip");
  const saved = t.strip ?? defaultStrip();
  // follows the hand at once; the session gets the strip when the hand rests, so a drag is one edit in the history
  const [local, setLocal] = useState<StudioStrip | null>(null);
  // the strip as last set here, until the session has all of it: the next change builds on this, never on an older reply
  const latest = useRef<StudioStrip | null>(null);
  const timer = useRef(0);
  const s = local ?? saved;

  const flush = useRef(() => Promise.resolve());
  flush.current = () => {
    window.clearTimeout(timer.current);
    timer.current = 0;
    const strip = latest.current;
    if (!strip) return Promise.resolve();
    return actions.studioOp({ op: "setStrip", id: t.id, strip: cleanStrip(strip) }).then(() => {
      if (latest.current === strip) { latest.current = null; setLocal(null); }
    });
  };
  const change = (edit: (now: StudioStrip) => StudioStrip, now = false) => {
    latest.current = edit(latest.current ?? saved);
    setLocal(latest.current);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => void flush.current(), now ? 0 : 200);
  };
  // a change still waiting when the panel closes is kept
  useEffect(() => () => { if (timer.current) void flush.current(); }, []);

  useEffect(() => {
    if (!onClose) return;
    ref.current?.focus();
    const key = (e: KeyboardEvent) => { if (e.key === "Escape" && !e.defaultPrevented) onClose(); };
    win.addEventListener("keydown", key);
    return () => win.removeEventListener("keydown", key);
  }, [onClose, win]);

  const load = async (insert: string) => {
    const path = await bridge.pickAudioFile();
    if (!path) return;
    // the effect has to be in the session before a file can go into it
    await flush.current();
    await actions.studioLoadInto(t.id, insert, path);
  };

  const part = <K extends "gate" | "eq" | "comp" | "delay" | "reverb" | "limiter">(k: K, v: Partial<StudioStrip[K]>, now = false) => change((x) => ({ ...x, [k]: { ...x[k], ...v } }), now);
  const band = (i: number, v: Partial<StripBand>) => change((x) => ({ ...x, eq: { ...x.eq, bands: x.eq.bands.map((b, k) => (k === i ? { ...b, ...v } : b)) } }));
  const d = defaultStrip();
  const bpm = useStore((x) => x.studio?.tempo[0]?.bpm) ?? 120;
  const doc = useStore((x) => x.studio);
  const sources = doc ? keySources(doc, t.id) : [];
  const size = 38;
  const wet = t.kind === "bus";

  const panel = (
    <div ref={ref} className={embedded ? "cs-panel cs-embedded" : "cs-panel"} role={embedded ? "region" : "dialog"} aria-label={`Channel strip of ${t.name}`} tabIndex={-1} style={{ ["--track" as string]: t.colour ?? "#ff5a36" }}>
      <div className="cs-title" data-move={!embedded} {...(embedded ? {} : float.title)}>
        {!embedded && <button type="button" data-grip className="cs-grip" aria-label="Move the channel strip" title="Drag the title to move. Arrow keys move it too; double-click puts it back" onKeyDown={float.onGripKey}><GripVertical size={13} aria-hidden /></button>}
        <span className="cs-dot" aria-hidden />
        <span className="min-w-0 flex-1 truncate">{t.name} · Channel strip</span>
        <StripPresets strip={s} onChange={(edit) => change(edit, true)} />
        <button type="button" className="btn btn-sm" onClick={() => change(defaultStrip, true)}>Reset strip</button>
        {!embedded && <button type="button" className="btn btn-sm" title="Show these effects on the second screen" onClick={() => { const id = t.id; void flush.current().then(() => fxOnSecond(id)); onClose?.(); }}><MonitorUp size={12} aria-hidden /> Second screen</button>}
        {!embedded && <button type="button" className="tl-x !opacity-100" aria-label="Close the channel strip" title="Close (Esc)" onClick={onClose}><X size={13} /></button>}
      </div>
      <div className="cs-rows">
        <div className="cs-row">
          <Section title="Input">
            <AutoKnob track={t.id} param="fx.input" label="Gain" value={s.inputGainDb} min={-60} max={24} step={0.1} defaultValue={0} size={size} format={db} hint="Level into the strip: what the gate, compressor and limiter see." onChange={(v) => change((x) => ({ ...x, inputGainDb: v }))} />
            <AutoKnob track={t.id} param="fx.balance" label="Balance" value={s.balance} min={-1} max={1} step={0.01} defaultValue={0} bipolar size={size} format={side} hint="Turns down the side it moves away from." onChange={(v) => change((x) => ({ ...x, balance: v }))} />
          </Section>
          <Section title="Gate" on={s.gate.enabled} onToggle={(v) => part("gate", { enabled: v }, true)} meter={<span className="num cs-gr" ref={(el) => register(`${t.id}:gate`, el)} />} tool={<KeyPick of="Gate" value={s.gate.key} sources={sources} onPick={(key) => part("gate", { key }, true)} />}>
            <AutoKnob track={t.id} param="fx.gate.threshold" label="Threshold" value={s.gate.thresholdDb} min={-90} max={0} step={0.5} defaultValue={d.gate.thresholdDb} size={size} format={db} hint="The gate opens when the signal reaches this level." onChange={(v) => part("gate", { thresholdDb: v })} />
            <AutoKnob track={t.id} param="fx.gate.range" label="Range" value={s.gate.rangeDb} min={-90} max={0} step={0.5} defaultValue={d.gate.rangeDb} size={size} format={db} hint="How far a closed gate turns the signal down." onChange={(v) => part("gate", { rangeDb: v })} />
            <AutoKnob track={t.id} param="fx.gate.attack" label="Attack" value={s.gate.attackMs} min={0.05} max={100} step={0.05} taper="log" defaultValue={d.gate.attackMs} size={size} format={ms} onChange={(v) => part("gate", { attackMs: v })} />
            <AutoKnob track={t.id} param="fx.gate.hold" label="Hold" value={s.gate.holdMs} min={0} max={2000} step={1} defaultValue={d.gate.holdMs} size={size} format={ms} hint="How long the gate stays open after the signal falls." onChange={(v) => part("gate", { holdMs: v })} />
            <AutoKnob track={t.id} param="fx.gate.release" label="Release" value={s.gate.releaseMs} min={5} max={4000} step={1} taper="log" defaultValue={d.gate.releaseMs} size={size} format={ms} onChange={(v) => part("gate", { releaseMs: v })} />
          </Section>
          <Section title="Compressor" on={s.comp.enabled} onToggle={(v) => part("comp", { enabled: v }, true)} meter={<span className="num cs-gr" ref={(el) => register(`${t.id}:gr`, el)} />} tool={<KeyPick of="Compressor" value={s.comp.key} sources={sources} onPick={(key) => part("comp", { key }, true)} />}>
            <AutoKnob track={t.id} param="fx.comp.threshold" label="Threshold" value={s.comp.thresholdDb} min={-60} max={0} step={0.5} defaultValue={d.comp.thresholdDb} size={size} format={db} onChange={(v) => part("comp", { thresholdDb: v })} />
            <AutoKnob track={t.id} param="fx.comp.ratio" label="Ratio" value={s.comp.ratio} min={1} max={20} step={0.1} taper="log" defaultValue={d.comp.ratio} size={size} format={(v) => `${v.toFixed(1)} : 1`} onChange={(v) => part("comp", { ratio: v })} />
            <AutoKnob track={t.id} param="fx.comp.attack" label="Attack" value={s.comp.attackMs} min={0.1} max={200} step={0.1} taper="log" defaultValue={d.comp.attackMs} size={size} format={ms} onChange={(v) => part("comp", { attackMs: v })} />
            <AutoKnob track={t.id} param="fx.comp.release" label="Release" value={s.comp.releaseMs} min={5} max={4000} step={1} taper="log" defaultValue={d.comp.releaseMs} size={size} format={ms} onChange={(v) => part("comp", { releaseMs: v })} />
            <AutoKnob track={t.id} param="fx.comp.knee" label="Knee" value={s.comp.kneeDb} min={0} max={24} step={0.5} defaultValue={d.comp.kneeDb} size={size} format={db} onChange={(v) => part("comp", { kneeDb: v })} />
            <AutoKnob track={t.id} param="fx.comp.makeup" label="Makeup" value={s.comp.makeupDb} min={-24} max={24} step={0.1} defaultValue={0} bipolar size={size} format={db} onChange={(v) => part("comp", { makeupDb: v })} />
            <AutoKnob track={t.id} param="fx.comp.mix" label="Mix" value={s.comp.mix} min={0} max={1} step={0.01} defaultValue={1} size={size} format={pc} hint="Below 100% the untouched signal is blended back in: parallel compression." onChange={(v) => part("comp", { mix: v })} />
          </Section>
        </div>
        <div className="cs-row">
          <Section title="EQ" on={s.eq.enabled} onToggle={(v) => part("eq", { enabled: v }, true)}>
            <div className="cs-band">
              <button type="button" className="tl-ms cs-cut" aria-pressed={s.eq.lowCut} data-on={s.eq.lowCut} title="Remove everything below the frequency, 12 dB per octave" onClick={() => part("eq", { lowCut: !s.eq.lowCut }, true)}>Low cut</button>
              <AutoKnob track={t.id} param="fx.eq.lowCut" label="Low cut" value={s.eq.lowCutHz} min={20} max={1000} step={1} taper="log" defaultValue={d.eq.lowCutHz} size={size} format={hz} disabled={!s.eq.lowCut} onChange={(v) => part("eq", { lowCutHz: v })} />
            </div>
            {s.eq.bands.map((b, i) => (
              <div key={i} className="cs-band" role="group" aria-label={`${BAND_NAMES[i]} band`}>
                <span className="cs-band-name">{BAND_NAMES[i]}</span>
                <div className="cs-knobs">
                  <AutoKnob track={t.id} param={`fx.eq.${i + 1}.freq`} label="Freq" value={b.freq} min={20} max={20_000} step={1} taper="log" defaultValue={d.eq.bands[i].freq} size={size} format={hz} onChange={(v) => band(i, { freq: v })} />
                  <AutoKnob track={t.id} param={`fx.eq.${i + 1}.gain`} label="Gain" value={b.gainDb} min={-24} max={24} step={0.1} defaultValue={0} bipolar size={size} format={db} onChange={(v) => band(i, { gainDb: v })} />
                  {b.shape === "bell" && <AutoKnob track={t.id} param={`fx.eq.${i + 1}.q`} label="Q" value={b.q} min={0.1} max={18} step={0.1} taper="log" defaultValue={d.eq.bands[i].q} size={size} format={(v) => v.toFixed(1)} hint="Higher is narrower." onChange={(v) => band(i, { q: v })} />}
                </div>
              </div>
            ))}
          </Section>
        </div>
        <div className="cs-row">
          <Rack t={t} rack={s.rack ?? []} sources={sources} register={register} onChange={(edit, now) => change((x) => { const rack = edit(x.rack ?? []), gone = (x.rack ?? []).filter((r) => !rack.some((n) => n.id === r.id)); return { ...x, rack, mods: x.mods?.filter((m) => !gone.some((g) => m.target.startsWith(`rack.${g.id}.`))) }; }, now)} onLoad={(id) => void load(id)} />
        </div>
        {doc && <div className="cs-row"><Mods doc={doc} t={{ ...t, strip: s }} mods={s.mods ?? []} bpm={bpm} onChange={(edit, now) => change((x) => ({ ...x, mods: edit(x.mods ?? []) }), now)} /></div>}
        <div className="cs-row">
          <Section title="Delay" on={s.delay.enabled} onToggle={(v) => change((x) => switchSection(x, "delay", v, wet), true)}>
            <div className="cs-notes" role="group" aria-label="Delay time from the tempo">
              {NOTES.map(([n, long, q]) => {
                const time = (60_000 / bpm) * q, on = Math.abs(time - s.delay.timeMs) < 0.01;
                return <button key={n} type="button" className="tl-ms cs-cut" aria-pressed={on} data-on={on} disabled={time > 2000} title={`${long} at ${bpm} BPM: ${ms(time)}`} onClick={() => part("delay", { timeMs: time }, true)}>{n}</button>;
              })}
              <button type="button" className="tl-ms cs-cut" aria-pressed={s.delay.pingPong} data-on={s.delay.pingPong} title="The repeats go from side to side" onClick={() => part("delay", { pingPong: !s.delay.pingPong }, true)}>L ⇄ R</button>
            </div>
            <AutoKnob track={t.id} param="fx.delay.time" label="Time" value={s.delay.timeMs} min={1} max={2000} step={1} taper="log" defaultValue={d.delay.timeMs} size={size} format={ms} onChange={(v) => part("delay", { timeMs: v })} />
            <AutoKnob track={t.id} param="fx.delay.feedback" label="Feedback" value={s.delay.feedback} min={0} max={0.9} step={0.01} defaultValue={d.delay.feedback} size={size} format={pc} hint="Level of each repeat against the one before it." onChange={(v) => part("delay", { feedback: v })} />
            <AutoKnob track={t.id} param="fx.delay.mix" label="Mix" value={s.delay.mix} min={0} max={1} step={0.01} defaultValue={wet ? 1 : d.delay.mix} size={size} format={pc} hint="At 100% only the repeats are heard, as on a return bus." onChange={(v) => part("delay", { mix: v })} />
          </Section>
          <Section title="Reverb" on={s.reverb.enabled} onToggle={(v) => change((x) => switchSection(x, "reverb", v, wet), true)}>
            <AutoKnob track={t.id} param="fx.reverb.decay" label="Decay" value={s.reverb.decaySecs} min={0.1} max={20} step={0.1} taper="log" defaultValue={d.reverb.decaySecs} size={size} format={(v) => `${v.toFixed(1)} s`} hint="Time for the tail to fall by 60 dB." onChange={(v) => part("reverb", { decaySecs: v })} />
            <AutoKnob track={t.id} param="fx.reverb.damping" label="Damping" value={s.reverb.damping} min={0} max={1} step={0.01} defaultValue={d.reverb.damping} size={size} format={pc} hint="Higher gives a darker tail." onChange={(v) => part("reverb", { damping: v })} />
            <Knob label="Pre-delay" value={s.reverb.predelayMs} min={0} max={190} step={1} defaultValue={d.reverb.predelayMs} size={size} format={ms} hint="Silence before the room answers." onChange={(v) => part("reverb", { predelayMs: v })} />
            <AutoKnob track={t.id} param="fx.reverb.early" label="Early" value={s.reverb.early} min={0} max={1} step={0.01} defaultValue={d.reverb.early} size={size} format={pc} hint="Level of the first separate echoes." onChange={(v) => part("reverb", { early: v })} />
            <AutoKnob track={t.id} param="fx.reverb.mix" label="Mix" value={s.reverb.mix} min={0} max={1} step={0.01} defaultValue={wet ? 1 : d.reverb.mix} size={size} format={pc} hint="At 100% only the room is heard, as on a return bus." onChange={(v) => part("reverb", { mix: v })} />
          </Section>
          <Section title="Limiter" on={s.limiter.enabled} onToggle={(v) => part("limiter", { enabled: v }, true)}>
            <AutoKnob track={t.id} param="fx.limiter.ceiling" label="Ceiling" value={s.limiter.ceilingDb} min={-24} max={0} step={0.1} defaultValue={d.limiter.ceilingDb} size={size} format={db} hint="True peaks stay at or below this level. Every other track is kept in time." onChange={(v) => part("limiter", { ceilingDb: v })} />
            <AutoKnob track={t.id} param="fx.limiter.release" label="Release" value={s.limiter.releaseMs} min={5} max={1000} step={1} taper="log" defaultValue={d.limiter.releaseMs} size={size} format={ms} onChange={(v) => part("limiter", { releaseMs: v })} />
          </Section>
        </div>
      </div>
    </div>
  );
  return embedded ? panel : createPortal(panel, win.document.body);
}

/** Whether a strip does anything at all: its key on the mixer lights up. */
export const stripInUse = (t: StudioTrack) => {
  const s = t.strip;
  return !!s && (s.inputGainDb !== 0 || s.balance !== 0 || s.gate.enabled || s.eq.enabled || s.comp.enabled || s.delay.enabled || s.reverb.enabled || s.limiter.enabled || !!s.rack?.some((x) => x.enabled) || !!s.mods?.some((x) => x.enabled));
};
