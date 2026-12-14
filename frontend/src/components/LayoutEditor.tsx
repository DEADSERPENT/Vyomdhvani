import { useEffect, useState } from "react";
import { Download, Plus, Redo2, Timer, Trash2, Undo2, Upload } from "lucide-react";
import { checkLayout, channelCount, distanceDelays, PRESET_NAMES, suggestPosition, type LayoutSpeaker, type SpeakerKind } from "../lib/layout";
import { actions, useStore } from "../lib/store";
import { HelpLink, Switch } from "./ui";

/** A number box that commits on Enter or blur, so typing "-1" never snaps to a half-typed value. */
function NumField({ label, value, onCommit, step = 1, min, max, unit }: { label: string; value: number; onCommit: (v: number) => void; step?: number; min?: number; max?: number; unit?: string }) {
  const shown = (v: number) => String(+v.toFixed(3));
  const [text, setText] = useState(shown(value));
  useEffect(() => setText(shown(value)), [value]);
  const commit = () => {
    const n = parseFloat(text.replace(",", "."));
    if (!Number.isFinite(n)) return setText(shown(value));
    const v = Math.min(max ?? Infinity, Math.max(min ?? -Infinity, n));
    if (v !== value) onCommit(v);
    setText(shown(v));
  };
  return (
    <label className="flex flex-col gap-1">
      <span className="label">{label}{unit ? ` (${unit})` : ""}</span>
      <input
        className="field num w-full" inputMode="decimal" step={step} value={text} aria-label={label}
        onChange={(e) => setText(e.target.value)} onBlur={commit}
        onKeyDown={(e) => { if (e.key === "Enter") (e.target as HTMLInputElement).blur(); if (e.key === "Escape") setText(shown(value)); }}
      />
    </label>
  );
}

function Inspector({ sp }: { sp: LayoutSpeaker }) {
  const patch = (p: Partial<LayoutSpeaker>) => actions.layoutPatch(sp.id, p);
  const layout = useStore((s) => s.layout);
  // What this speaker's delay would be if every speaker's sound had to arrive together (speed of sound 343 m/s).
  const suggested = layout ? Math.round((distanceDelays(layout)[sp.id] ?? 0) * 100) / 100 : 0;
  return (
    <div className="flex flex-col gap-3 border border-rule p-3" aria-label={`Speaker ${sp.name}`}>
      <div className="grid grid-cols-2 gap-2">
        <label className="flex flex-col gap-1">
          <span className="label">Name</span>
          <input className="field w-full" aria-label="Speaker name" maxLength={24} value={sp.name} onChange={(e) => patch({ name: e.target.value })} />
        </label>
        <label className="flex flex-col gap-1">
          <span className="label">Role</span>
          <select className="field w-full" aria-label="Speaker role" value={sp.kind} onChange={(e) => patch({ kind: e.target.value as SpeakerKind })}>
            <option value="full">Full range</option>
            <option value="height">Height</option>
            <option value="sub">Subwoofer</option>
          </select>
        </label>
      </div>
      <fieldset className="m-0 min-w-0 border-0 p-0">
        <legend className="label-b mb-1 p-0">Position</legend>
        <div className="grid grid-cols-3 gap-2">
          <NumField label="Azimuth" unit="°" value={sp.azimuthDeg} min={-180} max={180} step={0.5} onCommit={(v) => patch({ azimuthDeg: v })} />
          <NumField label="Elevation" unit="°" value={sp.elevationDeg} min={-90} max={90} step={0.5} onCommit={(v) => patch({ elevationDeg: v })} />
          <NumField label="Distance" unit="m" value={sp.distanceM} min={0.1} max={50} step={0.1} onCommit={(v) => patch({ distanceM: v })} />
        </div>
      </fieldset>
      <fieldset className="m-0 min-w-0 border-0 p-0">
        <legend className="label-b mb-1 p-0">Routing</legend>
        <div className="grid grid-cols-3 gap-2">
          <NumField label="Channel" value={sp.output + 1} min={1} max={256} onCommit={(v) => patch({ output: Math.round(v) - 1 })} />
          <NumField label="Trim" unit="dB" value={sp.gainDb} min={-60} max={24} step={0.5} onCommit={(v) => patch({ gainDb: v })} />
          <NumField label="Delay" unit="ms" value={sp.delayMs} min={0} max={500} step={0.1} onCommit={(v) => patch({ delayMs: v })} />
        </div>
        <div className="mt-2 flex flex-wrap items-center gap-2">
          <button type="button" className="btn h-[26px] px-2" disabled={Math.abs(suggested - sp.delayMs) < 0.005} onClick={() => patch({ delayMs: suggested })} title="Delay so this speaker's sound arrives with the farthest speaker's (343 m/s)">
            <Timer size={11} /> Align delay · {suggested.toFixed(2)} ms
          </button>
          <button type="button" className="btn btn-ghost h-[26px] px-2" onClick={actions.layoutAlignByDistance} title="Do the same for every speaker">All speakers</button>
        </div>
      </fieldset>
      <div className="flex items-center justify-between">
        <Switch label="Mute" on={sp.mute} onChange={(v) => patch({ mute: v })} />
        <button type="button" className="btn" onClick={() => actions.layoutRemove(sp.id)}><Trash2 size={12} /> Remove</button>
      </div>
    </div>
  );
}

