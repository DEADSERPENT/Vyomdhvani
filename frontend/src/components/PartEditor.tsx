// The editor of a part: its pattern on a step grid, and the sounds that play it. A change is heard and drawn at once here; the session
// gets it when the hand rests, as one step in the history.

import { ChevronsRight, FileAudio, Play, Plus, Square, Trash2 } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { BypassSwitch, Knob, NumericField } from "../controls";
import { useDpr } from "../hooks/useDpr";
import { showSetting, stepOf } from "../lib/effects";
import {
  doubled, dropNote, instrumentLayout, instrumentOf, INSTRUMENT_GROUPS, layerName, layerValue, MAX_LAYERS, MAX_REPEATS, MAX_STEPS, MAX_ZONES, newLayer, noteAt, noteName, parseNote,
  putNote, rowsOf, soundInUse, SOUND_PRESETS, STARTERS, withLayerValue, withSteps, zonesFor, type Layer, type Note, type Pattern, type Recipe, type Row, type Zone,
} from "../lib/instruments";
import { actions, useStore } from "../lib/store";
import { mediaName, type StudioClip, type StudioDoc, type StudioTrack } from "../lib/studio";
import { bridge } from "../services/audioBridge";
import { Pop } from "./Groups";

/** The name of a recording: by its place in the session, or by its path while it has none. */
const namer = (doc: StudioDoc) => (id: string) => mediaName(doc.media.find((m) => m.id === id) ?? { id, path: id });

/** The instruments that are made of recordings. */
const PLAYS_FILES = ["sampler", "grains"];

export type PartView = "pattern" | "sound";

const STEP_KINDS = [{ n: 1, label: "Beats" }, { n: 2, label: "1/8" }, { n: 3, label: "1/8 triplets" }, { n: 4, label: "1/16" }, { n: 6, label: "1/16 triplets" }, { n: 8, label: "1/32" }];

/** The note names are typed as names. */
function NoteField({ label, value, onCommit }: { label: string; value: number; onCommit: (v: number) => void }) {
  return (
    <input
      key={value} className="field num pt-note" defaultValue={noteName(value)} aria-label={label} title={`${label}: a note such as C4 or F♯2`}
      onBlur={(e) => { const p = parseNote(e.target.value); if (p === null || p === value) e.target.value = noteName(value); else onCommit(p); }}
      onKeyDown={(e) => { if (e.key === "Enter") e.currentTarget.blur(); }}
    />
  );
}

const HEAD = 104, RULER = 16;

