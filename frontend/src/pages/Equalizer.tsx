import { SlotBar } from "../components/SlotBar";
import { LevelReadout } from "../components/LevelReadout";
import { Headphones, Power, RotateCcw } from "lucide-react";
import { useEffect, useState } from "react";
import { HelpLink, Panel } from "../components/ui";
import { BypassSwitch, EqBandSelector, GainReductionMeter, NumericField, param, ParamFader, ParamKnob, PeakMeter } from "../controls";
import { EQ_PRESETS, matchingPreset } from "../lib/eqPresets";
import { fmtHz } from "../lib/format";
import { actions, DEFAULT_BANDS, useStore } from "../lib/store";
import { bridge } from "../services/audioBridge";
import type { BandKind } from "../services/types";
import { EqCurve } from "../visualizers/EqCurve";

const KIND_LABEL: Record<BandKind, string> = { peaking: "Bell", lowShelf: "Low shelf", highShelf: "High shelf" };

/** Keeps loudness constant while the EQ changes: the output is lowered by the pink-noise loudness the EQ adds. */
function AutoGain() {
  const on = useStore((s) => s.params.eqAutoGain ?? false);
  const eq = useStore((s) => s.params.eq);
  const solo = useStore((s) => s.params.eqSolo ?? null);
  const [db, setDb] = useState(0);
  useEffect(() => {
    if (!on) return;
    let live = true;
    const t = window.setTimeout(() => void bridge.eqAutoGain(eq).then((v) => live && setDb(v)).catch(() => {}), 40);
    return () => { live = false; window.clearTimeout(t); };
  }, [on, eq]);
  return (
    <button
      type="button" aria-pressed={on} onClick={() => actions.setEqAutoGain(!on)}
      title={solo !== null ? "Auto-gain is paused while a band is soloed" : "Match loudness: lowers the output by the loudness this EQ adds, so a boost is not judged louder"}
      className={`h-[24px] cursor-pointer border px-2 font-[inherit] text-[11px] tracking-[0.14em] uppercase transition-colors ${on ? "border-signal bg-signal/15 text-bone" : "border-rule-strong bg-transparent text-mute hover:text-bone"}`}
    >
      Auto-gain{on && solo === null ? ` ${db >= 0 ? "+" : "−"}${Math.abs(db).toFixed(1)} dB` : ""}
    </button>
  );
}

