import { motion } from "motion/react";
import { AudioLines, CheckCircle2, FilePlus2, FileAudio, FolderOpen, Layers, Save, Square, X, XCircle } from "lucide-react";
import { useState } from "react";
import { Empty, Panel, Segmented, Spec, Switch } from "../components/ui";
import { fmtDb, fmtTime } from "../lib/format";
import { describeExportQuality } from "../lib/exportQuality";
import { DownmixParams } from "../components/spatial/Downmix";
import { exportLayout, processingStages } from "../lib/processing";
import { actions, activeCustomLayout, DEFAULT_MODES, RENDER_PRESETS, STUDIO_MIX, useStore, type ExportRender } from "../lib/store";
import type { ExportFormat, Mode } from "../services/types";

const RATES: { value: string; label: string }[] = [
  { value: "src", label: "Keep source rate" },
  { value: "44100", label: "44.1 kHz" },
  { value: "48000", label: "48 kHz" },
  { value: "88200", label: "88.2 kHz" },
  { value: "96000", label: "96 kHz" },
  { value: "176400", label: "176.4 kHz" },
  { value: "192000", label: "192 kHz" },
];

/** Rough size of an uncompressed render; FLAC is typically 50 to 70 percent of this, so it is shown as an upper bound. */
export function estimateMb(format: ExportFormat, rate: number, layout: string, secs: number): number {
  const custom = /^(\d+)-channel/.exec(layout); // a custom array is "N-channel array"
  const ch = custom ? Number(custom[1]) : layout === "5.1" ? 6 : layout === "7.1" ? 8 : layout === "7.1.4" ? 12 : layout === "mono" ? 1 : 2;
  const bytes = format === "pcm16" || format === "flac16" ? 2 : format === "pcm24" || format === "flac24" ? 3 : 4;
  return (rate * ch * bytes * secs) / 1_048_576;
}

const baseName = (p: string) => (p === STUDIO_MIX ? "Studio mix" : p.split(/[\\/]/).pop() ?? p);


