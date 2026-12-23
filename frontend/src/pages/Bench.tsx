import { bridge } from "../services/audioBridge";
import { usePoll } from "../hooks/usePoll";
import { peakFraction } from "../lib/health";
import BenchStarDust from "../components/BenchStarDust";
import { LevelReadout } from "../components/LevelReadout";
import { motion } from "motion/react";
import { useMemo, useState } from "react";
import { FolderOpen } from "lucide-react";
import { AbToggle } from "../components/AbToggle";
import { Empty, Panel, Spec } from "../components/ui";
import { effectiveOrder, FX_STAGES, stageEnabled } from "../lib/fxChain";
import type { PageId } from "../lib/store";
import { channelNames, fmtDb, fmtRate } from "../lib/format";
import { actions, useStore } from "../lib/store";
import { CorrelationMeter, GainReductionMeter, PeakMeter, SpectrumAnalyzer } from "../controls";
import { useViewportWidth } from "../components/Inspector";
import { LoudnessHistory } from "../components/LoudnessHistory";
import { Vectorscope } from "../visualizers/Vectorscope";
import { WaveformCanvas } from "../visualizers/WaveformCanvas";

/** The real signal path, stage by stage, with the values the engine is using right now. */
function SignalPath() {
  const track = useStore((s) => s.track);
  const mode = useStore((s) => s.mode);
  const params = useStore((s) => s.params);
  const gr = useStore((s) => s.status?.gainReductionDb ?? 0);
  const stream = useStore((s) => s.status?.stream ?? null);

  if (!track) return <Empty>No track loaded</Empty>;
  const activeBands = params.eq.filter((b) => b.enabled !== false && Math.abs(b.gainDb) > 1e-6).length;
  const resample = track.sampleRate !== track.outputRate;
  const hasLfe = track.outputLayout !== "stereo";
  const modeText =
    mode.kind === "bypass" ? "Bypass" :
    mode.kind === "orbit" ? `Orbit ${mode.periodSecs.toFixed(0)} s · mix ${(mode.mix * 100).toFixed(0)}%` :
    mode.kind === "binauralOrbit" ? `HRTF orbit ${mode.periodSecs.toFixed(0)} s · mix ${(mode.mix * 100).toFixed(0)}% · elev ${mode.elevationDeg.toFixed(0)}°` :
    mode.kind === "virtualSurround" ? `Virtual ${mode.layout} (HRTF) · centre ${(mode.centreLevel * 100).toFixed(0)}%` :
    mode.kind === "space3d" ? `3D · ${mode.scene} scene · ${mode.motion} · ${mode.target === "headphones" ? "HRTF" : `${mode.target} VBAP`}` :
    mode.kind === "objects" ? `3D · ${mode.objects.length} sources · ${mode.target === "headphones" ? "HRTF" : `${mode.target} VBAP`}` :
    `Upmix ${track.outputLayout} · centre ${(mode.centreLevel * 100).toFixed(0)}%`;

  /** `go` is the page that edits the stage; `toggle` bypasses or engages it without losing its settings. */
  type Stage = { name: string; value: string; on: boolean; go: PageId; toggle?: () => void; graph?: string };
  const fx = params.fx;
  const effects: Stage[] = effectiveOrder(fx).filter((i) => stageEnabled(fx, FX_STAGES[i].key)).map((i) => {
    const meta = FX_STAGES[i];
    const value = {
      filters: [fx.filters.hpEnabled && `high-pass ${fx.filters.hpHz.toFixed(0)} Hz`, fx.filters.lpEnabled && `low-pass ${fx.filters.lpHz.toFixed(0)} Hz`].filter(Boolean).join(" · "),
      comp: `${fx.comp.thresholdDb.toFixed(0)} dB · ${fx.comp.ratio.toFixed(1)}:1`,
      sat: `${fx.sat.driveDb.toFixed(1)} dB drive`,
      width: `width ${(fx.width.width * 100).toFixed(0)}%`,
      crossfeed: `${fx.crossfeed.levelDb.toFixed(1)} dB`,
      modulation: `${fx.modulation.kind} · ${fx.modulation.rateHz.toFixed(2)} Hz`,
      delay: `${fx.delay.timeMs.toFixed(0)} ms · ${(fx.delay.feedback * 100).toFixed(0)}% fb`,
      reverb: `${fx.reverb.decaySecs.toFixed(1)} s · ${(fx.reverb.mix * 100).toFixed(0)}% mix`,
    }[meta.key];
    return { name: meta.label, value, on: true, graph: "Effects rack", go: "dsp" as PageId, toggle: () => actions.setFxStageEnabled(meta.key, false) };
  });
  const stages: Stage[] = [
    { name: "Source", graph: "Input", value: `${fmtRate(track.sampleRate)} · ${track.channels} ch${track.bits ? ` · ${track.bits}-bit` : ""} · ${track.codec}`, on: true, go: "devices" },
    { name: "Resample", value: resample ? `${fmtRate(track.sampleRate)} → ${fmtRate(track.outputRate)} (sinc)` : "none (rates match)", on: resample, go: "devices" },
    { name: "Equaliser", graph: "Equaliser", value: activeBands ? `${activeBands} active band${activeBands > 1 ? "s" : ""}` : "flat (bit-exact)", on: activeBands > 0, go: "eq", toggle: activeBands > 0 ? () => actions.resetEq() : undefined },
    ...effects,
    { name: "Spatial", graph: "Spatial mode", value: modeText, on: mode.kind !== "bypass", go: "spatial", toggle: mode.kind !== "bypass" ? () => actions.setModeKind("bypass") : undefined },
    { name: "Bass mgmt", value: hasLfe ? (params.bassManagement ? "on · 80 Hz LR4" : "off") : "n/a (no LFE)", on: hasLfe && params.bassManagement, go: "spatial", toggle: hasLfe ? () => actions.patchParams({ bassManagement: !params.bassManagement }) : undefined },
    { name: "Gain", graph: "Output stage", value: `${params.gainDb >= 0 ? "+" : ""}${params.gainDb.toFixed(1)} dB`, on: Math.abs(params.gainDb) > 0.05, go: "eq", toggle: Math.abs(params.gainDb) > 0.05 ? () => actions.patchParams({ gainDb: 0 }) : undefined },
    { name: "Limiter", graph: "Output stage", value: params.limiterEnabled ? `${params.limiterCeilingDb.toFixed(1)} dB ceiling · GR ${gr.toFixed(1)} dB` : "off (true bypass)", on: params.limiterEnabled, go: "eq", toggle: () => actions.patchParams({ limiterEnabled: !params.limiterEnabled }) },
    { name: "Output", graph: "Output", value: stream ?? `${fmtRate(track.outputRate)} · ${track.outputLayout}`, on: true, go: "devices" },
  ];

  return <Rack stages={stages} />;
}