export default function Equalizer() {
  const params = useStore((s) => s.params);
  const [selected, setSelected] = useState(3);
  const current = matchingPreset(params.eq);
  const active = params.eq.filter((b) => b.enabled !== false && Math.abs(b.gainDb) > 1e-6).length;

  return (
    <div className="flex h-full flex-col gap-2.5 overflow-y-auto p-3">
      <Panel
        fig="Fig. 08" title="Magnitude response" bodyClass="p-0" className="min-h-[300px] flex-1"
        aside={<>
          <SlotBar />
          <AutoGain />
          {params.eqSolo != null && <span className="chip chip-on">Solo band {params.eqSolo + 1}</span>}
          <span className={`chip ${active ? "chip-on" : ""}`}>{active ? `${active} active` : "flat · bit-exact"}</span>
          <span className="label hidden xl:inline">drag nodes · scroll = Q · double-click = zero</span>
        </>}
      >
        <EqCurve selected={selected} onSelect={setSelected} />
      </Panel>

      <Panel title="Band" className="shrink-0" bodyClass="flex flex-wrap items-center gap-3 p-3" aside={<span className="label hidden xl:inline">select · lamp bypasses · double-click resets</span>}>
        <EqBandSelector
          bands={params.eq} selected={selected} onSelect={setSelected}
          onToggle={(i, en) => actions.patchBand(i, { enabled: en })}
          onReset={(i) => actions.patchBand(i, { ...DEFAULT_BANDS[i], enabled: true })}
        />
      </Panel>

      <Panel fig="Fig. 10" title="Presets" className="shrink-0" bodyClass="flex flex-wrap items-center gap-2 p-3" aside={<span className="label hidden xl:inline">starting points · boosts add level, match loudness before comparing</span>}>
        {EQ_PRESETS.map((p) => (
          <button
            key={p.name} type="button" title={p.hint} aria-pressed={current?.name === p.name}
            className={`btn h-[26px] px-3 ${current?.name === p.name ? "btn-signal" : ""}`}
            onClick={() => actions.applyEqPreset(p)}
          >
            {p.name}
          </button>
        ))}
        <button type="button" className="btn btn-ghost h-[26px] px-3" onClick={() => actions.resetEq()}><RotateCcw size={11} /> Flat</button>
      </Panel>

      <div className="grid shrink-0 grid-cols-[1fr_330px] gap-2.5">
        <Panel
          fig="Fig. 09" title="Bands" bodyClass="p-0"
          aside={<button type="button" className="btn h-[24px] px-3" onClick={actions.resetEq}><RotateCcw size={11} /> Reset</button>}
        >
          <table className="tbl">
            <thead>
              <tr><th className="w-8">#</th><th className="w-[72px]">Solo · On</th><th>Type</th><th className="w-28 text-right">Freq Hz</th><th className="w-24 text-right">Gain dB</th><th className="w-24 text-right">Q</th></tr>
            </thead>
            <tbody>
              {params.eq.map((b, i) => (
                <tr key={i} onClick={() => setSelected(i)} className={`cursor-pointer ${i === selected ? "bg-signal/10" : "hover:bg-bone/5"}`}>
                  <td className={i === selected ? "text-signal" : "text-mute"}>{i + 1}</td>
                  <td>
                    <div className="flex items-center gap-1" onClick={(e) => e.stopPropagation()}>
                      <button
                        type="button" aria-pressed={params.eqSolo === i} aria-label={`Solo band ${i + 1}`} title="Solo: hear only what this band acts on"
                        onClick={() => actions.setEqSolo(i)}
                        className={`grid h-[22px] w-[26px] cursor-pointer place-items-center border p-0 transition-colors ${params.eqSolo === i ? "border-oxide bg-oxide/20 text-oxide" : "border-rule-strong bg-transparent text-mute hover:text-bone"}`}
                      ><Headphones size={12} /></button>
                      <button
                        type="button" aria-pressed={b.enabled !== false} aria-label={`Band ${i + 1} ${b.enabled === false ? "bypassed, engage" : "on, bypass"}`} title={b.enabled === false ? "Bypassed: click to engage" : "Click to bypass this band"}
                        onClick={() => actions.patchBand(i, { enabled: b.enabled === false })}
                        className={`grid h-[22px] w-[26px] cursor-pointer place-items-center border p-0 transition-colors ${b.enabled === false ? "border-rule-strong bg-transparent text-mute" : "border-signal/60 bg-signal/10 text-signal"}`}
                      ><Power size={12} /></button>
                    </div>
                  </td>
                  <td>
                    <select className="field !h-[22px] !border-transparent !bg-transparent" aria-label={`Band ${i + 1} type`} value={b.kind} onChange={(e) => actions.patchBand(i, { kind: e.target.value as BandKind })}>
                      {(Object.keys(KIND_LABEL) as BandKind[]).map((k) => <option key={k} value={k}>{KIND_LABEL[k]}</option>)}
                    </select>
                  </td>
                  <td><NumericField label={`Band ${i + 1} frequency`} value={b.freq} min={param("eq.freq").min} max={param("eq.freq").max} step={param("eq.freq").step} taper={param("eq.freq").taper} onCommit={(v) => actions.patchBand(i, { freq: v })} /></td>
                  <td><NumericField label={`Band ${i + 1} gain`} value={b.gainDb} min={param("eq.gainDb").min} max={param("eq.gainDb").max} step={param("eq.gainDb").step} onCommit={(v) => actions.patchBand(i, { gainDb: v })} /></td>
                  <td><NumericField label={`Band ${i + 1} Q`} value={b.q} min={param("eq.q").min} max={param("eq.q").max} step={param("eq.q").step} taper={param("eq.q").taper} onCommit={(v) => actions.patchBand(i, { q: v })} /></td>
                </tr>
              ))}
            </tbody>
          </table>
        </Panel>

        <Panel fig="Fig. 10" title="Output stage" bodyClass="flex flex-col gap-3 p-4" aside={<BypassSwitch stage="Limiter" label="Limiter" size="sm" active={params.limiterEnabled} onChange={(v) => actions.patchParams({ limiterEnabled: v })} hint="1.5 ms lookahead. Off is a true bypass with no added latency." />}>
          <LevelReadout />
          <div className="flex items-start justify-between gap-3">
            <ParamFader id="params.gainDb" value={params.gainDb} onChange={(v) => actions.patchParams({ gainDb: v })} />
            <div className="flex flex-col items-center gap-1">
              <span className="label-b !text-[10.5px] !tracking-[0.12em]">Output</span>
              <PeakMeter className="h-[150px] w-[64px]" ariaLabel="Output peak meter in dBFS" />
            </div>
            <div className="flex flex-col items-center gap-1">
              <span className="label-b !text-[10.5px] !tracking-[0.12em]">Limiter</span>
              <GainReductionMeter orientation="vertical" rangeDb={12} className="h-[150px] w-[52px]" label="Limiter gain reduction" />
            </div>
            <ParamKnob id="params.limiterCeilingDb" value={params.limiterCeilingDb} disabled={!params.limiterEnabled} onChange={(v) => actions.patchParams({ limiterCeilingDb: v })} />
          </div>
          <p className="label m-0 leading-5">Band {selected + 1} · {fmtHz(params.eq[selected]?.freq ?? 0)} Hz · True-peak limiter <HelpLink topic="eq" /></p>
        </Panel>
      </div>
    </div>
  );
}