function Queue() {
  const inputs = useStore((s) => s.exportInputs);
  const running = useStore((s) => s.exportJob.state === "running");
  const studio = useStore((s) => s.studio);
  return (
    <Panel
      fig="Fig. 14" title="Queue" className="shrink-0" bodyClass="p-0"
      aside={
        <>
          {!!studio?.end && !inputs.includes(STUDIO_MIX) && <button type="button" className="btn h-[24px] px-3" disabled={running} onClick={actions.queueStudioMix} title="Add the Studio's mix to the queue"><AudioLines size={11} /> Studio mix</button>}
          <button type="button" className="btn h-[24px] px-3" disabled={running} onClick={() => void actions.addExportFiles()}><FilePlus2 size={11} /> Add files</button>
          <button type="button" className="btn btn-ghost h-[24px] px-3" disabled={running || !inputs.length} onClick={actions.clearExportInputs}>Clear</button>
        </>
      }
    >
      {inputs.length === 0 ? (
        <Empty>Queue is empty. Load a track on the Bench or add files.</Empty>
      ) : (
        <ul className="m-0 max-h-[168px] list-none overflow-y-auto p-0">
          {inputs.map((p) => (
            <li key={p} className="hair-b group flex items-center justify-between gap-3 px-4 py-[7px] last:border-0">
              <span className="min-w-0">
                <span className="block truncate text-[13px] text-bone">{baseName(p)}</span>
                <span className="label block truncate normal-case tracking-normal">{p === STUDIO_MIX ? `${studio?.name || "Untitled"} · ${fmtTime((studio?.end ?? 0) / (studio?.sampleRate ?? 48000), false)} · ${(studio?.sampleRate ?? 48000) / 1000} kHz` : p}</span>
              </span>
              <button type="button" aria-label={`Remove ${baseName(p)}`} disabled={running} onClick={() => actions.removeExportInput(p)} className="btn btn-ghost h-6 w-6 shrink-0 p-0 opacity-50 group-hover:opacity-100">
                <X size={12} />
              </button>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}

const FORMAT_NAME: Record<ExportFormat, string> = { pcm16: "WAV · 16-bit", pcm24: "WAV · 24-bit", pcm32: "WAV · 32-bit int", float32: "WAV · 32-bit float", flac16: "FLAC · 16-bit", flac24: "FLAC · 24-bit" };
const rateText = (r: string) => (r === "src" ? "source rate" : `${Number(r) / 1000} kHz`);

/** The renders of the batch: each one writes the same files a different way. A tick turns it on; a click picks it for the Format panel. */
function Renders() {
  const renders = useStore((s) => s.exportRenders);
  const sel = useStore((s) => s.exportRender);
  const running = useStore((s) => s.exportJob.state === "running");
  const on = renders.filter((r) => r.enabled).length;
  const room = useStore((s) => s.exportInputs.includes(STUDIO_MIX) && !!s.studio?.tracks.some((t) => t.place && !t.mute));
  return (
    <Panel
      title="Renders in this batch" className="shrink-0" bodyClass="p-0"
      aside={(
        <>
          <span className="label num mr-1">{on} of {renders.length} on</span>
          <select
            className="field btn-sm !h-[24px] !w-[112px] !px-2 !text-[12.5px]" value="" aria-label="Add a render" disabled={running || renders.length >= 8}
            onChange={(e) => { if (e.target.value) actions.addRender(e.target.value); e.target.value = ""; }}
          >
            <option value="">Add a render</option>
            {Object.entries(RENDER_PRESETS).filter(([k]) => k !== "surround714" || room).map(([k, p]) => <option key={k} value={k}>{p.name}</option>)}
          </select>
        </>
      )}
    >
      <ul className="m-0 list-none p-0" aria-label="Renders">
        {renders.map((r: ExportRender) => (
          <li key={r.id} className={`group flex items-center gap-2.5 border-b border-rule px-3 py-[6px] last:border-b-0 ${sel === r.id ? "bg-signal/8" : ""}`} style={sel === r.id ? { boxShadow: "inset 2px 0 0 var(--color-signal)" } : undefined}>
            <button type="button" role="checkbox" aria-checked={r.enabled} aria-label={`Include ${r.name}`} className="check !h-[22px] !w-[22px]" data-on={r.enabled} disabled={running} onClick={() => actions.updateRender(r.id, { enabled: !r.enabled })}>{r.enabled ? "✓" : ""}</button>
            <button type="button" className="min-w-0 flex-1 cursor-pointer border-0 bg-transparent p-0 text-left font-[inherit]" aria-pressed={sel === r.id} onClick={() => actions.selectRender(r.id)}>
              <span className="block truncate text-[13px] text-bone">{r.name}</span>
              <span className="label block truncate normal-case tracking-normal">{FORMAT_NAME[r.format]} · {rateText(r.rate)}{r.kind === "current" ? "" : ` · ${{ stereo: 2, "5.1": 6, "7.1": 8, "7.1.4": 12 }[r.kind]} channels`}</span>
            </button>
            {renders.length > 1 && (
              <button type="button" className="btn btn-ghost h-6 w-6 shrink-0 p-0 opacity-0 group-hover:opacity-100 focus-visible:opacity-100" aria-label={`Remove ${r.name}`} disabled={running} onClick={() => actions.removeRender(r.id)}><X size={12} /></button>
            )}
          </li>
        ))}
      </ul>
    </Panel>
  );
}

function Report() {
  const job = useStore((s) => s.exportJob);
  const ceiling = useStore((s) => (s.params.limiterEnabled ? s.params.limiterCeilingDb : null));
  const running = job.state === "running";

  if (job.state === "idle") {
    return <Empty>No export yet. Files are validated before they are kept.</Empty>;
  }
  const okCount = job.results.filter((r) => r.ok).length;
  const failCount = job.results.length - okCount;

  return (
    <div className="flex flex-col gap-4">
      <div>
        <div className="mb-1 flex items-baseline justify-between">
          <span className="label-b">
            {running ? (job.file ? `File ${job.jobIndex + 1} of ${job.jobCount} · ${job.file}` : "Starting…") : job.state === "done" ? "Finished" : job.state === "cancelled" ? "Cancelled" : "Failed"}
          </span>
          <span className="num text-[12.5px] text-bone">{(job.fraction * 100).toFixed(0)} %</span>
        </div>
        <div className="relative h-[3px] overflow-hidden bg-rule" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(job.fraction * 100)}>
          <motion.div className={`absolute inset-y-0 left-0 ${job.state === "cancelled" ? "bg-amber" : "bg-signal"}`} animate={{ width: `${job.fraction * 100}%` }} transition={{ duration: 0.15 }} />
        </div>
      </div>

      {job.state === "error" && (
        <div className="flex gap-3 text-signal" role="alert"><XCircle size={18} className="mt-[2px] shrink-0" /><p className="m-0 leading-6">{job.error}</p></div>
      )}

      {job.results.length > 0 && (
        <>
          <p className={`m-0 flex items-center gap-2 text-[12.5px] ${failCount ? "text-amber" : "text-oxide"}`}>
            {failCount ? <XCircle size={15} /> : <CheckCircle2 size={15} />}
            {okCount} written and validated (rate, bit depth, channels, mask, length){failCount ? ` · ${failCount} failed` : ""}
          </p>
          <ul className="m-0 flex max-h-[420px] list-none flex-col gap-2 overflow-y-auto p-0">
            {job.results.map((r) => (
              <li key={r.input} className="panel px-3 py-2">
                <div className="flex items-center justify-between gap-3">
                  <span className="truncate text-[13px] text-bone">{baseName(r.input)}</span>
                  <span className={`chip ${r.ok ? "chip-ok" : "chip-warn"}`}>{r.ok ? "ok" : "failed"}</span>
                </div>
                {r.ok ? (
                  <dl className="m-0 mt-1">
                    <Spec k="File" v={<span className="break-all">{r.output}</span>} />
                    <Spec k="Format" v={`${r.bits}-bit ${r.isFloat ? "float" : "PCM"} · ${r.sampleRate} Hz`} />
                    <Spec k="Channels" v={`${r.channels} (mask 0x${r.channelMask.toString(16).toUpperCase()})`} tone="oxide" />
                    <Spec k="Length" v={`${fmtTime(r.durationSecs, false)} · ${r.frames.toLocaleString()} frames`} />
                    <Spec k="Loudness" v={r.integratedLufs === null ? "too quiet to gate" : `${r.integratedLufs.toFixed(1)} LUFS integrated`} />
                    <Spec k="Loudness range" v={r.loudnessRangeLu === null ? "too short" : `${r.loudnessRangeLu.toFixed(1)} LU`} />
                    <Spec k="Sample peak" v={`${fmtDb(r.samplePeakDb, 2)} dBFS`} />
                    <Spec k="True peak" v={`${fmtDb(r.truePeakDb, 2)} dBTP`} tone={r.limited && ceiling !== null && r.truePeakDb > ceiling + 0.1 ? "amber" : undefined} />
                    {r.limited && ceiling !== null && r.truePeakDb > ceiling + 0.1 && (
                      <p className="m-0 mt-1 text-[11.5px] leading-[1.6] text-amber">Above the {ceiling.toFixed(1)} dBTP ceiling. Lower the ceiling and re-render.</p>
                    )}
                  </dl>
                ) : (
                  <p className="m-0 mt-1 text-[12px] leading-[1.6] text-signal">{r.error}</p>
                )}
              </li>
            ))}
          </ul>
        </>
      )}
    </div>
  );
}

type StemBits = "pcm16" | "pcm24" | "pcm32" | "float32";

function Stems({ rate, overwrite }: { rate: string; overwrite: boolean }) {
  const inputs = useStore((s) => s.exportInputs);
  const stems = useStore((s) => s.stems);
  const busy = useStore((s) => s.exportJob.state === "running") || stems.state === "running";
  const [bits, setBits] = useState<StemBits>("pcm24");
  return (
    <Panel
      title="Stems" className="shrink-0" bodyClass="flex flex-col gap-3 p-4"
    >
      <Segmented<StemBits>
        id="stem-bits" value={bits} onChange={setBits}
        options={[{ value: "pcm16", label: "16-bit" }, { value: "pcm24", label: "24-bit" }, { value: "pcm32", label: "32-bit int" }, { value: "float32", label: "32-bit float" }]}
      />
      <div className="flex items-center gap-3">
        <button type="button" className="btn h-9 px-5" disabled={!inputs.length || busy} onClick={() => void actions.exportStems(bits, rate === "src" ? null : Number(rate), overwrite)}>
          <Layers size={13} /> {stems.state === "running" ? "Writing stems…" : inputs.length > 1 ? `Export stems for ${inputs.length} files…` : "Export stems…"}
        </button>
        <button type="button" className="btn h-9 px-5" disabled={busy} onClick={() => void actions.importStems()} title="Pick a stems.json, or the mono WAV files in channel order. They must share a sample rate and length.">
          <FolderOpen size={13} /> Import stems…
        </button>
        {stems.state === "running" && <span className="label pulse">rendering</span>}
      </div>
      {stems.state === "error" && <p className="m-0 text-[12.5px] leading-[1.6] text-signal" role="alert">{stems.error}</p>}
      {stems.sets.map((set) => (
        <div key={set.directory} className="panel px-3 py-2">
          <p className="m-0 flex items-center gap-2 text-[12.5px] text-oxide"><CheckCircle2 size={14} /> {set.stems.length} stems · {set.sampleRate} Hz · {set.bits}-bit</p>
          <p className="label m-0 mt-1 break-all normal-case tracking-normal">{set.directory}</p>
          <ul className="m-0 mt-1 flex list-none flex-wrap gap-x-4 gap-y-0 p-0">
            {set.stems.map((st) => <li key={st.file} className="num text-[11.5px] text-bone-dim" title={st.file}>{String(st.index).padStart(2, "0")} {st.name} <span className="text-mute">{st.peakDbfs.toFixed(1)} dB</span></li>)}
          </ul>
        </div>
      ))}
    </Panel>
  );
}

function Session() {
  return (
    <Panel title="Project" className="shrink-0" bodyClass="flex flex-col gap-3 p-4">
      <div className="flex items-center gap-3">
        <button type="button" className="btn h-9 px-5" onClick={() => void actions.saveProject()}><Save size={13} /> Save project…</button>
        <button type="button" className="btn h-9 px-5" onClick={() => void actions.openProject()}><FolderOpen size={13} /> Open project…</button>
      </div>
    </Panel>
  );
}

export default function Export() {
  const mode = useStore((s) => s.mode);
  const params = useStore((s) => s.params);
  const inputs = useStore((s) => s.exportInputs);
  const running = useStore((s) => s.exportJob.state === "running");
  const renders = useStore((s) => s.exportRenders);
  const selected = useStore((s) => s.exportRender);
  const cur = renders.find((r) => r.id === selected) ?? renders[0];
  const format = cur.format;
  const rate = cur.rate;
  const setFormat = (f: ExportFormat) => actions.updateRender(cur.id, { format: f });
  const setRate = (r: string) => actions.updateRender(cur.id, { rate: r });
  const [overwrite, setOverwrite] = useState(false);
  const rendersOn = renders.filter((r) => r.enabled).length;

  const loaded = useStore((s) => s.track);
  const studio = useStore((s) => s.studio);
  const isMix = inputs.length === 1 && inputs[0] === STUDIO_MIX;
  const track = isMix && studio ? { codec: "mix", bits: 32, sampleRate: studio.sampleRate, channels: 2, durationSecs: studio.end / studio.sampleRate } : loaded;
  const custom = useStore((st) => activeCustomLayout(st));
  // the render being edited decides the mode it is made with
  const effMode: Mode = cur.kind === "current" ? mode : ({ ...DEFAULT_MODES.upmix, layout: cur.kind } as Mode);
  const stages = processingStages(params, effMode, custom);
  const outLayout = exportLayout(effMode, track?.channels ?? 2, custom);
  const ext = format.startsWith("flac") ? "FLAC" : "WAV";
  const quality = describeExportQuality({
    format, rateHz: rate === "src" ? null : Number(rate), track,
    activeStages: stages.filter((st) => st.active && st.id !== "limiter").length,
    mix: isMix, limiterOn: params.limiterEnabled, limiterCeilingDb: params.limiterCeilingDb,
  });
  const estMb = track?.durationSecs && inputs.length === 1 ? estimateMb(format, rate === "src" ? track.sampleRate : Number(rate), outLayout, track.durationSecs) : null;

  return (
    <div className="grid h-full grid-cols-[minmax(0,1fr)_minmax(0,1fr)_minmax(0,1fr)] gap-[8px] p-[8px]">
      <div className="flex min-h-0 min-w-0 flex-col gap-[8px] overflow-x-hidden overflow-y-auto">
        <Queue />
        <Renders />

        <Panel fig="Fig. 15" title="Processing graph" className="shrink-0" bodyClass="p-3">
          <ol className="m-0 list-none p-0">
            {stages.filter((st) => st.active).map((st) => (
              <li key={st.id} className="hair-b grid grid-cols-[28px_170px_1fr] items-baseline gap-2 py-[5px]">
                <span className="num text-[11px] text-mute">{String(stages.indexOf(st) + 1).padStart(2, "0")}</span>
                <span className="text-[13px] text-bone">{st.label}</span>
                <span className={`num text-[12.5px] ${st.id === "spatial" ? "text-signal" : "text-oxide"}`}>{st.detail}</span>
              </li>
            ))}
            {stages.every((st) => !st.active) && <li className="py-[5px] text-[13px] text-mute">No processing: the source is written as decoded.</li>}
          </ol>
          <p className="m-0 mt-2 text-[12.5px] leading-[1.6] text-mute">
            <span className="label-b">Off, pass-through:</span> {stages.filter((st) => !st.active).map((st) => st.label).join(" · ") || "none"}
          </p>
          <dl className="m-0 mt-3">
            <Spec k="Output layout" v={outLayout} tone="oxide" />
            <Spec k="Destination" v="Chosen at render" />
          </dl>
          {!custom && (track?.channels ?? 2) > 2 && effMode.kind === "upmix" && <div className="hair-t mt-3 pt-2.5"><DownmixParams channels={track?.channels ?? 2} /></div>}
        </Panel>

      </div>
      <div className="flex min-h-0 min-w-0 flex-col gap-[8px] overflow-x-hidden overflow-y-auto">
        <Panel
          fig="Fig. 16" title={`Format, ${cur.name}`} className="shrink-0" bodyClass="flex flex-col gap-3 p-3"
          aside={running ? (
            <button type="button" className="btn btn-sm" onClick={() => void actions.cancelExport()}><Square size={12} /> Cancel</button>
          ) : (
            <button type="button" className="btn btn-signal btn-sm" disabled={!inputs.length || rendersOn === 0} onClick={() => void actions.runRenders(overwrite)}>
              <FileAudio size={13} /> {inputs.length * rendersOn > 1 ? `Render ${inputs.length * rendersOn} files` : "Render"}
            </button>
          )}
        >
          <div className="flex flex-col gap-2">
            <div className="flex items-center justify-between gap-3">
              <span className="label-b">WAV</span>
              <button type="button" className="btn h-[24px] px-3" title="32-bit float at the source's own sample rate: nothing is requantised, dithered or resampled" onClick={() => { setFormat("float32"); setRate("src"); }}>
                Maximum quality
              </button>
            </div>
            <Segmented
              id="fmt-wav" value={format} onChange={setFormat}
              options={[
                { value: "pcm16", label: "16-bit" },
                { value: "pcm24", label: "24-bit" },
                { value: "pcm32", label: "32-bit int" },
                { value: "float32", label: "32-bit float" },
              ]}
            />
            <span className="label-b mt-1">FLAC</span>
            <Segmented
              id="fmt-flac" value={format} onChange={setFormat}
              options={[
                { value: "flac16", label: "16-bit" },
                { value: "flac24", label: "24-bit" },
              ]}
            />
          </div>
          <div className="grid grid-cols-2 items-end gap-3">
          <div>
            <label className="label-b mb-1 block" htmlFor="rate">Sample rate</label>
            <select id="rate" className="field w-full" value={rate} onChange={(e) => setRate(e.target.value)}>
              {RATES.map((r) => <option key={r.value} value={r.value}>{r.label}</option>)}
            </select>
          </div>
          <div className="pb-1"><Switch label="Overwrite existing files" on={overwrite} onChange={setOverwrite} hint="Off refuses to replace a file; the source is never overwritten either way" /></div>
          </div>
          <div className="flex flex-col gap-2">
          <div className="rounded-[4px] border border-rule p-2.5" aria-label="Export quality">
            <p className={`m-0 mb-1 text-[13px] font-semibold ${quality.verdict === "exact" ? "text-oxide" : quality.verdict === "reduced" ? "text-amber" : "text-bone"}`}>{quality.headline}</p>
            <p className="label m-0 leading-[1.5]">{quality.lines.join(" ")}</p>
          </div>
          <div>
            <span className="label-b mb-1 block">Export summary</span>
            <dl className="m-0">
              <Spec k="Source" v={inputs.length === 0 ? "none queued" : inputs.length === 1 ? baseName(inputs[0]) : `${inputs.length} files`} />
              <Spec k="Output" v={`${ext} · ${format === "float32" ? "32-bit float" : format === "pcm32" ? "32-bit integer" : `${format.replace(/^(pcm|flac)/, "")}-bit`} · ${outLayout}`} />
              <Spec k="Processing" v={`${stages.filter((x) => x.active).length} of ${stages.length} stages`} />
              <Spec k="Limiter ceiling" v={params.limiterEnabled ? `${params.limiterCeilingDb.toFixed(1)} dBTP` : "off"} tone={params.limiterEnabled ? undefined : "amber"} />
              {estMb !== null && <Spec k="Size" v={`${format.startsWith("flac") ? "up to " : ""}about ${estMb.toFixed(0)} MB`} />}
            </dl>
          </div>
          </div>
        </Panel>

      </div>
      <div className="flex min-h-0 min-w-0 flex-col gap-[8px] overflow-x-hidden overflow-y-auto">
        <Stems rate={rate} overwrite={overwrite} />
        <Session />

      <Panel fig="Fig. 17" title="Progress & validation" className="min-h-[150px] flex-1" bodyClass="overflow-y-auto p-3"><Report /></Panel>
      </div>
    </div>
  );
}
