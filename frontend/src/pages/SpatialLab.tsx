import { InspectorPage, InspectorToggle, useInspector } from "../components/Inspector";
import { ObjectsEditor } from "../components/ObjectsEditor";
import { lazy, Suspense, useState } from "react";
import { Minus, Plus, RotateCcw, Save, Trash2 } from "lucide-react";
import { LayoutEditor } from "../components/LayoutEditor";
import { SpatialReadouts, useOutput } from "../components/SpatialReadouts";
import { cardOf, ModePanel } from "../components/spatial/ModePanel";
import { OriginalParams, useLiveStereo, type LiveStereo } from "../components/spatial/OriginalParams";
import { SpaceParams } from "../components/spatial/SpaceParams";
import { UpmixParams } from "../components/spatial/UpmixParams";
import { Segmented } from "../components/ui";
import { channelNames } from "../lib/format";
import { CHECK_LABEL, SCENE_LABEL, spaceParts } from "../lib/spatial";
import type { ModeKind } from "../services/types";
import { actions, useStore, soundOf } from "../lib/store";
import type { View } from "../visualizers/SpeakerScene3D";

// Three.js is only needed on this page: keep it out of the main bundle.
const SpeakerScene3D = lazy(() => import("../visualizers/SpeakerScene3D"));

function ModeControls({ live }: { live: LiveStereo }) {
  const mode = useStore((s) => s.mode);
  if (mode.kind === "objects") return <ObjectsEditor />;
  if (mode.kind === "space3d") return <SpaceParams mode={mode} />;
  if (mode.kind === "upmix" || mode.kind === "virtualSurround") return <UpmixParams mode={mode} />;
  return <OriginalParams live={live} />;
}

const KIND_LABEL: Record<ModeKind, string> = { bypass: "original", orbit: "3D, rotate", upmix: "5.1 / 7.1 upmix", binauralOrbit: "3D, rotate", virtualSurround: "upmix on headphones", objects: "3D workspace", space3d: "3D" };