/**
 * Design a speaker array of any size: place speakers by dragging them in the 3D field or typing exact
 * values, assign each to an output channel, trim and delay it. The array renders on export.
 */
export function LayoutEditor() {
  const layout = useStore((s) => s.layout);
  const active = useStore((s) => s.layoutActive);
  const selectedId = useStore((s) => s.layoutSelected);
  const canUndo = useStore((s) => s.layoutPast.length > 0);
  const canRedo = useStore((s) => s.layoutFuture.length > 0);
  const bass = useStore((s) => s.layoutBass);
  const deviceChannels = useStore((s) => s.probe?.mixChannels);
  const [ringN, setRingN] = useState(16);

  const report = layout ? checkLayout(layout, deviceChannels) : null;
  const selected = layout?.speakers.find((s) => s.id === selectedId) ?? null;

  return (
    <div className="flex flex-col gap-3">
      <Switch label="Custom speaker array" on={active} onChange={(v) => actions.layoutSetActive(v)} hint="Design an array of any size. It renders on export." />
      {!active || !layout ? (
        <p className="m-0 text-[12.5px] leading-[1.6] text-bone-dim">Off: the standard layouts are used. <HelpLink topic="layout" /></p>
      ) : (
        <>
          <div className="flex flex-wrap items-center gap-2">
            <select className="field" aria-label="Load a preset layout" value="" onChange={(e) => e.target.value && actions.layoutUsePreset(e.target.value)}>
              <option value="">Preset…</option>
              {PRESET_NAMES.map((n) => <option key={n} value={n}>{n}</option>)}
            </select>
            <input className="field num w-[64px]" type="number" min={1} max={256} aria-label="Ring size" value={ringN} onChange={(e) => setRingN(Math.max(1, Math.min(256, Math.floor(Number(e.target.value) || 1))))} />
            <button type="button" className="btn" onClick={() => actions.layoutUseRing(ringN)}>Ring</button>
            <button type="button" className="btn" onClick={() => actions.layoutUseDome()}>Dome</button>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <button type="button" className="btn" onClick={() => actions.layoutAdd(suggestPosition(layout))}><Plus size={12} /> Add</button>
            <button type="button" className="btn" disabled={!canUndo} onClick={actions.layoutUndo} aria-label="Undo"><Undo2 size={12} /></button>
            <button type="button" className="btn" disabled={!canRedo} onClick={actions.layoutRedo} aria-label="Redo"><Redo2 size={12} /></button>
            <button type="button" className="btn" onClick={actions.layoutAlignByDistance} title="Delay each speaker so every speaker's sound arrives together"><Timer size={12} /> Align</button>
            <button type="button" className="btn" onClick={() => void actions.layoutImportFile()}><Upload size={12} /> Open</button>
            <button type="button" className="btn" onClick={() => void actions.layoutExportFile()}><Download size={12} /> Save</button>
          </div>

          <div className="max-h-[170px] overflow-y-auto border border-rule" role="region" aria-label="Speakers (scrollable list)" tabIndex={0}>
            <table className="tbl w-full" aria-label="Speakers">
              <thead>
                <tr><th>Name</th><th>Az</th><th>El</th><th>m</th><th>Out</th></tr>
              </thead>
              <tbody>
                {layout.speakers.map((s) => (
                  <tr
                    key={s.id} aria-selected={s.id === selectedId} onClick={() => actions.layoutSelect(s.id === selectedId ? null : s.id)}
                    className={`cursor-pointer ${s.id === selectedId ? "bg-signal/10" : "hover:bg-bone/5"} ${s.mute ? "opacity-50" : ""}`}
                  >
                    <td className={s.kind === "sub" ? "text-amber" : "text-bone"}>{s.name}</td>
                    <td className="num">{s.kind === "sub" ? "—" : s.azimuthDeg.toFixed(0)}</td>
                    <td className="num">{s.kind === "sub" ? "—" : s.elevationDeg.toFixed(0)}</td>
                    <td className="num">{s.distanceM.toFixed(1)}</td>
                    <td className="num">{s.output + 1}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <p className="label m-0 normal-case tracking-[0.03em]">{layout.speakers.length} speakers · {channelCount(layout)} output channels · drag a speaker in the field to move it</p>

          {selected && <Inspector sp={selected} />}

          <Switch label="Bass management" on={bass} onChange={actions.setLayoutBass} hint="Send the low end to the subwoofers and high-pass the main speakers" />

          {report && (report.errors.length > 0 || report.warnings.length > 0) && (
            <ul className="m-0 flex list-none flex-col gap-1 p-0 text-[12px] leading-[1.5]" aria-label="Layout checks">
              {report.errors.map((e) => <li key={e} className="text-signal">{e}</li>)}
              {report.warnings.slice(0, 4).map((w) => <li key={w} className="text-amber">{w}</li>)}
              {report.warnings.length > 4 && <li className="text-mute">and {report.warnings.length - 4} more</li>}
            </ul>
          )}
          <p className="m-0 text-[12.5px] text-bone-dim">Renders on export. <HelpLink topic="layout" /></p>
        </>
      )}
    </div>
  );
}
