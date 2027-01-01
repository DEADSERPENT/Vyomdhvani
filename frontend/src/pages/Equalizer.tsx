import { SlotBar } from "../components/SlotBar";
import { LevelReadout } from "../components/LevelReadout";
import { Headphones, Power, RotateCcw } from "lucide-react";
import { useEffect, useState } from "react";
import { HelpLink, Panel } from "../components/ui";
import { BypassSwitch, EqBandSelector, GainReductionMeter, NumericField, param, ParamFader, ParamKnob, PeakMeter } from "../controls";
import { EQ_PRESETS, matchingPreset } from "../lib/eqPresets";
import { channelNames, fmtHz } from "../lib/format";
import { actions, DEFAULT_BANDS, eqOf, useStore } from "../lib/store";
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

const CHANNEL_NAMES: Record<string, string> = { FL: "Left", FR: "Right", FC: "Centre", LFE: "LFE", BL: "Back left", BR: "Back right", SL: "Side left", SR: "Side right", TFL: "Top front left", TFR: "Top front right", TBL: "Top back left", TBR: "Top back right" };
/** How many channels of the source can have a curve of their own (MAX_OWN_EQ in the audio graph). */
const OWN = 8;

/** Which curve is being shaped: the one all channels share, or one channel's own. */
function Channels() {
  const channel = useStore((s) => s.eqChannel);
  const own = useStore((s) => s.params.eqChannels);
  const track = useStore((s) => s.track);
  const names = channelNames(track?.layout ?? "stereo");
  const count = Math.min(OWN, Math.max(track?.channels ?? names.length, own?.length ?? 0));
  const name = (i: number) => (names[i] && names.length > 1 ? CHANNEL_NAMES[names[i]] ?? names[i] : count === 1 ? "Mono" : `Channel ${i + 1}`);
  // another source may have fewer channels than the one whose curve was open
  useEffect(() => { if (channel !== null && channel >= count) actions.setEqChannel(null); }, [channel, count]);
  if (count < 2) return null;
  const mine = channel !== null && !!own?.[channel];
  return (
    <div className="eq-chans" role="group" aria-label="Channels">
      <button type="button" className="eq-chan" aria-pressed={channel === null} onClick={() => actions.setEqChannel(null)}>{own?.some(Boolean) ? "The rest" : "All channels"}</button>
      {Array.from({ length: count }, (_, i) => (
        <button key={i} type="button" className="eq-chan" aria-pressed={channel === i} data-own={!!own?.[i]} title={own?.[i] ? `${name(i)} has its own curve` : `Shape ${name(i)} alone`} onClick={() => actions.setEqChannel(i)}>{name(i)}{own?.[i] && <><i aria-hidden /><span className="sr-only">, own curve</span></>}</button>
      ))}
      {channel !== null && <span className="eq-note">{mine ? <button type="button" className="btn btn-sm" onClick={() => actions.joinEq(channel)}>Same as the rest</button> : "Change a band to give it a curve of its own"}</span>}
    </div>
  );
}