/** The steps of a pattern across, its notes or sounds down. Click to add or remove, drag to move, drag the end of a note to lengthen it. */
function Grid({ recipe, rows, kit, onChange, onHear, at }: { recipe: Recipe; rows: Row[]; kit: boolean; onChange: (p: Pattern, now?: boolean) => void; onHear: (pitch: number, velocity: number) => void; at: number | null }) {
  const p = recipe.pattern;
  const box = useRef<HTMLDivElement>(null), cv = useRef<HTMLCanvasElement>(null), vel = useRef<HTMLCanvasElement>(null);
  const [view, setView] = useState({ w: 800, h: 200 });
  const [cur, setCur] = useState<{ step: number; row: number }>({ step: 0, row: 0 });
  const [focused, setFocused] = useState(false);
  const rowH = kit ? Math.max(20, Math.min(30, Math.floor((view.h - RULER) / rows.length))) : 15;
  const cw = Math.max(16, (view.w - HEAD) / p.steps);
  const W = Math.max(view.w, HEAD + cw * p.steps), H = RULER + rows.length * rowH;
  const rowOf = useMemo(() => new Map(rows.map((r, i) => [r.pitch, i])), [rows]);
  const row = Math.min(cur.row, rows.length - 1), step = Math.min(cur.step, p.steps - 1);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setView({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    setView({ w: el.clientWidth, h: el.clientHeight });
    return () => ro.disconnect();
  }, []);

  // a keyboard opens where its notes are
  const placed = useRef(false);
  useEffect(() => {
    const el = box.current;
    if (!el || placed.current || kit || el.clientHeight < 40) return;
    placed.current = true;
    const used = p.notes.map((n) => rowOf.get(n.pitch) ?? 0);
    const mid = used.length ? (Math.min(...used) + Math.max(...used)) / 2 : rowOf.get(60) ?? 0;
    el.scrollTop = RULER + mid * rowH - el.clientHeight / 2;
    setCur((c) => ({ ...c, row: Math.round(mid) }));
  }, [view, kit, rowOf, rowH, p.notes]);

  const dpr = useDpr();
  useLayoutEffect(() => {
    const prep = (c: HTMLCanvasElement | null, w: number, h: number) => {
      if (!c) return null;
      c.width = Math.round(w * dpr); c.height = Math.round(h * dpr);
      const ctx = c.getContext("2d");
      ctx?.setTransform(dpr, 0, 0, dpr, 0, 0);
      return ctx;
    };
    const perBar = p.perBeat * 4;
    const lines = (ctx: CanvasRenderingContext2D, top: number, h: number) => {
      for (let s = 0; s <= p.steps; s++) {
        ctx.fillStyle = s % perBar === 0 ? "#4b463d" : s % p.perBeat === 0 ? "#35312a" : "#211f1a";
        ctx.fillRect(Math.round(HEAD + s * cw), top, 1, h);
      }
    };
    const ctx = prep(cv.current, W, H);
    if (ctx) {
      ctx.fillStyle = "#0f0e0c"; ctx.fillRect(0, 0, W, H);
      rows.forEach((r, i) => {
        const y = RULER + i * rowH;
        ctx.fillStyle = r.black ? "#12110e" : kit && i % 2 ? "#14130f" : "#181612"; ctx.fillRect(HEAD, y, W - HEAD, rowH - 1);
        ctx.fillStyle = r.black ? "#0d0c0a" : "#26231d"; ctx.fillRect(0, y, HEAD - 1, rowH - 1);
        if (kit || r.pitch % 12 === 0) { ctx.fillStyle = "#d9d2c1"; ctx.font = `${kit ? 12 : 10.5}px 'Instrument Sans', sans-serif`; ctx.textBaseline = "middle"; ctx.fillText(r.label.length > 15 ? `${r.label.slice(0, 14)}…` : r.label, 9, y + rowH / 2); }
      });
      lines(ctx, 0, H);
      ctx.fillStyle = "#8c8576"; ctx.font = "9px 'Martian Mono Variable', monospace"; ctx.textBaseline = "middle";
      for (let s = 0; s < p.steps; s += p.perBeat) if (cw * p.perBeat > 26 || s % perBar === 0) ctx.fillText(`${Math.floor(s / perBar) + 1}.${(s % perBar) / p.perBeat + 1}`, HEAD + s * cw + 4, RULER / 2);
      for (const n of p.notes) {
        const i = rowOf.get(n.pitch);
        if (i === undefined) continue;
        const x = HEAD + n.step * cw + 1.5, y = RULER + i * rowH + 1.5, w = Math.max(4, n.length * cw - 2), h = rowH - 4;
        ctx.globalAlpha = 0.35 + 0.65 * n.velocity;
        ctx.fillStyle = "#ff5a36"; ctx.beginPath(); ctx.roundRect(x, y, w, h, 2); ctx.fill();
        ctx.globalAlpha = 1;
        if (w > 12) { ctx.fillStyle = "rgb(17 16 14 / .5)"; ctx.fillRect(x + w - 3.5, y + 3, 1.5, h - 6); }
      }
      if (focused) { ctx.strokeStyle = "#f0b84a"; ctx.lineWidth = 1.5; ctx.strokeRect(HEAD + step * cw + 1, RULER + row * rowH + 0.5, cw - 1, rowH - 2); }
    }
    const v = prep(vel.current, W, 44);
    if (v) {
      v.fillStyle = "#0f0e0c"; v.fillRect(0, 0, W, 44);
      v.fillStyle = "#8c8576"; v.font = "11px 'Instrument Sans', sans-serif"; v.textBaseline = "middle"; v.fillText("Strength", 9, 22);
      lines(v, 0, 44);
      for (const n of p.notes) { const h = Math.max(2, n.velocity * 40), x = HEAD + n.step * cw + 2; v.fillStyle = "#f0b84a"; v.fillRect(x, 43 - h, Math.max(3, Math.min(9, cw - 4)), h); }
    }
  }, [p, rows, rowOf, W, H, cw, rowH, kit, focused, row, step, dpr]);

  const cell = (e: { clientX: number; clientY: number }) => {
    const r = cv.current!.getBoundingClientRect();
    return { x: (e.clientX - r.left - HEAD) / cw, i: Math.floor((e.clientY - r.top - RULER) / rowH) };
  };
  const down = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (e.button !== 0) return;
    const { x, i } = cell(e);
    if (i < 0 || i >= rows.length) return;
    const pitch = rows[i].pitch;
    if (x < 0) { onHear(pitch, 0.8); return; }
    const s = Math.min(p.steps - 1, Math.floor(x));
    setCur({ step: s, row: i });
    const at = noteAt(p, s, pitch), had = at >= 0 ? p.notes[at] : null;
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    const without = had ? dropNote(p, at) : p;
    // the last quarter of a note takes hold of its end
    const end = had && (had.step + had.length - x) * cw < Math.min(9, had.length * cw * 0.35);
    let n: Note = had ?? { step: s, length: 1, pitch, velocity: 0.85 };
    let moved = !had;
    if (!had) { onChange(putNote(p, n)); onHear(pitch, n.velocity); }
    const move = (ev: PointerEvent) => {
      const c = cell(ev);
      let next: Note;
      if (!had || end) next = { ...n, length: Math.max(1, Math.min(p.steps - n.step, Math.ceil(c.x - n.step))) };
      else {
        const to = rows[Math.max(0, Math.min(rows.length - 1, c.i))].pitch;
        next = { ...n, step: Math.max(0, Math.min(p.steps - 1, had.step + Math.round(c.x - x))), pitch: to, length: had.length };
      }
      if (next.step === n.step && next.length === n.length && next.pitch === n.pitch) return;
      if (next.pitch !== n.pitch) onHear(next.pitch, next.velocity);
      moved = true;
      n = next;
      onChange(putNote(without, n));
    };
    const up = () => {
      el.removeEventListener("pointermove", move); el.removeEventListener("pointerup", up); el.removeEventListener("pointercancel", up);
      if (!moved) onChange(without);
    };
    el.addEventListener("pointermove", move); el.addEventListener("pointerup", up); el.addEventListener("pointercancel", up);
  };
  const onKey = (e: React.KeyboardEvent) => {
    const i = noteAt(p, step, rows[row].pitch), n = i >= 0 ? p.notes[i] : null;
    const go = (ds: number, dr: number) => {
      const r = Math.max(0, Math.min(rows.length - 1, row + dr));
      setCur({ step: Math.max(0, Math.min(p.steps - 1, step + ds)), row: r });
      const el = box.current, y = RULER + r * rowH;
      if (el) { if (y < el.scrollTop + RULER) el.scrollTop = y - RULER; else if (y + rowH > el.scrollTop + el.clientHeight) el.scrollTop = y + rowH - el.clientHeight; }
    };
    const k = e.key;
    if (n && e.shiftKey && (k === "ArrowRight" || k === "ArrowLeft")) onChange(putNote(dropNote(p, i), { ...n, length: Math.max(1, n.length + (k === "ArrowRight" ? 1 : -1)) }));
    else if (n && e.shiftKey && (k === "ArrowUp" || k === "ArrowDown")) onChange({ ...p, notes: p.notes.map((o, j) => (j === i ? { ...o, velocity: Math.max(0.05, Math.min(1, o.velocity + (k === "ArrowUp" ? 0.05 : -0.05))) } : o)) });
    else if (k === "ArrowRight") go(1, 0);
    else if (k === "ArrowLeft") go(-1, 0);
    else if (k === "ArrowUp") go(0, -1);
    else if (k === "ArrowDown") go(0, 1);
    else if (k === "Enter" || k === " ") { if (n) onChange(dropNote(p, i)); else { onChange(putNote(p, { step, length: 1, pitch: rows[row].pitch, velocity: 0.85 })); onHear(rows[row].pitch, 0.85); } }
    else if ((k === "Delete" || k === "Backspace") && n) onChange(dropNote(p, i));
    else return;
    e.preventDefault(); e.stopPropagation();
  };
  const strength = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (e.type === "pointerdown") e.currentTarget.setPointerCapture(e.pointerId);
    else if (!(e.buttons & 1)) return;
    const r = e.currentTarget.getBoundingClientRect();
    const s = Math.floor((e.clientX - r.left - HEAD) / cw), v = Math.max(0.05, Math.min(1, 1 - (e.clientY - r.top - 2) / 40));
    if (!p.notes.some((n) => Math.floor(n.step) === s)) return;
    onChange({ ...p, notes: p.notes.map((n) => (Math.floor(n.step) === s ? { ...n, velocity: Math.round(v * 100) / 100 } : n)) });
  };
  const here = noteAt(p, step, rows[row]?.pitch ?? 0);
  const low = useRef<HTMLDivElement>(null);
  return (
    <div className="pt-grid">
      <div ref={box} className="pt-scroll" onScroll={(e) => { if (low.current) low.current.scrollLeft = e.currentTarget.scrollLeft; }}>
        <div style={{ position: "relative", width: W, height: H }}>
          <canvas
            ref={cv} tabIndex={0} role="application" aria-roledescription="step grid" className="pt-canvas" style={{ width: W, height: H }}
            aria-label={`Pattern. ${rows[row]?.label}, step ${step + 1} of ${p.steps}${here >= 0 ? `: a note ${p.notes[here].length} step${p.notes[here].length === 1 ? "" : "s"} long, strength ${Math.round(p.notes[here].velocity * 100)}%` : ": empty"}. Arrows move, Enter adds or removes, Shift and arrows change length and strength.`}
            onPointerDown={down} onKeyDown={onKey} onFocus={(e) => setFocused(e.currentTarget.matches(":focus-visible"))} onBlur={() => setFocused(false)}
          />
          {at !== null && <i className="pt-now" style={{ transform: `translateX(${HEAD + at * cw}px)`, height: H }} aria-hidden />}
        </div>
      </div>
      <div ref={low} className="pt-vel" aria-hidden><canvas ref={vel} style={{ width: W, height: 44, display: "block" }} onPointerDown={strength} onPointerMove={strength} /></div>
    </div>
  );
}