const LADDER = 10;
const ladderTone = (i: number) => (i >= LADDER - 2 ? "#ff5a36" : i === LADDER - 3 ? "#f0b84a" : i >= LADDER - 4 ? "#e9e4d8" : "#6fcdbf");

/** The chain drawn as a rack: one plate per stage with its lamp, a glass summary, a level ladder fed by the engine's own meter for that part of the graph, and an IN key that bypasses the stage. */
function Rack({ stages }: { stages: { name: string; value: string; on: boolean; go: PageId; toggle?: () => void; graph?: string }[] }) {
  const g = usePoll(() => bridge.graphStatus(), 100);
  const playing = useStore((s) => s.status?.state === "playing");
  const peak = (name?: string) => (name ? g?.stages.find((x) => x.name === name)?.peakDb ?? -120 : -120);
  return (
    <div aria-label="Signal path">
      <div className="flex items-baseline justify-between px-1 pb-2 pt-2">
        <span className="label">Chain</span>
        {g && <span className="label num">{g.latencyFrames} fr · {g.latencyMs.toFixed(1)} ms latency</span>}
      </div>
      <ol className="m-0 flex list-none flex-col gap-1 p-0">
        {stages.map((s, i) => {
          const lit = Math.round(peakFraction(peak(s.graph)) * LADDER);
          return (
            <li key={s.name}>
              <div className={`rack-unit ${s.on ? "" : "rack-off"}`}>
                <i aria-hidden className="screw tl" /><i aria-hidden className="screw bl" /><i aria-hidden className="screw tr" /><i aria-hidden className="screw br" />
                <span className="rack-num num">{String(i + 1).padStart(2, "0")}</span>
                <span className="rack-led-btn" aria-hidden><span className={`led led-big ${s.on ? "led-r" : ""} ${playing && s.on ? "" : ""}`} /></span>
                <button type="button" onClick={() => actions.setPage(s.go)} title={`Open ${s.name}`} className="rack-body">
                  <span className="rack-name">{s.name}</span>
                  <span className="well rack-lcd num">{s.value}</span>
                </button>
                <span className="flex flex-col items-end gap-1">
                  <span className="rack-ladder" role="meter" aria-label={`${s.name} level`} aria-valuemin={-60} aria-valuemax={0} aria-valuenow={Math.max(-60, Math.round(peak(s.graph)))} data-none={s.graph ? undefined : "true"}>
                    {Array.from({ length: LADDER }, (_, k) => <i key={k} style={{ background: ladderTone(k), opacity: k < lit ? 1 : 0.18 }} />)}
                  </span>
                  <span className="label !text-[8px]">{s.on ? "Active" : "Pass"}</span>
                </span>
                {s.toggle ? (
                  <button type="button" aria-pressed={s.on} aria-label={`In, ${s.name} ${s.on ? "engaged, click to bypass" : "bypassed"}`} title={`${s.name}: click to bypass, settings are kept`} onClick={s.toggle} className={`rack-in ${s.on ? "is-on" : ""}`}>In</button>
                ) : (
                  <span className={`rack-in ${s.on ? "is-on" : ""}`} aria-hidden>In</span>
                )}
              </div>
            </li>
          );
        })}
      </ol>
    </div>
  );
}