export default function Equalizer() {
  const params = useStore((s) => s.params);
  const [selected, setSelected] = useState<number | null>(null);
  const channel = useStore((s) => s.eqChannel);
  const eq = eqOf(params, channel);
  const current = matchingPreset(eq);
  const last = useStore((s) => s.used.eq);
  const changed = !current && last ? last : null;
  const active = eq.filter((b) => b.enabled !== false && Math.abs(b.gainDb) > 1e-6).length;
  const flat = [params.eq, ...(params.eqChannels ?? [])].every((c) => !c || c.every((b) => b.enabled === false || Math.abs(b.gainDb) <= 1e-6));

  return (
    <div className="flex h-full flex-col gap-[8px] overflow-y-auto p-[8px]">
      <Panel
        fig="Fig. 08" title="Magnitude response" bodyClass="p-0" className="min-h-[230px] flex-1"
        aside={<>
          <SlotBar />
          <AutoGain />
          {params.eqSolo != null && <span className="chip chip-on">Solo band {params.eqSolo + 1}</span>}
          <span className={`chip ${active ? "chip-on" : ""}`}>{active ? `${active} active` : flat ? "flat · bit-exact" : "flat"}</span>
        </>}
      >
        <div className="flex h-full min-h-0 flex-col">
          <Channels />
          <div className="min-h-0 flex-1"><EqCurve selected={selected} onSelect={setSelected} /></div>
        </div>
      </Panel>

      <div className="grid shrink-0 grid-cols-[236px_minmax(0,1fr)_360px] max-[1200px]:grid-cols-[196px_minmax(0,1fr)_330px] items-start gap-[8px]">
        <div className="flex min-w-0 flex-col gap-[8px]">
          <Panel title="Band" className="shrink-0" bodyClass="flex flex-wrap items-center gap-3 p-3">
            <EqBandSelector
              bands={eq} selected={selected} onSelect={setSelected}
              onToggle={(i, en) => actions.patchBand(i, { enabled: en })}
              onReset={(i) => actions.patchBand(i, { ...DEFAULT_BANDS[i], enabled: true })}
            />
          </Panel>

          <Panel fig="Fig. 10" title="Presets" className="shrink-0" aside={(current || changed) && <span className="chip chip-on" role="status">{current ? current.name : `${changed} · changed`}</span>} bodyClass="flex flex-wrap items-center gap-2 p-3">
            {EQ_PRESETS.map((p) => (
              <button
                key={p.name} type="button" title={p.hint} aria-pressed={current?.name === p.name}
                className={`btn h-[26px] px-3 ${current?.name === p.name ? "btn-signal" : p.name === changed ? "border-dashed !border-signal/60" : ""}`}
                onClick={() => actions.applyEqPreset(p)}
              >
                {p.name}
              </button>
            ))}
            <button type="button" className="btn btn-ghost h-[26px] px-3" onClick={() => actions.resetEq()}><RotateCcw size={11} /> Flat</button>
          </Panel>

        </div>
        <Panel
          fig="Fig. 09" title="Bands" bodyClass="p-0"
          aside={<button type="button" className="btn h-[24px] px-3" onClick={actions.resetEq}><RotateCcw size={11} /> Reset</button>}
        >
          <table className="tbl table-fixed">
            <thead>
              <tr><th className="w-8">#</th><th className="w-[84px]">Solo · On</th><th className="w-[132px]">Type</th><th className="text-right">Freq Hz</th><th className="text-right">Gain dB</th><th className="text-right">Q</th></tr>
            </thead>
            <tbody>
              {eq.map((b, i) => (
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

        <Panel fig="Fig. 10" title="Output stage" bodyClass="flex flex-col gap-2 p-3" aside={<BypassSwitch stage="Limiter" label="Limiter" size="sm" active={params.limiterEnabled} onChange={(v) => actions.patchParams({ limiterEnabled: v })} hint="1.5 ms lookahead. Off is a true bypass with no added latency." />}>
          <LevelReadout />
          <div className="flex items-start justify-between gap-2">
            <ParamFader id="params.gainDb" value={params.gainDb} onChange={(v) => actions.patchParams({ gainDb: v })} />
            <div className="flex flex-col items-center gap-1">
              <span className="label-b !text-[10.5px] !tracking-[0.12em]">Output</span>
              <PeakMeter className="h-[110px] w-[64px]" ariaLabel="Output peak meter in dBFS" />
            </div>
            <div className="flex flex-col items-center gap-1">
              <span className="label-b !text-[10.5px] !tracking-[0.12em]">Limiter</span>
              <GainReductionMeter orientation="vertical" rangeDb={12} className="h-[110px] w-[60px]" label="Limiter gain reduction" />
            </div>
            <ParamKnob id="params.limiterCeilingDb" value={params.limiterCeilingDb} disabled={!params.limiterEnabled} onChange={(v) => actions.patchParams({ limiterCeilingDb: v })} />
          </div>
          <p className="label m-0 leading-5">{selected !== null && eq[selected] ? `Band ${selected + 1} · ${fmtHz(eq[selected].freq)} Hz · ` : ""}True-peak limiter <HelpLink topic="eq" /></p>
        </Panel>
      </div>
    </div>
  );
}