/** Choose a sound by its instrument or by one of its presets. */
export function AddSound({ full, onAdd }: { full: boolean; onAdd: (l: Layer) => void }) {
  const [open, setOpen] = useState(false);
  const btn = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => setOpen(false), []);
  const add = (l: Layer) => { onAdd(l); close(); btn.current?.focus(); };
  return (
    <>
      <button ref={btn} type="button" className="btn btn-sm" aria-haspopup="dialog" aria-expanded={open} disabled={full} onClick={() => setOpen((v) => !v)}><Plus size={12} aria-hidden /> Add sound</button>
      {open && btn.current && (
        <Pop anchor={btn.current} label="Add a sound" onClose={close}>
          <div className="grp-list">
            {INSTRUMENT_GROUPS.map((g) => (
              <div key={g.name} role="group" aria-label={g.name}>
                <div className="pre-head">{g.name}</div>
                {g.kinds.map((e) => <div key={e.id} className="pre-row"><button type="button" className="pre-use" onClick={() => add(newLayer(e.id))}><b>{e.name}</b><span>{e.about}</span></button></div>)}
              </div>
            ))}
          </div>
        </Pop>
      )}
    </>
  );
}

/** Start a part: a sound with a pattern, at the playhead. */
export function AddPart({ doc, track }: { doc: StudioDoc; track: StudioTrack | null }) {
  const [open, setOpen] = useState(false);
  const btn = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => setOpen(false), []);
  const onto = track && track.kind === "audio" && !track.frozen ? track : null;
  return (
    <>
      <button ref={btn} type="button" className="btn btn-sm" aria-haspopup="dialog" aria-expanded={open} aria-label="Add a part" title="Add a part: a pattern played by instruments" onClick={() => setOpen((v) => !v)}><Plus size={11} aria-hidden /> Part</button>
      {open && btn.current && (
        <Pop anchor={btn.current} label="Add a part" onClose={close}>
          <div className="grp-list">
            {[...new Set(STARTERS.map((s) => s.group))].map((g) => (
              <div key={g} role="group" aria-label={g}>
                <div className="pre-head">{g}</div>
                {STARTERS.filter((s) => s.group === g).map((s) => (
                  <div key={s.name} className="pre-row"><button type="button" className="pre-use" onClick={() => { close(); void actions.studioPart({ recipe: { ...s.make(), bpm: doc.tempo[0]?.bpm ?? 120 }, at: actions.studioFrame(), track: onto?.id }); }}><b>{s.name}</b><span>{s.about}</span></button></div>
                ))}
              </div>
            ))}
          </div>
          <p className="pre-none">{onto ? `Goes on ${onto.name}, at the playhead` : "Goes on a new track, at the playhead"}</p>
        </Pop>
      )}
    </>
  );
}