/** The signal chain as a rack with live levels. */
function SignalPathAndGraph() {
  return <SignalPath />;
}

function Measurements() {
  const analysis = useStore((s) => s.analysis);
  const analyzing = useStore((s) => s.analyzing);
  if (analyzing) return <Empty>Measuring source…</Empty>;
  if (!analysis) return <Empty>No measurements</Empty>;
  const worst = Math.max(...analysis.channels.map((c) => c.truePeakDb));
  return (
    <div>
      <table className="tbl">
        <thead>
          <tr><th>Ch</th><th className="text-right">RMS</th><th className="text-right">Peak</th><th className="text-right">True pk</th></tr>
        </thead>
        <tbody>
          {analysis.channels.map((c) => (
            <tr key={c.name}>
              <td className="text-bone-dim">{c.name}</td>
              <td className="num text-right">{fmtDb(c.rmsDb)}</td>
              <td className="num text-right">{fmtDb(c.peakDb)}</td>
              <td className={`num text-right ${c.truePeakDb > -1 ? "text-signal" : ""}`}>{fmtDb(c.truePeakDb)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <dl className="m-0 mt-2 border-t border-rule pt-2">
        <Spec k="Integrated loudness" v={analysis.loudness.integratedLufs === null ? "n/a" : `${analysis.loudness.integratedLufs.toFixed(1)} LUFS`} />
        <Spec k="Loudness range" v={analysis.loudness.rangeLu === null ? "n/a" : `${analysis.loudness.rangeLu.toFixed(1)} LU`} />
        <Spec k="Momentary max" v={analysis.loudness.momentaryMaxLufs === null ? "n/a" : `${analysis.loudness.momentaryMaxLufs.toFixed(1)} LUFS`} />
        <Spec k="Short-term max" v={analysis.loudness.shortTermMaxLufs === null ? "n/a" : `${analysis.loudness.shortTermMaxLufs.toFixed(1)} LUFS`} />
        <Spec k="Worst true peak" v={`${fmtDb(worst)} dBTP`} tone={worst > -1 ? "signal" : undefined} />
        <Spec k="Non-finite samples" v={analysis.nonFinite} tone={analysis.nonFinite ? "signal" : "oxide"} />
      </dl>
      {analysis.lrCorrelation !== null && <CorrelationMeter className="mt-3" value={analysis.lrCorrelation} />}
    </div>
  );
}

function DropHero() {
  const reduced = useStore((s) => s.settings.reduceMotion === "on");
  return (
    <div className="relative h-full overflow-hidden">
      {/* star dust settles onto the patterns of a ringing tone; it fades out on the left, so the headline sits on clean ground */}
      <BenchStarDust className="pointer-events-none absolute inset-0" still={reduced} />
      <motion.div
        initial={{ opacity: 0, y: 12 }} animate={{ opacity: 1, y: 0 }} transition={{ duration: 0.5, ease: [0.2, 0.7, 0.2, 1] }}
        className="relative z-10 flex h-full items-center px-[6%]"
      >
        <div className="flex flex-col items-start gap-6">
          <h1 className="display m-0 max-w-[10ch] text-[76px] text-bone">
            Put a signal <em className="display-i text-signal">on the bench.</em>
          </h1>
          <p className="m-0 max-w-[44ch] text-[14px] leading-6 text-bone-dim">Drop an audio file anywhere, or open one.</p>
          <div className="flex flex-col items-start gap-3">
            <button type="button" className="btn btn-signal h-10 px-5" onClick={() => void actions.openTrack()}>
              <FolderOpen size={14} /> Open file
            </button>
            <span className="label">WAV · FLAC · MP3 · AAC · OGG · OPUS · AIFF</span>
          </div>
        </div>
      </motion.div>
    </div>
  );
}

export default function Bench() {
  const track = useStore((s) => s.track);
  const waveform = useStore((s) => s.waveform);
  const layout = useStore((s) => s.track?.outputLayout);
  const analysis = useStore((s) => s.analysis);
  const playing = useStore((s) => s.status?.state === "playing");
  const names = useMemo(() => channelNames(layout), [layout]);
  const width = useViewportWidth();
  const [tab, setTab] = useState<"meters" | "source">("meters");
  // Design book 02-4: below 1366 the source measurements fold into a tab; from 2400 a fourth column opens for analysis.
  const fold = width < 1366;
  const wide = width >= 2400;

  if (!track) return <DropHero />;

  const meters = (
    <>
      <LevelReadout />
      <div className="flex min-h-0 flex-1 items-stretch gap-3">
        <PeakMeter channels={names.map((_, i) => i)} labels={names} className="h-full min-w-0 flex-1" ariaLabel="Output peak meters in dBFS" />
        <GainReductionMeter orientation="vertical" source="compressor" rangeDb={18} caption="COMP" className="h-full w-[60px] shrink-0" label="Compressor gain reduction" />
        <GainReductionMeter orientation="vertical" rangeDb={12} caption="LIM" className="h-full w-[60px] shrink-0" label="Limiter gain reduction" />
      </div>
    </>
  );
  const cols = fold ? "grid-cols-[minmax(0,1fr)_minmax(0,1fr)]" : wide ? "grid-cols-[minmax(0,1fr)_minmax(0,0.9fr)_minmax(0,0.9fr)_minmax(0,1fr)]" : "grid-cols-[minmax(0,1fr)_minmax(0,0.9fr)_minmax(0,0.9fr)]";

  return (
    <div className="grid h-full grid-cols-[minmax(0,1fr)] grid-rows-[minmax(110px,0.4fr)_minmax(0,1.6fr)] gap-[8px] p-[8px]">
      <Panel fig="Fig. 01" title="Programme" bodyClass="p-0" className="min-h-0">
        <WaveformCanvas data={waveform} duration={track.durationSecs} className="h-full w-full" />
      </Panel>
      <div className={`grid min-h-0 gap-[8px] ${cols}`}>
        <Panel fig="Fig. 02" title="Signal path" bodyClass="overflow-auto px-4 py-1"><SignalPathAndGraph /></Panel>
        {fold ? (
          <Panel
            fig="Fig. 03" title={tab === "meters" ? "Output meters" : "Source measurements"} bodyClass={tab === "meters" ? "flex flex-col gap-2 p-3" : "overflow-auto p-3"}
            aside={
              <>
                <span className="seg" role="tablist" aria-label="Output meters or source measurements">
                  <button type="button" role="tab" aria-selected={tab === "meters"} onClick={() => setTab("meters")}>Meters</button>
                  <button type="button" role="tab" aria-selected={tab === "source"} onClick={() => setTab("source")}>Source</button>
                </span>
                {tab === "meters" && <AbToggle />}
              </>
            }
          >
            {tab === "meters" ? meters : <Measurements />}
          </Panel>
        ) : (
          <>
            <Panel fig="Fig. 03" title="Output meters" aside={<AbToggle />} bodyClass="flex flex-col gap-2 p-3">{meters}</Panel>
            <Panel fig="Fig. 04" title="Source measurements" bodyClass="overflow-auto p-3"><Measurements /></Panel>
          </>
        )}
        {wide && (
          <Panel fig="Fig. 05" title="Analysis" bodyClass="flex min-h-0 flex-col gap-3 p-3" aside={<span className="label">{playing ? "live · output" : "plays while the engine runs"}</span>}>
            <SpectrumAnalyzer className="min-h-0 flex-[1.2]" />
            <div className="min-h-0 flex-1"><Vectorscope active={playing} /></div>
            {analysis && <LoudnessHistory analysis={analysis} targetLufs={-14} />}
          </Panel>
        )}
      </div>
    </div>
  );
}
