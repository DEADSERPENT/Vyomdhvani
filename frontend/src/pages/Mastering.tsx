import { Check, Info, Wrench, X } from "lucide-react";
import { useMemo, useState } from "react";
import { LoudnessHistory } from "../components/LoudnessHistory";
import { Empty, Panel, Spec } from "../components/ui";
import { DEFAULT_TARGET, findings, fixFor, gainToTarget, overall, TARGETS, type Status } from "../lib/mastering";
import { actions, useStore } from "../lib/store";
import { PeakMeter, SpectrumAnalyzer, VuMeter } from "../controls";
import { Spectrogram } from "../visualizers/Spectrogram";
import { Vectorscope } from "../visualizers/Vectorscope";

const STATUS_WORD: Record<Status, string> = { ok: "Pass", warn: "Review", bad: "Fail", info: "Info" };

function StatusMark({ status }: { status: Status }) {
  const Icon = status === "ok" ? Check : status === "warn" ? Info : status === "bad" ? X : Info;
  const tone = status === "ok" ? "text-oxide" : status === "warn" ? "text-amber" : status === "bad" ? "text-signal" : "text-mute";
  // the word carries the meaning; the colour and glyph only reinforce it
  return <span className={`inline-flex items-center gap-1.5 ${tone}`}><Icon size={13} strokeWidth={2} aria-hidden /><span className="num text-[9.5px] tracking-[0.1em] uppercase">{STATUS_WORD[status]}</span></span>;
}

