// Object mode: place each channel of the file in 3D. A top-view pad for drag and arrow keys, exact sliders for the
// selected source, and a list of every source. All of it changes the live graph and the export identically.

import { useRef, useState } from "react";
import { azimuthFromPad, clamp, describePosition, objectNames, OBJECT_LIMITS, padPosition, wrapAzimuth, type ObjectsTarget } from "../lib/objects";
import { actions, useStore } from "../lib/store";
import { Segmented, Slider, Switch } from "./ui";

const VIEW = 1.25; // the pad is drawn from -VIEW to +VIEW so the rim and the labels fit

const fmtDeg = (v: number) => `${v > 0 ? "+" : ""}${v.toFixed(0)}°`;
const fmtDb = (v: number) => `${v > 0 ? "+" : ""}${v.toFixed(1)} dB`;

export function ObjectsEditor() {
  const mode = useStore((s) => s.mode);
  const hrtfOk = useStore((s) => s.hrtf?.available === true);
  const arrayIgnored = useStore((s) => s.layoutActive && s.layout !== null);
  const [selected, setSelected] = useState(0);
  const svg = useRef<SVGSVGElement>(null);
  const drag = useRef<number | null>(null);
  if (mode.kind !== "objects") return null;

  const objects = mode.objects;
  const names = objectNames(objects.length);
  const sel = Math.min(selected, objects.length - 1);
  const cur = objects[sel];

  const move = (i: number, clientX: number, clientY: number) => {
    const el = svg.current;
    const o = objects[i];
    if (!el || !o || o.lfe) return;
    const r = el.getBoundingClientRect();
    const x = ((clientX - r.left) / r.width) * 2 * VIEW - VIEW;
    const y = ((clientY - r.top) / r.height) * 2 * VIEW - VIEW;
    const radius = clamp(Math.hypot(x, y), 0, 1);
    // the pad shows the horizon at the rim and straight up at the centre; keep the side (above or below) the source is on
    const elevation = Math.round((1 - radius) * 90) * (o.elevation < 0 ? -1 : 1);
    actions.setObject(i, { azimuth: Math.round(azimuthFromPad(x, y)), elevation });
  };

  const onKey = (i: number, e: React.KeyboardEvent) => {
    const o = objects[i];
    if (!o || o.lfe) return;
    const step = e.shiftKey ? 1 : 5;
    const set = (patch: Partial<typeof o>) => { e.preventDefault(); actions.setObject(i, patch); };
    if (e.key === "ArrowLeft") set({ azimuth: wrapAzimuth(o.azimuth - step) });
    else if (e.key === "ArrowRight") set({ azimuth: wrapAzimuth(o.azimuth + step) });
    else if (e.key === "ArrowUp") set({ elevation: clamp(o.elevation + step, -90, 90) });
    else if (e.key === "ArrowDown") set({ elevation: clamp(o.elevation - step, -90, 90) });
    else if (e.key === "Home") set({ azimuth: 0, elevation: 0 });
    else if (e.key.toLowerCase() === "m") set({ mute: !o.mute });
  };

  return (
    <div className="flex flex-col gap-4">
      <div className="flex items-center justify-between gap-2">
        <span className="label-b">Render to</span>
        <Segmented<ObjectsTarget>
          id="objects-target" value={mode.target} onChange={actions.setObjectsTarget}
          options={[
            { value: "headphones", label: "Headphones", disabled: !hrtfOk, hint: hrtfOk ? "Each source through the HRTF" : "The HRTF runtime is not available" },
            { value: "5.1", label: "5.1" },
            { value: "7.1", label: "7.1" },
          ]}
        />
      </div>

      {arrayIgnored && (
        <p className="m-0 text-[11.5px] leading-[1.6] text-amber" role="status">
          Your custom speaker array is not used in Objects mode. Objects render to headphones or to standard 5.1 / 7.1. The array comes back when you leave this mode.
        </p>
      )}

      <svg
        ref={svg} viewBox={`${-VIEW} ${-VIEW} ${2 * VIEW} ${2 * VIEW}`} className="mx-auto aspect-square w-full max-w-[300px] touch-none select-none"
        role="group" aria-label="Source placement, top view. Front is at the top. Each dot is a source."
        onPointerMove={(e) => drag.current !== null && move(drag.current, e.clientX, e.clientY)}
        onPointerUp={() => (drag.current = null)} onPointerCancel={() => (drag.current = null)} onPointerLeave={() => (drag.current = null)}
      >
        {[1, 0.667, 0.333].map((r) => <circle key={r} r={r} className="fill-none stroke-rule-strong" strokeWidth={0.012} strokeDasharray={r === 1 ? undefined : "0.03 0.04"} />)}
        <path d="M0 -1 V1 M-1 0 H1" className="fill-none stroke-rule" strokeWidth={0.01} />
        <text y={-1.1} textAnchor="middle" className="fill-mute" fontSize={0.09} letterSpacing={0.02}>FRONT</text>
        <text y={1.18} textAnchor="middle" className="fill-mute" fontSize={0.09} letterSpacing={0.02}>BACK</text>
        <text x={-1.18} y={0.03} textAnchor="middle" className="fill-mute" fontSize={0.09}>L</text>
        <text x={1.18} y={0.03} textAnchor="middle" className="fill-mute" fontSize={0.09}>R</text>
        <circle r={0.06} className="fill-bone-dim" />
        <title>Rim is the horizon, the centre is straight up</title>
        {mode.listenerYaw !== 0 && (
          <path d="M0 0 L0 -0.22" className="fill-none stroke-bone-dim" strokeWidth={0.03} transform={`rotate(${mode.listenerYaw})`} aria-hidden="true" />
        )}
        {objects.map((o, i) => {
          if (o.lfe) return null;
          const p = padPosition(o.azimuth - mode.listenerYaw, o.elevation);
          const on = i === sel;
          return (
            <g
              key={i} transform={`translate(${p.x} ${p.y})`} tabIndex={0} role="slider" className="cursor-grab outline-none focus-visible:[&>circle:nth-child(2)]:stroke-bone"
              aria-label={`${names[i]}${o.mute ? ", muted" : ""}`} aria-valuemin={-180} aria-valuemax={180} aria-valuenow={Math.round(o.azimuth)} aria-valuetext={describePosition(o)}
              aria-keyshortcuts="ArrowLeft ArrowRight ArrowUp ArrowDown M"
              onFocus={() => setSelected(i)} onKeyDown={(e) => onKey(i, e)}
              onPointerDown={(e) => { e.preventDefault(); setSelected(i); drag.current = i; (e.currentTarget.ownerSVGElement as SVGSVGElement).setPointerCapture(e.pointerId); }}
            >
              <circle r={0.14} className="fill-transparent stroke-transparent" />
              <circle r={on ? 0.1 : 0.075} className={`${o.mute ? "fill-ink stroke-mute" : on ? "fill-signal stroke-signal" : "fill-oxide stroke-oxide"}`} strokeWidth={0.02} fillOpacity={o.mute ? 1 : 0.9} />
              <text y={0.03} textAnchor="middle" fontSize={0.085} className={on && !o.mute ? "fill-ink" : "fill-ink"} pointerEvents="none" aria-hidden="true">{i + 1}</text>
            </g>
          );
        })}
      </svg>
      <p className="label m-0 -mt-2 text-center leading-5">Drag a dot, or focus it and use the arrow keys (Shift for fine steps, M to mute)</p>

      <div className="hair-t flex flex-col gap-3 pt-3" aria-label={`Selected source: ${names[sel]}`}>
        <div className="flex items-center justify-between gap-2">
          <span className="display-i text-[17px] text-bone">{names[sel]}</span>
          <span className="label normal-case tracking-[0.04em]">{describePosition(cur)}</span>
        </div>
        {!cur.lfe && (
          <>
            <Slider label="Azimuth" value={cur.azimuth} min={OBJECT_LIMITS.azimuth[0]} max={OBJECT_LIMITS.azimuth[1]} step={1} defaultValue={0} format={fmtDeg} onChange={(v) => actions.setObject(sel, { azimuth: Math.round(v) })} hint="0° is straight ahead, positive is to the right" />
            <Slider label="Elevation" value={cur.elevation} min={OBJECT_LIMITS.elevation[0]} max={OBJECT_LIMITS.elevation[1]} step={1} defaultValue={0} format={fmtDeg} onChange={(v) => actions.setObject(sel, { elevation: Math.round(v) })} />
          </>
        )}
        <Slider label="Gain" value={cur.gainDb} min={OBJECT_LIMITS.gainDb[0]} max={OBJECT_LIMITS.gainDb[1]} step={0.5} defaultValue={0} format={fmtDb} onChange={(v) => actions.setObject(sel, { gainDb: v })} />
        <Switch label="Mute" on={cur.mute} onChange={(v) => actions.setObject(sel, { mute: v })} />
      </div>

      <ul className="hair-t m-0 flex list-none flex-col p-0 pt-2" aria-label="Sources">
        {objects.map((o, i) => (
          <li key={i}>
            <button
              type="button" aria-pressed={i === sel} onClick={() => setSelected(i)}
              className={`grid w-full cursor-pointer grid-cols-[22px_1fr_auto] items-baseline gap-2 border-0 px-1 py-[5px] text-left font-[inherit] transition-colors hover:bg-bone/5 ${i === sel ? "bg-signal/10" : "bg-transparent"}`}
            >
              <span className="fig">{String(i + 1).padStart(2, "0")}</span>
              <span className={`text-[12.5px] ${o.mute ? "text-mute line-through" : "text-bone"}`}>{names[i]}</span>
              <span className="num label normal-case tracking-[0.02em]">{o.lfe ? "LFE" : `${fmtDeg(o.azimuth)} · ${fmtDeg(o.elevation)}`}</span>
            </button>
          </li>
        ))}
      </ul>

      <div className="hair-t flex flex-col gap-3 pt-3">
        <Slider label="Listener turn" value={mode.listenerYaw} min={-180} max={180} step={1} defaultValue={0} format={fmtDeg} onChange={(v) => actions.setListenerYaw(Math.round(v))} hint="Turn your head: every source swings the opposite way" />
        <button type="button" className="btn self-start" onClick={() => actions.resetObjects()}>Reset to the file's layout</button>
      </div>
    </div>
  );
}
