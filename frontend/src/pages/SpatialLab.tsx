import { ObjectsEditor } from "../components/ObjectsEditor";
import { lazy, Suspense, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Headphones, Save, Trash2 } from "lucide-react";
import { LayoutEditor } from "../components/LayoutEditor";
import { SpatialReadouts } from "../components/SpatialReadouts";
import { HelpLink, Panel, Segmented, Slider, Spec, Switch } from "../components/ui";
import type { ModeKind } from "../services/types";
import { actions, useStore } from "../lib/store";

// Three.js is only needed on this page: keep it out of the main bundle.
const SpeakerScene3D = lazy(() => import("../visualizers/SpeakerScene3D"));

const NOTES: Record<ModeKind, { title: string; body: string; topic: string }> = {
  bypass: { title: "Original signal", body: "No spatial processing. The reference for comparison.", topic: "overview" },
  orbit: { title: "Orbit", body: "Equal-power pan of the mid signal along an arc. Speakers or headphones.", topic: "orbit" },
  upmix: { title: "Speaker upmix", body: "Stereo distributed to 5.1 or 7.1. It cannot recover discrete surround.", topic: "upmix" },
  binauralOrbit: { title: "HRTF orbit", body: "Mid signal circles the listener through an HRTF. Headphones only.", topic: "hrtf" },
  virtualSurround: { title: "Virtual surround", body: "Every speaker feed rendered through the HRTF. Headphones only.", topic: "hrtf" },
  objects: { title: "Objects", body: "Place every channel in 3D, rendered to headphones or 5.1 / 7.1.", topic: "objects" },
};

function ModeControls() {
  const mode = useStore((s) => s.mode);
  const params = useStore((s) => s.params);
  const outputLayout = useStore((s) => s.track?.outputLayout ?? "stereo");

  if (mode.kind === "objects") return <ObjectsEditor />;

  const pct = (v: number) => `${(v * 100).toFixed(0)} %`;

  if (mode.kind === "orbit") {
    return (
      <div className="flex flex-col gap-3">
        <Slider label="Orbit period" value={mode.periodSecs} min={6} max={60} step={0.5} defaultValue={20} format={(v) => `${v.toFixed(1)} s`} onChange={(v) => actions.patchMode({ periodSecs: v })} />
        <Slider label="Effect mix" value={mode.mix} min={0} max={1} defaultValue={0.5} format={pct} onChange={(v) => actions.patchMode({ mix: v })} hint="0 % is bit-identical to the original" />
        <Slider label="Depth" value={mode.depth} min={0} max={1} defaultValue={0.5} format={pct} onChange={(v) => actions.patchMode({ depth: v })} />
      </div>
    );
  }
  if (mode.kind === "binauralOrbit") {
    return (
      <div className="flex flex-col gap-3">
        <Slider label="Orbit period" value={mode.periodSecs} min={6} max={60} step={0.5} defaultValue={20} format={(v) => `${v.toFixed(1)} s`} onChange={(v) => actions.patchMode({ periodSecs: v })} />
        <Slider label="Effect mix" value={mode.mix} min={0} max={1} defaultValue={0.6} format={pct} onChange={(v) => actions.patchMode({ mix: v })} hint="Blend between the original stereo and the HRTF-rendered orbit" />
        <Slider label="Elevation" value={mode.elevationDeg} min={-60} max={60} step={1} defaultValue={0} format={(v) => `${v >= 0 ? "+" : ""}${v.toFixed(0)}°`} onChange={(v) => actions.patchMode({ elevationDeg: v })} />
      </div>
    );
  }
  if (mode.kind === "upmix" || mode.kind === "virtualSurround") {
    const layout = mode.layout;
    const setProfile = (p: "clean" | "ambient") =>
      actions.patchMode(p === "clean" ? { centreLevel: 0.6, surroundLevel: 0.45, decorrelation: 0.35 } : { centreLevel: 0.6, surroundLevel: 0.8, decorrelation: 0.8 });
    return (
      <div className="flex flex-col gap-3">
        <div className="flex items-center justify-between">
          <span className="label-b">Speaker layout</span>
          <Segmented
            id="surround-layout" value={layout} onChange={(l) => actions.patchMode({ layout: l })}
            options={[{ value: "5.1", label: "5.1" }, { value: "7.1", label: "7.1" }]}
          />
        </div>
        <div className="flex items-center justify-between">
          <span className="label-b">Profile</span>
          <div className="flex gap-2">
            <button type="button" className="btn h-[24px] px-3" onClick={() => setProfile("clean")}>Clean</button>
            <button type="button" className="btn h-[24px] px-3" onClick={() => setProfile("ambient")}>Ambient</button>
          </div>
        </div>
        <Slider label="Centre extraction" value={mode.centreLevel} min={0} max={1} defaultValue={0.6} format={pct} onChange={(v) => actions.patchMode({ centreLevel: v })} />
        <Slider label="Surround level" value={mode.surroundLevel} min={0} max={1} defaultValue={0.45} format={pct} onChange={(v) => actions.patchMode({ surroundLevel: v })} />
        <Slider label="Decorrelation" value={mode.decorrelation} min={0} max={1} defaultValue={0.35} format={pct} onChange={(v) => actions.patchMode({ decorrelation: v })} hint="All-pass blend on the surround feeds (max ~15 ms delay)" />
        {mode.kind === "upmix" && (
          <div className="hair-t mt-1 flex flex-col gap-3 pt-3">
            <Switch label="Synthetic LFE feed" on={mode.lfe} onChange={(v) => actions.patchMode({ lfe: v })} hint="Low-passed mid at 120 Hz. Off keeps LFE silent." />
            <Switch label="Bass management (80 Hz)" on={params.bassManagement} onChange={(v) => actions.patchParams({ bassManagement: v })} hint={`Moves low frequencies of the main channels to the LFE channel (${outputLayout})`} />
          </div>
        )}
      </div>
    );
  }
  return <p className="label m-0 leading-6">No parameters in bypass.</p>;
}

