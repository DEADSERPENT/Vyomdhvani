import { Activity, AlertTriangle, Check, Loader2, Moon, Square, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { useStore } from "../lib/store";
import { bridge } from "../services/audioBridge";
import type { ExclusiveReport, LatencyReport, MeasureKind, MeasurePath, MeasureReport, PolarityReport, ProgramReport, ResumeStatus, SweepReport } from "../services/types";
import { Spec } from "./ui";

const TESTS: { kind: MeasureKind; label: string; what: string }[] = [
  { kind: "latency", label: "Latency", what: "Plays clicks and times them to the capture" },
  { kind: "polarity", label: "Polarity and routing", what: "A click per channel: right speaker, right sign" },
  { kind: "sweep", label: "Sweep and impulse response", what: "20 Hz to 20 kHz sweep, deconvolved" },
  { kind: "program", label: "Your track", what: "Plays 6 s of the loaded track and compares what came out" },
  { kind: "exclusive", label: "Exclusive mode", what: "Opens the endpoint directly, bypassing the mixer" },
];

const fmt = (n: number, d = 1) => n.toFixed(d);

function PathLines({ p }: { p: MeasurePath }) {
  return (
    <dl className="m-0">
      <Spec k="Output" v={`${p.outputDevice}`} />
      <Spec k="Stream" v={`${p.outputFormat}, ${p.bufferFrames} fr, ${fmt(p.periodMs, 2)} ms${p.exclusive ? ", exclusive" : ""}`} />
      <Spec k="Listening to" v={p.captureKind === "loopback" ? "Loopback: the digital mix, before the speakers" : "Input endpoint"} />
    </dl>
  );
}

function Verdict({ ok, children }: { ok: boolean; children: string }) {
  return (
    <p className={`m-0 flex items-center gap-2 text-[13px] ${ok ? "text-oxide" : "text-amber"}`} role="status">
      {ok ? <Check size={14} aria-hidden /> : <AlertTriangle size={14} aria-hidden />} {children}
    </p>
  );
}

function LatencyView({ r }: { r: LatencyReport }) {
  return (
    <div className="flex flex-col gap-3">
      <PathLines p={r.path} />
      <dl className="m-0">
        <Spec k="Write to capture, median" v={`${fmt(r.medianMs, 2)} ms`} tone="oxide" />
        <Spec k="Min / max" v={`${fmt(r.minMs, 2)} / ${fmt(r.maxMs, 2)} ms (${r.impulses} clicks)`} />
        {r.clockLatencyMs !== null && <Spec k="IAudioClock output latency" v={`${fmt(r.clockLatencyMs, 2)} ms`} />}
        <Spec k="Capture glitches" v={String(r.discontinuities)} tone={r.discontinuities ? "amber" : undefined} />
      </dl>
      <p className="m-0 text-[12.5px] leading-[1.6] text-bone-dim">
        Loopback listens before the DAC, so this is the software path only. A real round trip needs a cable from an output to an input (command line: <span className="num">audio-lab measure latency --input</span>).
      </p>
    </div>
  );
}

function PolarityView({ r }: { r: PolarityReport }) {
  return (
    <div className="flex flex-col gap-3">
      <PathLines p={r.path} />
      <table className="tbl">
        <thead><tr><th>Output</th><th>Heard on</th><th>Polarity</th><th>Level</th><th><span className="sr-only">Result</span></th></tr></thead>
        <tbody>
          {r.rows.map((x) => (
            <tr key={x.output}>
              <td className="text-bone">{x.output}</td>
              <td>{x.heardOn ?? "nothing"}</td>
              <td className={x.polarity === "normal" ? "text-oxide" : "text-amber"}>{x.polarity}</td>
              <td className="num">{x.level >= 0 ? "+" : ""}{x.level.toFixed(3)}</td>
              <td>{x.ok ? <Check size={13} className="text-oxide" aria-label="pass" /> : <X size={13} className="text-amber" aria-label="check this channel" />}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <Verdict ok={r.pass}>{r.pass ? "Every channel arrived on the right output with normal polarity." : "At least one channel is misrouted, inverted or silent."}</Verdict>
    </div>
  );
}

function SweepView({ r }: { r: SweepReport }) {
  const W = 360, H = 110;
  const lo = -12, hi = 12;
  const x = (i: number) => 16 + (i * (W - 32)) / Math.max(1, r.bands.length - 1);
  const y = (db: number) => H - 14 - ((Math.max(lo, Math.min(hi, db)) - lo) / (hi - lo)) * (H - 28);
  const line = r.bands.map((b, i) => `${i ? "L" : "M"}${x(i).toFixed(1)},${y(b.db).toFixed(1)}`).join(" ");
  const irPath = r.ir.map((v, i) => `${i ? "L" : "M"}${((i / (r.ir.length - 1)) * 360).toFixed(1)},${(30 - v * 26).toFixed(1)}`).join(" ");
  return (
    <div className="flex flex-col gap-3">
      <PathLines p={r.path} />
      <dl className="m-0">
        <Spec k="Channel" v={r.channel} />
        <Spec k="Within 3 dB of 1 kHz" v={r.usableLoHz && r.usableHiHz ? `${Math.round(r.usableLoHz)} Hz to ${Math.round(r.usableHiHz)} Hz` : "n/a"} tone="oxide" />
        <Spec k="Impulse peak" v={`${r.irPeak.toFixed(3)} at +${r.irPeakOffset} samples`} />
      </dl>
      <figure className="m-0">
        <svg viewBox={`0 0 ${W} ${H}`} className="w-full max-w-[520px] text-bone-dim" role="img" aria-label={`Octave response of ${r.channel}, ${r.usableLoHz ?? "?"} to ${r.usableHiHz ?? "?"} Hz within 3 dB`}>
          <line x1="0" x2={W} y1={y(0)} y2={y(0)} stroke="currentColor" strokeOpacity="0.35" strokeDasharray="3 3" />
          <path d={line} fill="none" stroke="var(--color-signal)" strokeWidth="1.6" />
          {r.bands.map((b, i) => (
            <g key={b.centreHz}>
              <circle cx={x(i)} cy={y(b.db)} r="2.4" fill="var(--color-signal)" />
              <text x={x(i)} y={H - 2} textAnchor="middle" fontSize="8" fill="currentColor">{b.centreHz >= 1000 ? `${b.centreHz / 1000}k` : Math.round(b.centreHz)}</text>
            </g>
          ))}
          <text x="2" y="10" fontSize="8" fill="currentColor">+12 dB</text>
          <text x="2" y={H - 16} fontSize="8" fill="currentColor">-12</text>
        </svg>
        <figcaption className="label mt-1 normal-case tracking-normal">Octave bands relative to 1 kHz</figcaption>
      </figure>
      <figure className="m-0">
        <svg viewBox="0 0 360 60" className="w-full max-w-[520px] text-bone-dim" role="img" aria-label="Impulse response, first 40 milliseconds">
          <line x1="0" x2="360" y1="30" y2="30" stroke="currentColor" strokeOpacity="0.35" />
          <path d={irPath} fill="none" stroke="var(--color-oxide)" strokeWidth="1" />
        </svg>
        <figcaption className="label mt-1 normal-case tracking-normal">Impulse response, first 40 ms, normalised</figcaption>
      </figure>
    </div>
  );
}

function ProgramView({ r }: { r: ProgramReport }) {
  const allIntact = r.rows.every((x) => x.verdict === "intact");
  return (
    <div className="flex flex-col gap-3">
      <PathLines p={r.path} />
      <dl className="m-0">
        <Spec k="Played" v={`${r.file} (${fmt(r.seconds)} s)`} />
        {r.latencyMs !== null && <Spec k="Write to capture" v={`${fmt(r.latencyMs, 2)} ms`} />}
        <Spec k="Capture glitches" v={String(r.discontinuities)} tone={r.discontinuities ? "amber" : undefined} />
      </dl>
      <table className="tbl">
        <thead><tr><th>Channel</th><th>Match</th><th>Polarity</th><th>Gain</th><th>Result</th></tr></thead>
        <tbody>
          {r.rows.map((x) => (
            <tr key={x.channel}>
              <td className="text-bone">{x.channel}</td>
              <td className="num">{x.correlation.toFixed(4)}</td>
              <td className={x.polarity === "normal" ? "text-oxide" : "text-amber"}>{x.polarity}</td>
              <td className="num">{x.levelDb >= 0 ? "+" : ""}{x.levelDb.toFixed(1)} dB</td>
              <td className={x.verdict === "intact" ? "text-oxide" : x.verdict === "processed" ? "text-amber" : "text-signal"}>{x.verdict}</td>
            </tr>
          ))}
        </tbody>
      </table>
      <Verdict ok={r.pass && allIntact}>
        {!r.pass ? "What came out does not match the file." : allIntact ? "The file arrived at the endpoint unchanged." : "The file arrived, but the Windows or driver sound effects are changing it (a match under 0.98)."}
      </Verdict>
      {r.pass && !allIntact && (
        <p className="m-0 text-[12.5px] leading-[1.6] text-bone-dim">Loopback hears the signal after the driver's effects. Turn off audio enhancements for this endpoint in Windows Sound settings to see the clean path.</p>
      )}
    </div>
  );
}

function ExclusiveView({ r }: { r: ExclusiveReport }) {
  return (
    <div className="flex flex-col gap-3">
      <dl className="m-0">
        <Spec k="Output" v={r.device} />
        <Spec k="Format" v={`${r.format} (${r.endpointKind})`} />
        <Spec k="Buffer / period" v={`${r.bufferFrames} fr / ${fmt(r.periodMs, 2)} ms`} />
        {r.clockLatencyMs !== null && <Spec k="IAudioClock latency" v={`${fmt(r.clockLatencyMs, 2)} ms (played ${r.playedFrames}, written ${r.writtenFrames})`} />}
        <Spec k="Rendered" v={`${r.renderedFrames} of about ${r.expectedFrames} frames, underruns ${r.underruns}`} tone={r.pass ? "oxide" : "amber"} />
      </dl>
      <Verdict ok={r.pass}>{r.pass ? "Exclusive mode runs in real time on this endpoint." : "This endpoint cannot sustain exclusive mode at this period."}</Verdict>
    </div>
  );
}

function ReportView({ r }: { r: MeasureReport }) {
  switch (r.kind) {
    case "latency": return <LatencyView r={r} />;
    case "polarity": return <PolarityView r={r} />;
    case "sweep": return <SweepView r={r} />;
    case "program": return <ProgramView r={r} />;
    case "exclusive": return <ExclusiveView r={r} />;
  }
}

function ResumeWatchPanel({ device }: { device: string | null }) {
  const [st, setSt] = useState<ResumeStatus | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const timer = useRef<number | undefined>(undefined);
  const running = st?.running ?? false;

  const poll = useCallback(async () => {
    try { setSt(await bridge.hwResumeStatus()); } catch (e) { setErr(String(e)); }
  }, []);
  useEffect(() => {
    if (!running) return;
    timer.current = window.setInterval(() => void poll(), 1000);
    return () => window.clearInterval(timer.current);
  }, [running, poll]);
  useEffect(() => () => { void bridge.hwResumeStop().catch(() => undefined); }, []);

  const start = async () => {
    setErr(null);
    try { setSt(await bridge.hwResumeStart(device)); } catch (e) { setErr(e instanceof Error ? e.message : String(e)); }
  };
  const stop = async () => {
    try { setSt(await bridge.hwResumeStop()); } catch (e) { setErr(String(e)); }
  };
  const tested = !!st && st.resumes > 0 && st.recoveries >= st.resumes && !st.error;

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-3">
        {!running
          ? <button type="button" className="btn" onClick={() => void start()}><Moon size={12} /> Start sleep/resume watch</button>
          : <button type="button" className="btn btn-signal" onClick={() => void stop()}><Square size={12} /> Stop watching</button>}
        <span className="label normal-case tracking-[0.03em]">{running ? `Watching for ${Math.round(st?.elapsedSecs ?? 0)} s. Put the PC to sleep and wake it.` : "Holds a silent stream open, then checks it comes back after sleep."}</span>
      </div>
      {err && <p className="m-0 text-[12.5px] text-signal" role="alert">{err}</p>}
      {st && (st.running || st.events.length > 0) && (
        <>
          <dl className="m-0">
            <Spec k="Resumes seen" v={String(st.resumes)} />
            <Spec k="Recovered" v={String(st.recoveries)} tone={st.recoveries >= st.resumes ? "oxide" : "amber"} />
            <Spec k="Slowest recovery" v={st.slowestMs ? `${Math.round(st.slowestMs)} ms` : "n/a"} />
          </dl>
          <ul className="m-0 list-none p-0 text-[12.5px] text-bone-dim" aria-label="Watch log">
            {st.events.map((e, i) => <li key={i} className="num py-[2px]">{e}</li>)}
          </ul>
          {st.error && <Verdict ok={false}>{st.error}</Verdict>}
          {!running && !st.error && (tested
            ? <Verdict ok>Sleep and resume were seen, and playback recovered every time.</Verdict>
            : <Verdict ok={false}>No sleep/resume happened, so recovery was not tested.</Verdict>)}
        </>
      )}
    </div>
  );
}

export function HardwareTests() {
  const playing = useStore((s) => s.status?.state === "playing");
  const track = useStore((s) => s.track);
  const deviceId = useStore((s) => s.deviceId);
  const [running, setRunning] = useState<MeasureKind | null>(null);
  const [report, setReport] = useState<MeasureReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [channel, setChannel] = useState(0);

  const run = async (kind: MeasureKind) => {
    setRunning(kind);
    setError(null);
    try {
      setReport(await bridge.hwMeasure(kind, { device: deviceId, channel, exclusive: false }));
    } catch (e) {
      setReport(null);
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setRunning(null);
    }
  };
  const blocked = (kind: MeasureKind) => playing || running !== null || (kind === "program" && !track);

  return (
    <div className="flex flex-col gap-5">
      <p className="m-0 text-[12.5px] leading-[1.6] text-bone-dim">
        These play short test sounds through the selected output and listen to the digital mix with loopback capture. Pause playback first, and keep the volume low. The sounds are brief clicks and sweeps.
      </p>
      {playing && <Verdict ok={false}>Playback is running. Pause it to measure.</Verdict>}
      <div className="grid grid-cols-1 gap-2 min-[1400px]:grid-cols-2" role="group" aria-label="Measurements">
        {TESTS.map((t) => (
          <button
            key={t.kind} type="button" className="btn h-auto flex-col items-start gap-1 px-3 py-2 text-left"
            disabled={blocked(t.kind)} aria-busy={running === t.kind} onClick={() => void run(t.kind)}
            title={t.kind === "program" && !track ? "Load a track first" : t.what}
          >
            <span className="flex items-center gap-2">
              {running === t.kind ? <Loader2 size={12} className="animate-spin" aria-hidden /> : <Activity size={12} aria-hidden />}
              {t.label}
            </span>
            <span className="label normal-case tracking-normal">{running === t.kind ? "Measuring, a few seconds" : t.what}</span>
          </button>
        ))}
      </div>
      <label className="flex items-center gap-2 text-[12.5px] text-bone-dim">
        Sweep channel
        <select className="btn h-[26px] px-2" value={channel} onChange={(e) => setChannel(Number(e.target.value))} aria-label="Channel for the sweep">
          <option value={0}>Front left</option>
          <option value={1}>Front right</option>
        </select>
      </label>
      {error && <p className="m-0 flex items-start gap-2 text-[13px] text-signal" role="alert"><AlertTriangle size={14} className="mt-[2px] shrink-0" aria-hidden /> {error}</p>}
      {report && <div className="hair-t pt-4" aria-live="polite"><ReportView r={report} /></div>}
      <div className="hair-t pt-4">
        <h3 className="label-b m-0 mb-3 text-[11px] tracking-[0.18em] text-bone">Sleep and resume</h3>
        <ResumeWatchPanel device={deviceId} />
      </div>
    </div>
  );
}