function Presets() {
  const presets = useStore((s) => s.presets);
  const used = useStore((s) => s.used.spatial?.name);
  const changed = useStore((s) => !!s.used.spatial && s.used.spatial.as !== soundOf(s));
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
            <li key={p.name} className="hair-b flex items-center gap-2 py-[6px] last:border-0" aria-current={p.name === used || undefined} style={p.name === used ? { boxShadow: "inset 2px 0 0 var(--color-signal)", paddingLeft: 8 } : undefined}>
              <button type="button" className="min-w-0 flex-1 cursor-pointer border-0 bg-transparent p-0 text-left font-[inherit] text-bone hover:text-signal" onClick={() => void actions.loadPreset(p.name)} title="Load preset">
                <span className="block truncate text-[13px]">{p.name}</span>
                <span className="label block">{KIND_LABEL[p.modeKind]}{p.name === used && <b className="font-medium text-signal"> · {changed ? "in use, changed" : "in use"}</b>}</span>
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

/** The few facts about the mode that sit over the bottom of the field. */
function FieldFacts() {
  const mode = useStore((s) => s.mode);
  const monitor = useStore((s) => s.monitor);
  const custom = useStore((s) => (s.layoutActive ? s.layout : null));
  const playing = useStore((s) => s.status?.state === "playing");
  const peaks = useStore((s) => s.status?.peaksDb);
  const pct = (v: number) => `${(v * 100).toFixed(0)}%`;
  let title = "Original";
  let facts: [string, string][] = [["Layout", "Stereo"], ["Speakers", "2"], ["Angle", "±30°"], ["Processing", "None"]];
  if (mode.kind === "bypass" && monitor.check !== "off") facts = [["Layout", "Stereo"], ["Check", CHECK_LABEL[monitor.check]]];
  if (mode.kind === "space3d") {
    title = `3D, ${mode.motion === "rotate" ? "Rotate" : SCENE_LABEL[mode.scene]}`;
    facts = mode.motion === "rotate"
      ? [["One turn", `${mode.turnSecs.toFixed(1)} s`], ["Direction", mode.turnDir === "left" ? "Left" : "Right"]]
      : [["Parts", String(spaceParts(mode).length)], ["Width", `${mode.width.toFixed(0)}°`], ["Height", `${mode.height.toFixed(0)}°`], ["Room", mode.room === "dry" ? "Dry" : mode.room === "studio" ? "Studio" : "Hall"]];
  }
  if (mode.kind === "upmix" || mode.kind === "virtualSurround") {
    title = `Upmix ${mode.layout}`;
    const names = channelNames(mode.layout);
    const solo = names.findIndex((_, c) => monitor.solo & (1 << c));
    if (solo >= 0) facts = [["Solo", names[solo]], ["Output", String(solo + 1)], ["Level", mode.kind === "upmix" && playing ? `${(peaks?.[solo] ?? -120).toFixed(0)} dB` : "—"]];
    else facts = [["Centre", pct(mode.centreLevel)], ["Surround", pct(mode.surroundLevel)], ["Spread", pct(mode.decorrelation)], ["LFE", mode.kind === "upmix" && mode.lfe ? "On" : "Off"]];
    if (custom) facts = [["Layout", mode.layout], ["Your array", `${custom.speakers.length} speakers`]];
  }
  if (mode.kind === "objects") { title = "3D workspace"; facts = [["Sources", String(mode.objects.length)]]; }
  return (
    <div className="lcd pointer-events-auto flex items-center gap-2.5 px-3 py-1" role="group" aria-label="Mode summary">
      <span className="label-b">{title}</span>
      {facts.map(([k, v]) => <span key={k} className="cap hair-l whitespace-nowrap pl-2.5">{k} <span className="num text-bone">{v}</span></span>)}
    </div>
  );
}

const VIEW_KEYS: { value: View; label: string }[] = [
  { value: "perspective", label: "3D" }, { value: "top", label: "Top" }, { value: "front", label: "Front" },
  { value: "side", label: "Side" }, { value: "head", label: "Head" }, { value: "split", label: "Split" },
];

function Field({ ctl }: { ctl: ReturnType<typeof useInspector> }) {
  const [view, setView] = useState<View>("perspective");
  const [nonce, setNonce] = useState(0);
  const [waves, setWaves] = useState(true);
  const [labels, setLabels] = useState(true);
  const [spin, setSpin] = useState(false);
  const [zoom, setZoom] = useState(1);
  const check = useStore((s) => s.monitor.check);
  const output = useOutput();
  const go = (v: View) => { setView(v); setNonce((n) => n + 1); };
  const toggle = (on: boolean, set: (v: boolean) => void, text: string) => (
    <button type="button" className="btn btn-sm" aria-pressed={on} onClick={() => set(!on)}>{text}</button>
  );
  const step = (k: number) => { setZoom((z) => Math.max(0.5, Math.min(1.8, z * k))); setNonce((n) => n + 1); };
  const key = "btn btn-sm pointer-events-auto !min-w-[24px] !px-1.5";
  return (
    <section className="panel flex min-h-0 flex-1 flex-col">
      <header className="ph flex-wrap !h-auto min-h-[34px]">
        <h2>Listening field</h2>
        <div role="group" aria-label="Camera view"><Segmented id="field-view" value={view} onChange={go} options={VIEW_KEYS} /></div>
        <div className="ml-auto flex items-center gap-1.5">
          <InspectorToggle ctl={ctl} />
          <div className="flex gap-1" role="group" aria-label="Scene options">
            {toggle(waves, setWaves, "Waves")}
            {toggle(labels, setLabels, "Labels")}
            {toggle(spin, setSpin, "Rotate")}
          </div>
          <span className="chip border-signal text-signal">{output.badge}</span>
        </div>
      </header>
      <div className="panel-body relative min-h-0 flex-1">
        <Suspense fallback={<div className="label grid h-full place-items-center">Loading scene…</div>}>
          <SpeakerScene3D view={view} nonce={nonce} waves={waves} labels={labels} spin={spin} zoom={zoom} />
        </Suspense>
        {check !== "off" && (
          <p className="pointer-events-none absolute left-3 top-3 m-0 rounded-[4px] border border-amber-dim bg-amber-tint px-2.5 py-1 text-[11.5px] text-amber" role="status">
            Checking in {CHECK_LABEL[check].toLowerCase()}: what you hear is not the export
          </p>
        )}
        <div className="pointer-events-none absolute inset-x-3 bottom-3 flex items-end justify-between gap-2">
          <FieldFacts />
          <div className="flex gap-1" role="group" aria-label="Camera distance">
            <button type="button" className={key} onClick={() => { setZoom(1); go(view); }}>Fit</button>
            <button type="button" className={key} aria-label="Zoom out" onClick={() => step(1.18)}><Minus size={12} aria-hidden /></button>
            <button type="button" className={key} aria-label="Zoom in" onClick={() => step(1 / 1.18)}><Plus size={12} aria-hidden /></button>
            <button type="button" className={key} aria-label="Reset the view" onClick={() => { setZoom(1); setSpin(false); go("perspective"); }}><RotateCcw size={12} aria-hidden /></button>
          </div>
        </div>
      </div>
    </section>
  );
}

export default function SpatialLab() {
  const mode = useStore((s) => s.mode);
  const card = cardOf(mode);
  const workspace = mode.kind === "objects";
  const live = useLiveStereo();
  const ctl = useInspector(true);
  const [tab, setTab] = useState<"params" | "array" | "presets">("params");
  const shown = workspace && tab === "array" ? "params" : tab;
  const aside = (
    <>
      <ModePanel />
      <section className="panel flex min-h-0 flex-1 flex-col" data-card={card}>
        <header className="ph">
          <Segmented
            id="spatial-tab" value={shown} onChange={setTab}
            options={[
              { value: "params" as const, label: workspace ? "Sources" : "Parameters" },
              ...(!workspace ? [{ value: "array" as const, label: "Array" }] : []),
              { value: "presets" as const, label: "Presets" },
            ]}
          />
          {workspace && <button type="button" className="btn btn-sm ml-auto" onClick={() => actions.setModeKind("space3d")}>Back to scenes</button>}
        </header>
        <div className="panel-body min-h-0 flex-1 overflow-y-auto p-3">
          {shown === "params" && <ModeControls live={live} />}
          {shown === "array" && <LayoutEditor />}
          {shown === "presets" && <Presets />}
        </div>
      </section>
    </>
  );

  return (
    <InspectorPage ctl={ctl} aside={aside}>
      <div className="flex min-h-0 min-w-0 flex-col gap-2">
        <Field ctl={ctl} />
        <SpatialReadouts live={live} />
      </div>
    </InspectorPage>
  );
}
