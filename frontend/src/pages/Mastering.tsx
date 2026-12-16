import { AlertTriangle, CheckCircle2, Info, XCircle } from "lucide-react";
import { useMemo, useState } from "react";
import { Empty, HelpLink, Panel, Spec } from "../components/ui";
import { useCanvas } from "../hooks/useCanvas";
import { C } from "../lib/colors";
import { fmtTime } from "../lib/format";
import { DEFAULT_TARGET, findings, gainToTarget, overall, TARGETS, type Status } from "../lib/mastering";
import { useStore } from "../lib/store";
import type { Analysis } from "../services/types";
import { PeakMeter, SpectrumAnalyzer, VuMeter } from "../controls";
import { Spectrogram } from "../visualizers/Spectrogram";
import { Vectorscope } from "../visualizers/Vectorscope";

const STATUS_WORD: Record<Status, string> = { ok: "OK", warn: "Check", bad: "Fix", info: "Info" };

function StatusMark({ status }: { status: Status }) {
  const Icon = status === "ok" ? CheckCircle2 : status === "warn" ? AlertTriangle : status === "bad" ? XCircle : Info;
  const tone = status === "ok" ? "text-oxide" : status === "warn" ? "text-amber" : status === "bad" ? "text-signal" : "text-mute";
  // the word carries the meaning; the colour and icon only reinforce it
  return <span className={`inline-flex items-center gap-1 ${tone}`}><Icon size={13} aria-hidden /><span className="label !text-inherit">{STATUS_WORD[status]}</span></span>;
}

/** Momentary loudness over the programme with the delivery target and the playhead. */
function LoudnessHistory({ analysis, targetLufs }: { analysis: Analysis; targetLufs: number }) {
  const pos = useStore((s) => s.status?.positionSecs ?? 0);
  const series = analysis.loudnessSeries;
  const ref = useCanvas(
    (ctx, w, h) => {
      const L = 34, R = 8, T = 6, B = 14, pw = w - L - R, ph = h - T - B;
      const lo = -50, hi = -5;
      const y = (v: number) => T + (1 - (Math.max(lo, Math.min(hi, v)) - lo) / (hi - lo)) * ph;
      ctx.font = "10px 'Martian Mono Variable', monospace";
      ctx.textBaseline = "middle";
      ctx.textAlign = "right";
      for (const v of [-40, -30, -20, -10]) {
        ctx.fillStyle = C.mute;
        ctx.fillText(String(v), L - 5, y(v));
        ctx.fillStyle = C.rule;
        ctx.fillRect(L, y(v), pw, 1);
      }
      ctx.strokeStyle = C.signal;
      ctx.setLineDash([4, 4]);
      ctx.beginPath();
      ctx.moveTo(L, y(targetLufs));
      ctx.lineTo(L + pw, y(targetLufs));
      ctx.stroke();
      ctx.setLineDash([]);
      if (series.length > 1) {
        ctx.strokeStyle = C.oxide;
        ctx.lineWidth = 1.4;
        ctx.beginPath();
        series.forEach((v, i) => {
          const px = L + (i / (series.length - 1)) * pw;
          if (i) ctx.lineTo(px, y(v));
          else ctx.moveTo(px, y(v));
        });
        ctx.stroke();
        ctx.lineWidth = 1;
      }
      if (analysis.durationSecs > 0) {
        const px = L + Math.min(1, pos / analysis.durationSecs) * pw;
        ctx.fillStyle = C.bone;
        ctx.fillRect(px, T, 1, ph);
      }
      ctx.fillStyle = C.mute;
      ctx.textAlign = "left";
      ctx.fillText("0:00", L, h - 4);
      ctx.textAlign = "right";
      ctx.fillText(fmtTime(analysis.durationSecs, false), L + pw, h - 4);
    },
    [series, targetLufs, pos, analysis.durationSecs],
  );
  return <canvas ref={ref} className="block h-[170px] w-full" role="img" aria-label={`Momentary loudness over the programme in LUFS, with the ${targetLufs} LUFS target as a dashed line`} />;
}