/** The recordings of a layer, each with its notes, its strengths and its level. */
function Zones({ layer, name, onChange }: { layer: Layer; name: (id: string) => string; onChange: (l: Layer, now?: boolean) => void }) {
  const zones = layer.zones ?? [];
  const put = (i: number, z: Partial<Zone>) => onChange({ ...layer, zones: zones.map((o, k) => (k === i ? { ...o, ...z } : o)) }, true);
  const add = async () => { const files = await bridge.pickAudioFiles(); if (files.length) onChange({ ...layer, zones: [...zones, ...zonesFor(files, zones)] }, true); };
  return (
    <div className="pt-zones">
      <div className="flex items-center gap-2">
        <span className="cs-band-name flex-1">Recordings</span>
        <button type="button" className="btn btn-sm" disabled={zones.length >= MAX_ZONES} onClick={() => void add()}><FileAudio size={12} aria-hidden /> Add recordings</button>
      </div>
      {zones.length > 0 && (
        <div className="overflow-x-auto">
          <table className="tbl pt-ztable" aria-label="Recordings">
            <thead><tr><th>Recording</th><th>As recorded</th><th>From</th><th>To</th><th className="text-right">Softest %</th><th className="text-right">Loudest %</th><th className="text-right">Level dB</th><th><span className="sr-only">Remove</span></th></tr></thead>
            <tbody>
              {zones.map((z, i) => {
                const n = name(z.media);
                return (
                  <tr key={i}>
                    <td className="max-w-[180px] truncate text-bone" title={n}>{n}</td>
                    <td><NoteField label={`Note of ${n} as recorded`} value={z.root} onCommit={(root) => put(i, { root })} /></td>
                    <td><NoteField label={`Lowest note of ${n}`} value={z.low} onCommit={(low) => put(i, { low, high: Math.max(low, z.high) })} /></td>
                    <td><NoteField label={`Highest note of ${n}`} value={z.high} onCommit={(high) => put(i, { high, low: Math.min(high, z.low) })} /></td>
                    <td><NumericField label={`Softest strength of ${n}`} value={z.soft * 100} min={0} max={100} step={1} onCommit={(v) => put(i, { soft: v / 100, loud: Math.max(v / 100, z.loud) })} /></td>
                    <td><NumericField label={`Loudest strength of ${n}`} value={z.loud * 100} min={0} max={100} step={1} onCommit={(v) => put(i, { loud: v / 100, soft: Math.min(v / 100, z.soft) })} /></td>
                    <td><NumericField label={`Level of ${n}`} value={z.gainDb} min={-60} max={24} step={0.1} onCommit={(gainDb) => put(i, { gainDb })} /></td>
                    <td><button type="button" className="tl-x !opacity-100" aria-label={`Remove ${n}`} title="Remove the recording" onClick={() => onChange({ ...layer, zones: zones.filter((_, k) => k !== i) }, true)}><Trash2 size={12} /></button></td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

const db = (v: number) => `${v > 0 ? "+" : v < 0 ? "−" : ""}${Math.abs(v).toFixed(1)} dB`;
const side = (v: number) => (Math.abs(v) < 0.005 ? "C" : `${v < 0 ? "L" : "R"}${Math.round(Math.abs(v) * 100)}`);

function Sounds({ recipe, name, onChange, onHear }: { recipe: Recipe; name: (id: string) => string; onChange: (r: Recipe, now?: boolean) => void; onHear: (r: Recipe, pitch: number) => void }) {
  const [picked, setPicked] = useState(0);
  const at = Math.min(picked, recipe.layers.length - 1), l = recipe.layers[at];
  const put = (n: Layer, now = false) => onChange({ ...recipe, layers: recipe.layers.map((o, i) => (i === at ? n : o)) }, now);
  const e = l && instrumentOf(l.kind);
  const using = l ? soundInUse(l) : null;
  const hear = () => { if (!l) return; const z = l.zones?.[0]; onHear({ ...recipe, layers: [{ ...l, enabled: true }] }, z ? z.root : Math.max(l.low, Math.min(l.high, 60))); };
  return (
    <div className="pt-sounds">
      <div className="flex flex-wrap items-center gap-1.5">
        {recipe.layers.map((x, i) => {
          const n = layerName(x, name);
          return (
            <div key={i} className="fx-chip pt-chip" data-on={x.enabled} data-picked={i === at}>
              <button type="button" role="switch" aria-checked={x.enabled} aria-label={`${n}, sound ${i + 1}`} title={x.enabled ? "On. Click to silence it" : "Off. Click to hear it"} className="fx-lamp" onClick={() => onChange({ ...recipe, layers: recipe.layers.map((o, k) => (k === i ? { ...o, enabled: !o.enabled } : o)) }, true)}><span className={`led ${x.enabled ? "led-r" : ""}`} /></button>
              <button type="button" className="fx-name" aria-pressed={i === at} title="Show its settings" onClick={() => setPicked(i)}>{n}</button>
            </div>
          );
        })}
        <AddSound full={recipe.layers.length >= MAX_LAYERS} onAdd={(n) => { onChange({ ...recipe, layers: [...recipe.layers, n] }, true); setPicked(recipe.layers.length); }} />
      </div>
      {l && e && (
        <div className="fx-body mt-2" data-off={!l.enabled} role="group" aria-label={`${e.name} settings`}>
          <div className="fx-bar">
            <b>{e.name}</b>
            <span className="fx-about">{e.about}</span>
            <button type="button" className="btn btn-sm" onClick={hear}><Play size={11} aria-hidden /> Hear it</button>
            {SOUND_PRESETS[l.kind] && (
              <select className="field fx-pre" data-on={!!using} aria-label={`${e.name} presets`} value={using ? (using.changed ? "changed" : SOUND_PRESETS[l.kind].findIndex((p) => p.name === using.name)) : ""} onChange={(ev) => { const p = SOUND_PRESETS[l.kind][Number(ev.target.value)]; if (p) { const n = { ...l, preset: p.name, values: { ...p.values } }; put(n, true); } }}>
                <option value="" disabled>Presets</option>
                {using && (using.changed || !SOUND_PRESETS[l.kind].some((p) => p.name === using.name)) && <option value="changed" disabled>{using.name}{using.changed ? " · changed" : ""}</option>}
                {SOUND_PRESETS[l.kind].map((p, i) => <option key={p.name} value={i}>{p.name}</option>)}
              </select>
            )}
            <button type="button" className="btn btn-sm" disabled={!Object.keys(l.values ?? {}).length} onClick={() => put({ ...l, preset: null, values: {} }, true)}>Reset</button>
            <button type="button" className="tl-x !opacity-100" aria-label={`Remove ${layerName(l, name)}`} title="Remove the sound" disabled={recipe.layers.length < 2} onClick={() => { onChange({ ...recipe, layers: recipe.layers.filter((_, i) => i !== at) }, true); setPicked(Math.max(0, at - 1)); }}><Trash2 size={12} /></button>
            <BypassSwitch stage={e.name} active={l.enabled} label={l.enabled ? "On" : "Off"} onChange={(enabled) => put({ ...l, enabled }, true)} size="sm" />
          </div>
          <div className="fx-set">
            <div className="fx-block" role="group" aria-label="In the mix">
              <span className="cs-band-name">In the mix</span>
              <div className="cs-knobs">
                <Knob label="Gain" value={l.gainDb} min={-60} max={24} step={0.1} defaultValue={0} bipolar size={38} format={db} onChange={(gainDb) => put({ ...l, gainDb })} />
                <Knob label="Pan" value={l.pan} min={-1} max={1} step={0.01} defaultValue={0} bipolar size={38} format={side} onChange={(pan) => put({ ...l, pan })} />
                <Knob label="Transpose" value={l.transpose} min={-48} max={48} step={1} defaultValue={0} bipolar size={38} format={(v) => `${v > 0 ? "+" : v < 0 ? "−" : ""}${Math.abs(Math.round(v))} st`} onChange={(v) => put({ ...l, transpose: Math.round(v) })} />
                <div className="pt-range"><span className="cs-band-name">Notes</span><span><NoteField label="Lowest note it plays" value={l.low} onCommit={(low) => put({ ...l, low, high: Math.max(low, l.high) }, true)} /><NoteField label="Highest note it plays" value={l.high} onCommit={(high) => put({ ...l, high, low: Math.min(high, l.low) }, true)} /></span></div>
              </div>
            </div>
            {instrumentLayout(e).map((b) => (
              <div key={b.name} className="fx-block" role="group" aria-label={b.name ?? undefined}>
                <span className="cs-band-name">{b.name}</span>
                <div className="cs-knobs pt-knobs">
                  {b.items.map(({ s, label }) => {
                    const v = layerValue(l, s);
                    if (s.choices) return (
                      <label key={s.id} className="pt-pick"><span className="cs-band-name">{label}</span>
                        <select className="field" aria-label={`${b.name}: ${s.name}`} value={Math.round(v)} onChange={(ev) => put(withLayerValue(l, s, Number(ev.target.value)), true)}>{s.choices.map((c, i) => <option key={c} value={i}>{c}</option>)}</select>
                      </label>
                    );
                    return <Knob key={s.id} label={label} value={v} min={s.min} max={s.max} step={stepOf(s)} taper={s.log ? "log" : "linear"} defaultValue={s.default} bipolar={s.min < 0 && s.max > 0 && s.default === 0} size={38} format={(n) => showSetting(s, n)} onChange={(n) => put(withLayerValue(l, s, n))} />;
                  })}
                </div>
              </div>
            ))}
          </div>
          {PLAYS_FILES.includes(l.kind) && <Zones layer={l} name={name} onChange={put} />}
        </div>
      )}
    </div>
  );
}

/** How far into its pattern a clip is being played, in steps; null when the playhead is elsewhere. */
function useStep(doc: StudioDoc, clip: StudioClip, r: Recipe): number | null {
  const step = useStore((s) => {
    if (s.track?.path !== "Timeline" || s.status?.state !== "playing" || clip.reversed) return null;
    const f = s.status.positionSecs * doc.sampleRate - clip.start;
    if (f < 0 || f >= clip.length) return null;
    const at = ((f + clip.offset) / doc.sampleRate) * (r.bpm / 60) * r.pattern.perBeat;
    return at < r.pattern.steps * r.pattern.repeats ? Math.round((at % r.pattern.steps) * 20) / 20 : null;
  });
  return step;
}

export function PartEditor({ doc, clip, track, recipe: saved, view }: { doc: StudioDoc; clip: StudioClip; track: StudioTrack; recipe: Recipe; view: PartView }) {
  const [local, setLocal] = useState<Recipe | null>(null);
  const [alone, setAlone] = useState(false);
  const latest = useRef<Recipe | null>(null), timer = useRef(0), only = useRef(false), sending = useRef<Promise<unknown>>(Promise.resolve());
  only.current = alone;
  const r = local ?? saved;
  const flush = useRef(() => {});
  flush.current = () => {
    window.clearTimeout(timer.current);
    timer.current = 0;
    const recipe = latest.current;
    if (!recipe) return;
    // one at a time: a change made while the last is worked out waits for it
    sending.current = sending.current.then(async () => {
      if (latest.current !== recipe) return;
      const ok = await actions.studioPart({ clip: clip.id, alone: only.current, recipe });
      if (latest.current === recipe || !ok) { latest.current = null; setLocal(null); }
    });
  };
  const change = (n: Recipe, now = false) => {
    if (track.frozen) return;
    latest.current = n;
    setLocal(n);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => flush.current(), now ? 0 : 280);
  };
  useEffect(() => () => { if (timer.current) flush.current(); }, []);

  const name = useMemo(() => namer(doc), [doc]);
  const { rows, kit } = useMemo(() => rowsOf(r, name), [r, name]);
  const hear = (from: Recipe, pitch: number, velocity = 0.85) => void actions.audition(`note ${pitch}`, { kind: "note", recipe: from, pitch, velocity }, true);
  const setPattern = (pattern: Pattern, now = false) => change({ ...r, pattern }, now);
  const p = r.pattern;
  const uses = doc.tracks.flatMap((t) => t.clips).filter((c) => c.media === clip.media).length;
  const playing = useStore((s) => s.auditioning?.key === `part ${clip.id}`);
  const step = useStep(doc, clip, r);
  return (
    <div className="pt" data-frozen={!!track.frozen} data-testid="part-editor" inert={!!track.frozen}>
      <div className="pt-bar" role="toolbar" aria-label="Part">
        <button type="button" className="btn btn-sm" aria-pressed={playing} aria-label={playing ? "Stop the part" : "Play the part by itself"} title="Play the part by itself" onClick={() => void actions.audition(`part ${clip.id}`, { kind: "part", recipe: r })}>{playing ? <Square size={10} fill="currentColor" /> : <Play size={11} />}</button>
        <input
          key={saved.name} className="field pt-title" defaultValue={saved.name} aria-label="Name of the part" maxLength={64}
          onBlur={(e) => { const v = e.target.value.trim(); if (v && v !== r.name) change({ ...r, name: v }, true); else e.target.value = r.name; }} onKeyDown={(e) => { if (e.key === "Enter") e.currentTarget.blur(); }}
        />
        {view === "pattern" && (
          <>
            <label className="pt-lab">Steps<NumericField className="!w-[46px]" label="Steps in the pattern" value={p.steps} min={1} max={MAX_STEPS} step={1} onCommit={(v) => setPattern(withSteps(p, Math.round(v)), true)} /></label>
            <select className="field pt-small" aria-label="Length of a step" value={p.perBeat} onChange={(e) => setPattern({ ...p, perBeat: Number(e.target.value) }, true)}>
              {!STEP_KINDS.some((k) => k.n === p.perBeat) && <option value={p.perBeat}>{p.perBeat} per beat</option>}
              {STEP_KINDS.map((k) => <option key={k.n} value={k.n}>{k.label}</option>)}
            </select>
            <label className="pt-lab">Times<NumericField className="!w-[40px]" label="Times the pattern is played" value={p.repeats} min={1} max={MAX_REPEATS} step={1} onCommit={(v) => setPattern({ ...p, repeats: Math.round(v) }, true)} /></label>
            <label className="pt-lab">Swing<NumericField className="!w-[44px]" label="Swing, percent of a step" value={p.swing * 100} min={0} max={75} step={1} onCommit={(v) => setPattern({ ...p, swing: v / 100 }, true)} />%</label>
            <button type="button" className="btn btn-sm" disabled={p.steps * 2 > MAX_STEPS} title="Twice as long, with the second half a copy of the first" onClick={() => setPattern(doubled(p), true)}><ChevronsRight size={12} aria-hidden /> Double</button>
            <button type="button" className="btn btn-sm" disabled={!p.notes.length} onClick={() => setPattern({ ...p, notes: [] }, true)}>Clear</button>
          </>
        )}
        {uses > 1 && (
          <span className="pt-uses">
            <button type="button" className="tl-ms cs-cut" aria-pressed={alone} data-on={alone} title={alone ? "Changes are for this clip" : `Changes are for all ${uses} clips that play this part`} onClick={() => setAlone(!alone)}>Only this clip</button>
            <span>{alone ? `of ${uses}` : `Changes all ${uses} clips`}</span>
          </span>
        )}
      </div>
      {view === "pattern"
        ? <Grid recipe={r} rows={rows} kit={kit} onChange={setPattern} onHear={(pitch, velocity) => hear(r, pitch, velocity)} at={step} />
        : <Sounds recipe={r} name={name} onChange={change} onHear={hear} />}
    </div>
  );
}