export default function Mastering() {
  const analysis = useStore((s) => s.analysis);
  const analysing = useStore((s) => s.analyzing);
  const track = useStore((s) => s.track);
  const playing = useStore((s) => s.status?.state === "playing");
  const params = useStore((s) => s.params);
  const [targetId, setTargetId] = useState(DEFAULT_TARGET);
  const target = TARGETS.find((t) => t.id === targetId) ?? TARGETS[0];
  const found = useMemo(() => (analysis ? findings(analysis, target) : []), [analysis, target]);
  // a finding the processing already repairs counts as passed
  const list = useMemo(() => found.map((f) => (analysis && fixFor(f, analysis, target, params)?.applied ? { ...f, status: "ok" as const } : f)), [found, analysis, target, params]);
  const gain = analysis ? gainToTarget(analysis, target) : null;
  const verdict = overall(list);
  const ready = !!track && !analysing && !!analysis;

  return (
    <div className="grid h-full grid-cols-[minmax(340px,0.9fr)_minmax(0,1fr)_minmax(0,1fr)] gap-[8px] p-[8px]">
      <div className="flex min-h-0 min-w-0 flex-col gap-[8px] overflow-y-auto overflow-x-hidden">
        {!track ? (
          <Panel title="Programme"><Empty>Load a track to measure it.</Empty></Panel>
        ) : analysing || !analysis ? (
          <Panel title="Programme"><Empty>Measuring the source…</Empty></Panel>
        ) : (
          <>
            <Panel
              title="Loudness" className="shrink-0" bodyClass="flex flex-col gap-2.5 p-3"
              aside={<span className={`chip ${verdict === "ok" ? "chip-ok" : verdict === "warn" ? "chip-warn" : "chip-on"}`}>{verdict === "ok" ? "no problems" : verdict === "warn" ? "check" : "fix"}</span>}
            >
              <div className="flex flex-wrap items-center gap-3">
                <label className="label-b" htmlFor="target">Delivery target</label>
                <select id="target" className="field w-[300px]" value={targetId} onChange={(e) => setTargetId(e.target.value)}>
                  {TARGETS.map((t) => <option key={t.id} value={t.id}>{t.label}</option>)}
                </select>
              </div>
              <dl className="m-0 grid grid-cols-2 gap-x-8">
                <Spec k="Integrated" v={analysis.loudness.integratedLufs === null ? "—" : `${analysis.loudness.integratedLufs.toFixed(1)} LUFS`} />
                <Spec k="Loudness range" v={analysis.loudness.rangeLu === null ? "—" : `${analysis.loudness.rangeLu.toFixed(1)} LU`} />
                <Spec k="Momentary max" v={analysis.loudness.momentaryMaxLufs === null ? "—" : `${analysis.loudness.momentaryMaxLufs.toFixed(1)} LUFS`} />
                <Spec k="Short-term max" v={analysis.loudness.shortTermMaxLufs === null ? "—" : `${analysis.loudness.shortTermMaxLufs.toFixed(1)} LUFS`} />
                <Spec k="True peak" v={`${analysis.loudness.truePeakDbtp.toFixed(1)} dBTP`} tone={analysis.loudness.truePeakDbtp > target.truePeakDbtp ? "amber" : undefined} />
                <Spec k="Gain to reach target" v={gain === null ? "—" : `${gain >= 0 ? "+" : "−"}${Math.abs(gain).toFixed(1)} dB`} />
              </dl>
            </Panel>

            <Panel title="Checks" className="shrink-0" bodyClass="p-0">
              <ul className="m-0 list-none p-0" aria-label="Mastering checks">
                {list.map((f) => {
                  const fx = analysis ? fixFor(found.find((x) => x.id === f.id) ?? f, analysis, target, params) : null;
                  return (
                    <li key={f.id} className="border-b border-[#201e1a] last:border-0" style={fx && !fx.applied ? { background: "rgb(240 184 74 / 0.06)", boxShadow: "inset 2px 0 0 var(--color-amber)" } : undefined}>
                      <div className="grid grid-cols-[170px_1fr_auto] items-start gap-3 px-3 py-1.5 [@media(max-height:820px)]:py-[3px]">
                        <span className="text-[14px] text-bone">{f.label}</span>
                        <span>
                          <span className="num block text-[12px] text-bone">{f.value}</span>
                          <span className="cap block !text-[11px] [@media(max-height:820px)]:hidden">{f.note}</span>
                        </span>
                        <StatusMark status={f.status} />
                      </div>
                      {fx && (
                        <div className="flex items-center gap-3 px-3 pb-2">
                          <button type="button" className="btn btn-signal btn-sm" disabled={fx.applied} onClick={() => actions.patchParams(fx.patch)}><Wrench size={12} /> {fx.applied ? "Applied" : fx.label}</button>
                        </div>
                      )}
                    </li>
                  );
                })}
              </ul>
            </Panel>
          </>
        )}
      </div>

      <div className="col-span-2 grid min-h-0 min-w-0 grid-cols-2 grid-rows-[minmax(120px,0.55fr)_minmax(0,1fr)_minmax(0,1fr)] gap-[8px]">
        {ready ? (
          <Panel title="Loudness history" className="col-span-2 min-h-0" bodyClass="p-3" aside={<span className="label">LUFS · momentary</span>}>
              <LoudnessHistory analysis={analysis} targetLufs={target.lufs} />
            </Panel>
        ) : <Panel title="Loudness history" className="col-span-2 min-h-0"><Empty>Measuring the source…</Empty></Panel>}
        <Panel title="Output level" className="min-h-0" bodyClass="flex min-h-0 items-stretch gap-4 p-3" aside={<span className="label">{playing ? "live · output" : "plays while the engine runs"}</span>}>
          <VuMeter className="h-full min-w-0 flex-1" referenceDb={-18} label="VU" />
          <PeakMeter className="h-full w-[88px] shrink-0" ariaLabel="Output peak meter in dBFS" />
        </Panel>
        <Panel title="Spectrum analyser" className="min-h-0" bodyClass="flex min-h-0 flex-col p-3" aside={<span className="label">{playing ? "live · output and source" : "plays while the engine runs"}</span>}>
          <SpectrumAnalyzer className="min-h-0 flex-1" />
        </Panel>
        <Panel title="Vectorscope" className="min-h-0" bodyClass="min-h-0 p-3" aside={<span className="label">{playing ? "live · output" : "plays while the engine runs"}</span>}>
          <Vectorscope active={playing} />
        </Panel>
        <Panel title="Spectrogram" className="min-h-0" bodyClass="min-h-0 p-3" aside={<span className="label">{playing ? "live · output" : "plays while the engine runs"}</span>}>
          <Spectrogram active={playing} />
        </Panel>
      </div>
    </div>
  );
}