export default function Mastering() {
  const analysis = useStore((s) => s.analysis);
  const analysing = useStore((s) => s.analyzing);
  const track = useStore((s) => s.track);
  const playing = useStore((s) => s.status?.state === "playing");
  const [targetId, setTargetId] = useState(DEFAULT_TARGET);
  const target = TARGETS.find((t) => t.id === targetId) ?? TARGETS[0];
  const list = useMemo(() => (analysis ? findings(analysis, target) : []), [analysis, target]);
  const gain = analysis ? gainToTarget(analysis, target) : null;
  const verdict = overall(list);

  return (
    <div className="grid h-full grid-cols-[minmax(0,1.1fr)_minmax(0,1fr)] gap-2.5 p-3">
      <div className="flex min-h-0 min-w-0 flex-col gap-2.5 overflow-y-auto overflow-x-hidden">
        {!track ? (
          <Panel title="Programme"><Empty>Load a track to measure it.</Empty></Panel>
        ) : analysing || !analysis ? (
          <Panel title="Programme"><Empty>Measuring the source…</Empty></Panel>
        ) : (
          <>
            <Panel
              title="Loudness" className="shrink-0" bodyClass="flex flex-col gap-3 p-4"
              aside={<span className={`chip ${verdict === "ok" ? "chip-ok" : verdict === "warn" ? "chip-warn" : "chip-on"}`}>{verdict === "ok" ? "no problems" : verdict === "warn" ? "check" : "fix"}</span>}
            >
              <div className="flex flex-wrap items-center gap-3">
                <label className="label-b" htmlFor="target">Delivery target</label>
                <select id="target" className="field w-[300px]" value={targetId} onChange={(e) => setTargetId(e.target.value)}>
                  {TARGETS.map((t) => <option key={t.id} value={t.id}>{t.label}</option>)}
                </select>
              </div>
              <p className="label m-0 normal-case tracking-[0.03em]">{target.note}</p>
              <dl className="m-0 grid grid-cols-2 gap-x-8">
                <Spec k="Integrated" v={analysis.loudness.integratedLufs === null ? "—" : `${analysis.loudness.integratedLufs.toFixed(1)} LUFS`} />
                <Spec k="Loudness range" v={analysis.loudness.rangeLu === null ? "—" : `${analysis.loudness.rangeLu.toFixed(1)} LU`} />
                <Spec k="Momentary max" v={analysis.loudness.momentaryMaxLufs === null ? "—" : `${analysis.loudness.momentaryMaxLufs.toFixed(1)} LUFS`} />
                <Spec k="Short-term max" v={analysis.loudness.shortTermMaxLufs === null ? "—" : `${analysis.loudness.shortTermMaxLufs.toFixed(1)} LUFS`} />
                <Spec k="True peak" v={`${analysis.loudness.truePeakDbtp.toFixed(1)} dBTP`} tone={analysis.loudness.truePeakDbtp > target.truePeakDbtp ? "amber" : undefined} />
                <Spec k="Gain to reach target" v={gain === null ? "—" : `${gain >= 0 ? "+" : "−"}${Math.abs(gain).toFixed(1)} dB`} />
              </dl>
              <p className="label m-0 normal-case tracking-[0.03em]">Measured on the source file (ITU-R BS.1770-4, gated). The scope and spectrogram on the right show the live output. <HelpLink topic="measure" /></p>
            </Panel>

            <Panel title="Loudness history" className="shrink-0" bodyClass="p-3" aside={<span className="label">LUFS · momentary</span>}>
              <LoudnessHistory analysis={analysis} targetLufs={target.lufs} />
            </Panel>

            <Panel title="Checks" className="shrink-0" bodyClass="p-0">
              <ul className="m-0 list-none p-0" aria-label="Mastering checks">
                {list.map((f) => (
                  <li key={f.id} className="hair-b grid grid-cols-[170px_1fr_auto] items-start gap-3 px-4 py-2 last:border-0">
                    <span className="text-[13px] text-bone">{f.label}</span>
                    <span>
                      <span className="num block text-[12.5px] text-bone">{f.value}</span>
                      <span className="label block normal-case tracking-[0.02em]">{f.note}</span>
                    </span>
                    <StatusMark status={f.status} />
                  </li>
                ))}
              </ul>
            </Panel>
          </>
        )}
      </div>

      <div className="flex min-h-0 min-w-0 flex-col gap-2.5 overflow-y-auto overflow-x-hidden">
        <Panel title="Output level" className="h-[190px] shrink-0" bodyClass="flex min-h-0 items-stretch gap-4 p-3" aside={<span className="label">{playing ? "live · output" : "plays while the engine runs"}</span>}>
          <VuMeter className="h-full min-w-0 flex-1" referenceDb={-18} label="VU" />
          <PeakMeter className="h-full w-[88px] shrink-0" ariaLabel="Output peak meter in dBFS" />
        </Panel>
        <Panel title="Spectrum analyser" className="h-[260px] shrink-0" bodyClass="flex min-h-0 flex-col p-3" aside={<span className="label">{playing ? "live · output and source" : "plays while the engine runs"}</span>}>
          <SpectrumAnalyzer className="min-h-0 flex-1" />
        </Panel>
        <Panel title="Vectorscope" className="h-[360px] shrink-0" bodyClass="min-h-0 p-3" aside={<span className="label">{playing ? "live · output" : "plays while the engine runs"}</span>}>
          <Vectorscope active={playing} />
        </Panel>
        <Panel title="Spectrogram" className="h-[260px] shrink-0" bodyClass="min-h-0 p-3" aside={<span className="label">{playing ? "live · output" : "plays while the engine runs"}</span>}>
          <Spectrogram active={playing} />
        </Panel>
      </div>
    </div>
  );
}