const KIND_LABEL: Record<ModeKind, string> = { bypass: "original", orbit: "8D orbit", upmix: "5.1 / 7.1 upmix", binauralOrbit: "HRTF orbit", virtualSurround: "virtual 5.1 / 7.1", objects: "objects" };

function Presets() {
  const presets = useStore((s) => s.presets);
  const [name, setName] = useState("");
  const [confirm, setConfirm] = useState(false);

  const save = async () => {
    const ok = await actions.savePreset(name, confirm);
    if (ok) {
      setConfirm(false);
      setName("");
    } else {
      setConfirm(true); // name exists: a second press overwrites
    }
  };

  return (
    <div className="flex flex-col gap-3">
      <div className="flex gap-2">
        <input
          className="field" aria-label="Preset name" placeholder="Preset name" maxLength={64} value={name}
          onChange={(e) => { setName(e.target.value); setConfirm(false); }}
          onKeyDown={(e) => { if (e.key === "Enter" && name.trim()) void save(); }}
        />
        <button type="button" className={`btn shrink-0 ${confirm ? "btn-signal" : ""}`} disabled={!name.trim()} onClick={() => void save()}>
          <Save size={12} /> {confirm ? "Overwrite" : "Save"}
        </button>
      </div>
      {confirm && <p className="m-0 text-[11.5px] text-amber">A preset with this name exists — press Overwrite to replace it.</p>}
      {presets.length === 0 ? (
        <p className="label m-0">No presets yet. A preset stores the spatial mode, its parameters, the EQ and the output stage.</p>
      ) : (
        <ul className="m-0 max-h-[190px] list-none overflow-y-auto p-0">
          {presets.map((p) => (
            <li key={p.name} className="hair-b flex items-center gap-2 py-[6px] last:border-0">
              <button type="button" className="min-w-0 flex-1 cursor-pointer border-0 bg-transparent p-0 text-left font-[inherit] text-bone hover:text-signal" onClick={() => void actions.loadPreset(p.name)} title="Load preset">
                <span className="block truncate text-[13px]">{p.name}</span>
                <span className="label block">{KIND_LABEL[p.modeKind]}</span>
              </button>
              <button type="button" aria-label={`Delete preset ${p.name}`} className="btn btn-ghost h-6 w-6 shrink-0 p-0 opacity-60 hover:opacity-100" onClick={() => void actions.deletePreset(p.name)}>
                <Trash2 size={12} />
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

/** A collapsed row for long text: the label stays on one line, the full text opens beneath it. */
function Fold({ label, tone, children }: { label: string; tone?: "amber"; children: string }) {
  return (
    <details className="group border-t border-rule">
      <summary className={`label flex cursor-pointer list-none items-center justify-between py-[7px] select-none ${tone === "amber" ? "text-amber" : ""}`}>
        {label}<span className="text-mute transition-transform group-open:rotate-90" aria-hidden>›</span>
      </summary>
      <p className="m-0 mb-2 max-h-28 overflow-y-auto pr-1 text-[11px] leading-[1.55] text-bone-dim">{children}</p>
    </details>
  );
}

/** Which HRTF the headphone modes use: the built-in generic one, or a SOFA file the user chose. */
function HrtfSource() {
  const hrtf = useStore((s) => s.hrtf);
  const sofa = useStore((s) => s.sofa);
  const library = useStore((s) => s.hrtfLibrary);
  const value = sofa ? (sofa.path?.startsWith("builtin:") ? sofa.path.slice(8) : "file") : "default";
  return (
    <div className="flex flex-col gap-2">
      <select className="field w-full" aria-label="HRTF" value={value} onChange={(e) => void actions.chooseHrtf(e.target.value)}>
        <option value="default">Generic (built in)</option>
        {library.map((h) => <option key={h.id} value={h.id}>{h.name}</option>)}
        <option value="file">Load from file…</option>
      </select>
      <p className="label m-0 normal-case tracking-[0.04em]">Steam Audio {hrtf?.version}</p>
      {sofa && (
        <div className="flex flex-col">
          <dl className="m-0">
            <Spec k="Database" v={sofa.database || sofa.title || "Custom"} />
            <Spec k="Directions" v={sofa.measurements.toLocaleString()} />
            <Spec k="Response" v={`${(sofa.sampleRateHz / 1000).toFixed(1)} kHz · ${sofa.durationMs.toFixed(1)} ms`} />
            <Spec k="Elevation" v={`${sofa.elevationMinDeg.toFixed(0)}° to ${sofa.elevationMaxDeg.toFixed(0)}°`} />
          </dl>
          <Coverage positions={sofa.positions} />
          {sofa.warnings.length > 0 && <Fold label={`Coverage notes · ${sofa.warnings.length}`} tone="amber">{sofa.warnings.join(" ")}</Fold>}
          <Fold label="Licence">{sofa.license || "Not stated by the file."}</Fold>
        </div>
      )}
    </div>
  );
}

/** Where the HRTF was measured: azimuth across, elevation up. Holes are real gaps in the data. */
function Coverage({ positions }: { positions: [number, number][] }) {
  const tick = { fill: "var(--color-mute)", fontSize: 9, fontFamily: "var(--font-mono)" } as const;
  return (
    <svg viewBox="-200 -104 392 208" className="h-32 w-full border border-rule-strong bg-ink" role="img" aria-label="Measurement coverage by azimuth and elevation">
      {[-90, -45, 0, 45, 90].map((el) => <line key={el} x1={-180} x2={180} y1={-el} y2={-el} stroke="var(--color-rule)" strokeWidth={el === 0 ? 1 : 0.6} strokeDasharray={el === 0 ? undefined : "3 3"} />)}
      {[-180, -90, 0, 90, 180].map((az) => <line key={az} y1={-90} y2={90} x1={az} x2={az} stroke="var(--color-rule)" strokeWidth={az === 0 ? 1 : 0.6} strokeDasharray={az === 0 ? undefined : "3 3"} />)}
      {positions.map(([az, el], i) => <circle key={i} cx={az} cy={-el} r={1.6} className="fill-signal" />)}
      {[-90, 0, 90].map((el) => <text key={el} x={-184} y={-el + 3} textAnchor="end" {...tick}>{el > 0 ? `+${el}` : el}</text>)}
      {[-180, -90, 0, 90, 180].map((az) => <text key={az} x={az} y={100} textAnchor="middle" {...tick}>{az}</text>)}
    </svg>
  );
}

export default function SpatialLab() {
  const kind = useStore((s) => s.mode.kind);
  const layout = useStore((s) => s.track?.outputLayout ?? "stereo");
  const objTarget = useStore((s) => (s.mode.kind === "objects" ? (s.mode.target === "headphones" ? "headphones" : s.mode.target) : ""));
  const vlayout = useStore((s) => (s.mode.kind === "virtualSurround" ? s.mode.layout : "5.1"));
  const hrtf = useStore((s) => s.hrtf);
  const note = NOTES[kind];
  const hrtfOk = hrtf?.available === true;
  const hrtfHint = hrtfOk ? undefined : `Steam Audio SDK not loaded${hrtf?.error ? `: ${hrtf.error}` : ""}`;

  return (
    <div className="grid h-full grid-cols-[minmax(0,1fr)_360px] gap-2.5 p-3">
      <div className="flex min-h-0 min-w-0 flex-col gap-2.5">
      <Panel
        fig="Fig. 05" title="Listening field" className="min-h-0 flex-1" bodyClass="relative p-0"
        aside={<><span className="chip">{kind === "virtualSurround" ? `virtual ${vlayout}` : kind === "objects" ? `objects · ${objTarget}` : layout} out</span><span className="label hidden xl:inline">drag to rotate · scroll to zoom</span></>}
      >
        <Suspense fallback={<div className="label grid h-full place-items-center">Loading scene…</div>}>
          <SpeakerScene3D />
        </Suspense>
        <p className="label pointer-events-none absolute bottom-3 left-4 m-0">Live levels · click a speaker</p>
      </Panel>
      <SpatialReadouts />
      </div>

      <div className="flex min-h-0 flex-col gap-2.5 overflow-x-hidden overflow-y-auto">
        <Panel fig="Fig. 06" title="Mode" className="shrink-0" bodyClass="flex flex-col gap-3.5 p-3.5">
          <div className="flex flex-col gap-2">
            <span className="label">Speakers &amp; stereo</span>
            <Segmented
              id="mode-a" value={kind} onChange={(k) => actions.setModeKind(k)}
              options={[
                { value: "bypass", label: "Original" },
                { value: "orbit", label: "8D orbit" },
                { value: "upmix", label: "5.1 / 7.1 upmix" },
              ]}
            />
          </div>
          <div className="flex flex-col gap-2">
            <span className="label flex items-center gap-2"><Headphones size={11} /> Headphones · HRTF</span>
            <Segmented
              id="mode-b" value={kind} onChange={(k) => actions.setModeKind(k)}
              options={[
                { value: "binauralOrbit", label: "HRTF orbit", disabled: !hrtfOk, hint: hrtfHint },
                { value: "virtualSurround", label: "Virtual 5.1 / 7.1", disabled: !hrtfOk, hint: hrtfHint },
              ]}
            />
            {!hrtfOk && hrtf && <p className="m-0 text-[11.5px] leading-[1.6] text-amber">HRTF modes unavailable — {hrtf.error ?? "Steam Audio SDK not loaded"}</p>}
            {hrtfOk && <HrtfSource />}
          </div>
          <div className="flex flex-col gap-2">
            <span className="label">Per-source placement</span>
            <button type="button" aria-pressed={kind === "objects"} className={`btn w-full justify-center ${kind === "objects" ? "btn-signal" : ""}`} onClick={() => actions.setModeKind("objects")}>Objects: place each channel</button>
          </div>
          <AnimatePresence mode="wait">
            <motion.div key={kind} initial={{ opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0 }} transition={{ duration: 0.18 }}>
              <h3 className="display-i m-0 mb-1 text-[17px] text-bone">{note.title}</h3>
              <p className="m-0 text-[12.5px] leading-[1.6] text-bone-dim">{note.body} <HelpLink topic={note.topic} /></p>
            </motion.div>
          </AnimatePresence>
        </Panel>

        {kind !== "objects" && (
          <Panel fig="Fig. 09" title="Speaker array" className="shrink-0" bodyClass="p-3.5">
            <LayoutEditor />
          </Panel>
        )}

        <Panel fig="Fig. 07" title={kind === "objects" ? "Sources" : "Parameters"} className="shrink-0" bodyClass="p-3.5">
          <ModeControls />
        </Panel>

        <Panel fig="Fig. 08" title="Presets" className="shrink-0" bodyClass="p-3.5">
          <Presets />
        </Panel>
      </div>
    </div>
  );
}
