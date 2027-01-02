import { Headphones, Minus, Orbit as OrbitIcon, PencilLine, Plus, Route as PathIcon, X } from "lucide-react";
import { lazy, Suspense, useEffect, useLayoutEffect, useRef, useState } from "react";
import { Knob } from "../controls";
import { useWin, winOf } from "../hooks/useWin";
import { playheadOf, steer, useHasLane } from "../lib/ride";
import { degrees, drawn, heard, LISTENER, listenerAt, metres, OF_LISTENER, OF_PLACE, orbit, PLACE, placeAt, spin, stretchOf, wayOf, type Listener, type Place, type SpaceParam } from "../lib/space";
import { actions, notify, store, useStore } from "../lib/store";
import type { StudioDoc, StudioTrack } from "../lib/studio";
import { bridge } from "../services/audioBridge";
import { useControl } from "./Mixer";
import { Positions } from "./Positions";
import { Segmented, Switch } from "./ui";

const Scene = lazy(() => import("../visualizers/RoomScene3D"));

const colourOf = (t: StudioTrack) => t.colour ?? "#f0b84a";
const LISTENER_ID = "listener";
/** How many metres there are from the middle to the edge. */
const REACH = [3, 5, 10, 20, 50, 100];
type Spot = { x: number; y: number; z: number };
export interface RoomItem { id: string; name: string; colour: string; place: Place; way: Spot[]; picked: boolean; muted: boolean }

const round = (v: number) => Math.round(Math.max(-100, Math.min(100, v)) * 100) / 100;

/**
 * Moving something by hand, heard as it moves. A hand on a channel with automation writes its lanes; otherwise the place is set when
 * the hand lets go, as one step.
 */
function useMover(doc: StudioDoc) {
  const [held, setHeld] = useState<{ id: string; at: Spot } | null>(null);
  const last = useRef<{ id: string; at: Spot; params: string[] } | null>(null);
  const timer = useRef(0);
  const trackOf = (id: string) => (id === LISTENER_ID ? doc.tracks.find((t) => t.kind === "master") : doc.tracks.find((t) => t.id === id));
  const end = async () => {
    window.clearTimeout(timer.current);
    const l = last.current;
    last.current = null;
    const t = l && trackOf(l.id);
    if (!l || !t) return setHeld(null);
    const now = store.get().studio;
    if (l.id === LISTENER_ID) await actions.studioOp({ op: "setListener", listener: { ...LISTENER, ...now?.listener, ...l.at } });
    else await actions.studioOp({ op: "setPlace", id: l.id, place: { ...PLACE, ...now?.tracks.find((x) => x.id === l.id)?.place, ...l.at } });
    for (const q of l.params) void bridge.studioRide(t.id, q, null).catch(() => {});
    if (!last.current) setHeld(null);
  };
  /** `settle`: there is no release to wait for, as with the keys. */
  const move = (id: string, to: Partial<Spot>, settle = false) => {
    const t = trackOf(id);
    if (!t) return;
    const s = store.get(), group = id === LISTENER_ID ? "listener" : "space";
    const axes = (Object.keys(to) as (keyof Spot)[]).map((k) => ({ k, param: `${group}.${k}`, value: round(to[k]!) }));
    const laned = axes.filter((a) => doc.automation.some((l) => l.target.track === t.id && l.target.param === a.param && l.points.length));
    if (laned.length && s.autoMode === "read") { steer(t.id, laned[0].param, laned[0].value); return; }
    // all or none: a move that is recorded is recorded whole
    const taken = axes.filter((a) => steer(t.id, a.param, a.value));
    const rest = axes.filter((a) => !taken.includes(a));
    if (!rest.length) return;
    const frame = playheadOf(s), now = id === LISTENER_ID ? listenerAt(doc, frame) : placeAt(doc, t, frame);
    const at = { x: now.x, y: now.y, z: now.z, ...(last.current?.id === id ? last.current.at : {}), ...Object.fromEntries(rest.map((a) => [a.k, a.value])) };
    for (const a of rest) void bridge.studioRide(t.id, a.param, a.value).catch(() => {});
    last.current = { id, at, params: [...new Set([...(last.current?.id === id ? last.current.params : []), ...rest.map((a) => a.param)])] };
    setHeld({ id, at });
    window.clearTimeout(timer.current);
    if (settle) timer.current = window.setTimeout(() => void end(), 450);
  };
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return { held, move, end: () => void end() };
}

interface PlanProps {
  side: "above" | "front"; reach: number; items: RoomItem[]; listener: Listener; listenerPicked: boolean; drawing: string | null;
  onPick: (id: string | null) => void; onMove: (id: string, to: Partial<Spot>, settle?: boolean) => void; onEnd: () => void;
  onDrawn: (id: string, hand: { at: number; x: number; y: number }[]) => void; onReach: (by: number) => void;
}

/** The room in metres, from above or as the listener faces it. Everything in it is dragged to where it should be. */
function Plan({ side, reach, items, listener, listenerPicked, drawing, onPick, onMove, onEnd, onDrawn, onReach }: PlanProps) {
  const box = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: 600, h: 400, top: 400 });
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    // both plans are drawn to one scale, so what is under something is the same thing
    const top = el.parentElement?.firstElementChild ?? el;
    const read = () => setSize({ w: el.clientWidth || 600, h: el.clientHeight || 400, top: top.clientHeight || 400 });
    read();
    const ro = new (winOf(el).ResizeObserver)(read);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const above = side === "above";
  const scale = (Math.min(size.w, size.top) / 2 - 22) / reach;
  const cx = size.w / 2, cy = size.h / 2;
  const px = (p: Spot) => [cx + p.x * scale, cy - (above ? p.y : p.z) * scale] as const;
  const drag = useRef<{ id: string; dx: number; dy: number } | null>(null);
  const hand = useRef<{ at: number; x: number; y: number }[]>([]);
  const [line, setLine] = useState("");
  const spot = (e: React.PointerEvent) => { const r = box.current!.getBoundingClientRect(); return { x: (e.clientX - r.left - cx) / scale, v: (cy - (e.clientY - r.top)) / scale }; };
  const axis = above ? "y" : "z";

  const press = (e: React.PointerEvent, id: string, p: Spot) => {
    if (e.button !== 0 || drawing) return;
    e.stopPropagation();
    (e.currentTarget.closest("svg") as SVGSVGElement).setPointerCapture?.(e.pointerId);
    const at = spot(e);
    drag.current = { id, dx: p.x - at.x, dy: p[axis] - at.v };
    onPick(id);
  };
  const begin = (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    if (!drawing || !above) return onPick(null);
    e.currentTarget.setPointerCapture?.(e.pointerId);
    const at = spot(e);
    hand.current = [{ at: e.timeStamp, x: round(at.x), y: round(at.v) }];
  };
  const moving = (e: React.PointerEvent) => {
    const at = spot(e), d = drag.current;
    if (d) return onMove(d.id, { x: at.x + d.dx, [axis]: at.v + d.dy });
    if (!hand.current.length) return;
    hand.current.push({ at: e.timeStamp, x: round(at.x), y: round(at.v) });
    setLine(hand.current.map((h) => px({ ...h, z: 0 }).join()).join(" "));
  };
  const release = () => {
    if (drag.current) { drag.current = null; onEnd(); }
    const h = hand.current;
    hand.current = [];
    setLine("");
    if (drawing && h.length > 3) onDrawn(drawing, h);
  };
  const keys = (e: React.KeyboardEvent, id: string, p: Spot) => {
    const by = e.shiftKey ? 1 : 0.1;
    const to: Record<string, Partial<Spot>> = {
      ArrowLeft: { x: p.x - by }, ArrowRight: { x: p.x + by }, ArrowUp: { [axis]: p[axis] + by }, ArrowDown: { [axis]: p[axis] - by }, PageUp: { z: p.z + by }, PageDown: { z: p.z - by },
    };
    // Space stays the key that plays, also right after something was dragged
    if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); onPick(id); }
    else if (to[e.key]) { e.preventDefault(); e.stopPropagation(); onPick(id); onMove(id, to[e.key], true); }
  };
  const rings = [0.25, 0.5, 0.75, 1].map((k) => k * reach);
  const [lx, ly] = px(listener);
  return (
    <div ref={box} className="rm-plan" data-drawing={!!drawing && above} onWheel={(e) => onReach(e.deltaY > 0 ? 1 : -1)}>
      <svg width={size.w} height={size.h} role="group" aria-label={above ? "The room from above" : "The room from behind, with its height"} onPointerDown={begin} onPointerMove={moving} onPointerUp={release} onPointerCancel={release}>
        {above
          ? rings.map((r) => <g key={r}><circle cx={cx} cy={cy} r={r * scale} className="rm-ring" /><text x={cx + 5} y={cy + r * scale - 4} className="rm-scale">{Number(r.toFixed(2))} m</text></g>)
          : rings.flatMap((r) => [-r, r]).filter((v) => Math.abs(v * scale) < cy).map((v) => <g key={v}><line x1={0} x2={size.w} y1={cy - v * scale} y2={cy - v * scale} className="rm-ring" /><text x={6} y={cy - v * scale - 4} className="rm-scale">{metres(v)}</text></g>)}
        <line x1={cx} x2={cx} y1={0} y2={size.h} className="rm-axis" /><line x1={0} x2={size.w} y1={cy} y2={cy} className="rm-axis" />
        {above && <text x={cx} y={13} textAnchor="middle" className="rm-front">Front</text>}
        {!above && <text x={size.w - 6} y={13} textAnchor="end" className="rm-front">Height</text>}
        {items.filter((i) => i.way.length > 1).map((i) => <polyline key={i.id} points={i.way.map((p) => px(p).join()).join(" ")} className="rm-way" data-picked={i.picked} style={{ stroke: i.colour }} />)}
        {line && <polyline points={line} className="rm-hand" />}
        <g
          className="rm-you" data-picked={listenerPicked} role="button" tabIndex={0} aria-pressed={listenerPicked} aria-label={`Listener, ${metres(listener.x)} across, ${metres(listener.y)} ahead`}
          transform={`translate(${lx} ${ly})${above ? ` rotate(${listener.yaw})` : ""}`} onPointerDown={(e) => press(e, LISTENER_ID, listener)} onKeyDown={(e) => keys(e, LISTENER_ID, listener)}
        >
          <circle r={18} className="rm-hit" />
          {above && <path d="M-5 -11 L0 -18 L5 -11 Z" />}
          <ellipse rx={9} ry={11} /><ellipse cx={-10} rx={2.4} ry={4.5} /><ellipse cx={10} rx={2.4} ry={4.5} />
        </g>
        {items.map((i) => {
          const [x, y] = px(i.place), size = Math.max(0, (i.place.size / 2) * scale);
          return (
            <g
              key={i.id} className="rm-obj" data-picked={i.picked} data-muted={i.muted} role="button" tabIndex={0} aria-pressed={i.picked} aria-label={`${i.name}, ${metres(i.place.x)} across, ${metres(i.place.y)} ahead, ${metres(i.place.z)} up`}
              transform={`translate(${x} ${y})`} style={{ ["--track" as string]: i.colour }} onPointerDown={(e) => press(e, i.id, i.place)} onKeyDown={(e) => keys(e, i.id, i.place)}
            >
              {size > 10 && <circle r={size} className="rm-size" />}
              {above && i.place.directivity > 0 && <path d="M-5 -12 L0 -21 L5 -12" className="rm-facing" transform={`rotate(${i.place.facing})`} />}
              <circle r={9} /><text y={24} textAnchor="middle">{i.name}</text>
            </g>
          );
        })}
      </svg>
    </div>
  );
}

/** A knob of a place or of the listener: it follows its lane and records the hand, like every other control. */
function SpaceKnob({ t, q, value, commit, tight }: { t: StudioTrack; q: SpaceParam; value: number; commit: (v: number) => void; tight?: boolean }) {
  const [v, set] = useControl(t, q.name, value, commit), lane = useHasLane(t.id, q.name);
  const low = Math.min(q.low, Math.floor(v)), high = Math.max(q.high, Math.ceil(v));
  return <Knob label={q.label} value={v} min={low} max={high} step={q.step} defaultValue={q.name === "space.facing" ? 180 : q.name === "space.y" ? 2 : 0} bipolar={q.low < 0} size={tight ? 38 : 46} format={q.format} tone={lane ? "amber" : undefined} onChange={set} />;
}

const clock = (f: number, doc: StudioDoc) => { const s = f / doc.sampleRate; return `${Math.floor(s / 60)}:${(s % 60).toFixed(1).padStart(4, "0")}`; };

function PathTools({ doc, t, drawing, setDrawing }: { doc: StudioDoc; t: StudioTrack; drawing: boolean; setDrawing: (on: boolean) => void }) {
  const [secs, setSecs] = useState(8), [clockwise, setClockwise] = useState(true), [rise, setRise] = useState(0);
  const [from, to] = stretchOf(doc);
  const lanes = doc.automation.filter((l) => l.target.track === t.id && /^space\.[xyz]$/.test(l.target.param));
  return (
    <section className="rm-group" aria-label="Path">
      <h3>Path <span className="num">{clock(from, doc)} to {clock(to, doc)}</span></h3>
      <div className="rm-knobs">
        <Knob label="One turn" value={secs} min={0.5} max={60} step={0.5} taper="log" defaultValue={8} size={38} format={(v) => `${v.toFixed(1)} s`} onChange={setSecs} />
        <Knob label="Rise" value={rise} min={-10} max={10} step={0.1} defaultValue={0} bipolar size={38} format={metres} onChange={setRise} />
        <Segmented id="orbit-way" value={clockwise ? "right" : "left"} onChange={(v) => setClockwise(v === "right")} options={[{ value: "left", label: "Left", hint: "Anticlockwise seen from above" }, { value: "right", label: "Right", hint: "Clockwise seen from above" }]} />
      </div>
      <div className="rm-keys">
        <button type="button" className="btn btn-sm" title="Circle the middle at the distance it has now" onClick={() => void actions.studioOp({ op: "lanes", lanes: orbit(doc, t, from, to, { secs, clockwise, rise }) })}><OrbitIcon size={12} aria-hidden /> Orbit</button>
        <button type="button" className="btn btn-sm" aria-pressed={drawing} title="Draw the way it goes on the plan" onClick={() => setDrawing(!drawing)}><PencilLine size={12} aria-hidden /> Draw</button>
        <button type="button" className="btn btn-sm" disabled={!lanes.length} title="Take the path away" onClick={() => void actions.studioOp({ op: "lanes", lanes: lanes.map((l) => ({ ...l.target, points: [] })) })}><X size={12} aria-hidden /> Clear</button>
      </div>
      {!doc.loopRange && <p className="rm-note">Set a loop range to make a path for that stretch only.</p>}
    </section>
  );
}

function ObjectPanel({ doc, t, drawing, setDrawing }: { doc: StudioDoc; t: StudioTrack; drawing: boolean; setDrawing: (on: boolean) => void }) {
  const p = { ...PLACE, ...t.place };
  const set = (patch: Partial<Place>) => void actions.studioOp({ op: "setPlace", id: t.id, place: { ...PLACE, ...store.get().studio?.tracks.find((x) => x.id === t.id)?.place, ...patch } });
  const knob = (q: SpaceParam, tight = false) => { const k = q.name.slice(6) as "x"; return <SpaceKnob key={q.name} t={t} q={q} value={p[k]} commit={(v) => set({ [k]: v })} tight={tight} />; };
  const [rolloff, doppler] = [p.rolloff, p.doppler];
  return (
    <div className="rm-panel" aria-label={`Place of ${t.name}`}>
      <header style={{ ["--track" as string]: colourOf(t) }}><i aria-hidden /><b>{t.name}</b><button type="button" className="btn btn-sm" title="Play it in the stereo field again" onClick={() => void actions.studioOp({ op: "setPlace", id: t.id, place: null })}>Take out</button></header>
      <section className="rm-group" aria-label="Position"><h3>Position</h3><div className="rm-knobs">{OF_PLACE.slice(0, 3).map((q) => knob(q))}</div></section>
      <PathTools doc={doc} t={t} drawing={drawing} setDrawing={setDrawing} />
      <section className="rm-group" aria-label="Shape"><h3>Shape</h3><div className="rm-knobs" data-four>{OF_PLACE.slice(3).map((q) => knob(q, true))}</div></section>
      <section className="rm-group" aria-label="Distance">
        <h3>Distance</h3>
        <div className="rm-knobs">
          <Settled label="Falloff" value={rolloff} max={4} defaultValue={1} format={(v) => `${(v * 6).toFixed(1)} dB`} hint="How much quieter it gets each time the distance doubles" commit={(v) => set({ rolloff: v })} />
          <Settled label="Doppler" value={doppler} max={4} defaultValue={0} format={(v) => `${Math.round(v * 100)}%`} hint="How much its pitch changes as it comes and goes: 100% is as in air" commit={(v) => set({ doppler: v })} />
        </div>
        <Switch label="Air takes the highs over distance" on={p.air} onChange={(air) => set({ air })} />
        <Switch label="Stays with the head" hint="It keeps its side when the listener moves and turns" on={p.headLocked} onChange={(headLocked) => set({ headLocked })} />
      </section>
    </div>
  );
}

/** A knob without a lane, which sets its value when the hand rests. */
function Settled({ value, commit, ...k }: { label: string; value: number; max: number; defaultValue: number; format: (v: number) => string; hint: string; commit: (v: number) => void }) {
  const [local, setLocal] = useState<number | null>(null);
  const timer = useRef(0);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return <Knob {...k} min={0} step={0.05} size={38} value={local ?? value} onChange={(v) => { setLocal(v); window.clearTimeout(timer.current); timer.current = window.setTimeout(() => { commit(v); setLocal(null); }, 280); }} />;
}

/** The whole room turning around the listener. */
function Spin({ doc }: { doc: StudioDoc }) {
  const [secs, setSecs] = useState(16), [clockwise, setClockwise] = useState(true);
  const [from, to] = stretchOf(doc), lane = doc.automation.find((l) => l.target.param === "listener.yaw" && l.points.length);
  return (
    <section className="rm-group" aria-label="Turn the room">
      <h3>Turn the room <span className="num">{clock(from, doc)} to {clock(to, doc)}</span></h3>
      <div className="rm-knobs" data-two>
        <Knob label="One turn" value={secs} min={1} max={120} step={0.5} taper="log" defaultValue={16} size={38} format={(v) => `${v.toFixed(1)} s`} onChange={setSecs} />
        <Segmented id="spin-way" value={clockwise ? "right" : "left"} onChange={(v) => setClockwise(v === "right")} options={[{ value: "left", label: "Left", hint: "Anticlockwise seen from above" }, { value: "right", label: "Right", hint: "Clockwise seen from above" }]} />
      </div>
      <div className="rm-keys">
        <button type="button" className="btn btn-sm" title="Everything circles the listener, except what stays with the head" onClick={() => void actions.studioOp({ op: "lanes", lanes: spin(doc, from, to, { secs, clockwise }) })}><OrbitIcon size={12} aria-hidden /> Turn</button>
        <button type="button" className="btn btn-sm" disabled={!lane} title="Take the turn away" onClick={() => lane && void actions.studioOp({ op: "lanes", lanes: [{ ...lane.target, points: [] }] })}><X size={12} aria-hidden /> Clear</button>
      </div>
    </section>
  );
}

function ListenerPanel({ doc }: { doc: StudioDoc }) {
  const l = { ...LISTENER, ...doc.listener }, master = doc.tracks.find((t) => t.kind === "master");
  if (!master) return null;
  const set = (patch: Partial<Listener>) => void actions.studioOp({ op: "setListener", listener: { ...LISTENER, ...store.get().studio?.listener, ...patch } });
  const lanes = doc.automation.filter((x) => x.target.param.startsWith("listener."));
  const still = lanes.length === 0 && OF_LISTENER.every((q) => l[q.name.slice(9) as "x"] === 0);
  return (
    <div className="rm-panel" aria-label="Listener">
      <header><Headphones size={14} aria-hidden /><b>Listener</b><button type="button" className="btn btn-sm" disabled={still} onClick={() => void (async () => { if (lanes.length) await actions.studioOp({ op: "lanes", lanes: lanes.map((x) => ({ ...x.target, points: [] })) }); set(LISTENER); })()}>Back to the middle</button></header>
      {[["Position", OF_LISTENER.slice(0, 3)], ["Head", OF_LISTENER.slice(3)]].map(([name, list]) => (
        <section key={name as string} className="rm-group" aria-label={name as string}><h3>{name as string}</h3><div className="rm-knobs">
          {(list as SpaceParam[]).map((q) => { const k = q.name.slice(9) as "x"; return <SpaceKnob key={q.name} t={master} q={q} value={l[k]} commit={(v) => set({ [k]: v })} />; })}
        </div></section>
      ))}
      <Spin doc={doc} />
    </div>
  );
}

/** The room of the Studio: which channels are in it, where they are and how they move. */
export function Room({ doc }: { doc: StudioDoc }) {
  const win = useWin();
  const frame = useStore(playheadOf), rides = useStore((s) => s.rides);
  const [look, setLook] = useState<"plan" | "scene">("plan");
  const [picked, setPicked] = useState<string | null>(null);
  const [reachAt, setReachAt] = useState(1);
  const [drawing, setDrawing] = useState(false);
  const { held, move, end } = useMover(doc);
  const reach = REACH[reachAt], zoom = (by: number) => setReachAt((k) => Math.max(0, Math.min(REACH.length - 1, k + by)));
  const channels = doc.tracks.filter((t) => t.kind !== "master"), placed = channels.filter((t) => t.place);
  const at = <T extends Spot>(id: string, v: T): T => (held?.id === id ? { ...v, ...held.at } : v);
  const listener = at(LISTENER_ID, listenerAt(doc, frame, rides));
  const items: RoomItem[] = placed.map((t) => ({ id: t.id, name: t.name, colour: colourOf(t), place: at(t.id, placeAt(doc, t, frame, rides)), way: wayOf(doc, t), picked: picked === t.id, muted: t.mute }));
  const t = placed.find((x) => x.id === picked);
  useEffect(() => { if (!t) setDrawing(false); }, [t]);
  useEffect(() => {
    if (!drawing) return;
    const key = (e: KeyboardEvent) => { if (e.key === "Escape") setDrawing(false); };
    win.addEventListener("keydown", key);
    return () => win.removeEventListener("keydown", key);
  }, [drawing, win]);

  /** The first ones stand in an arc ahead, each beside the one before. */
  const put = (c: StudioTrack) => {
    const n = placed.length, a = ((n % 2 ? 1 : -1) * Math.ceil(n / 2) * 30 * Math.PI) / 180;
    void actions.studioOp({ op: "setPlace", id: c.id, place: { ...PLACE, x: round(2 * Math.sin(a)), y: round(2 * Math.cos(a)) } });
    setPicked(c.id);
  };
  const views = { reach, items, listener, listenerPicked: picked === LISTENER_ID, onPick: setPicked, onMove: move, onEnd: end };
  const plan = { ...views, drawing: drawing && t ? t.id : null, onReach: zoom, onDrawn: (id: string, hand: { at: number; x: number; y: number }[]) => {
    const c = doc.tracks.find((x) => x.id === id);
    setDrawing(false);
    if (!c) return;
    void actions.studioOp({ op: "lanes", lanes: drawn(doc, c, ...stretchOf(doc), hand) });
    notify(`${c.name} goes the way you drew`);
  } };
  return (
    <div className="rm">
      <aside className="rm-list" aria-label="Channels">
        <h3>In the room</h3>
        {channels.map((c) => {
          const i = items.find((x) => x.id === c.id), h = i && heard(i.place, listener);
          return (
            <div key={c.id} className="rm-row" data-picked={picked === c.id} style={{ ["--track" as string]: colourOf(c) }}>
              <button type="button" role="switch" aria-checked={!!i} aria-label={`${c.name} in the room`} title={i ? "Play it in the stereo field again" : "Put it in the room"} onClick={() => { if (i) void actions.studioOp({ op: "setPlace", id: c.id, place: null }); else put(c); }}><span className="toggle" data-on={!!i} /></button>
              <button type="button" className="rm-name" disabled={!i} onClick={() => setPicked(c.id)}>
                <b>{c.name}</b>
                <span className="num">{h ? `${degrees(h.azimuth)}  ${degrees(h.elevation)}  ${metres(h.distance)}` : "stereo"}</span>
              </button>
            </div>
          );
        })}
        <div className="rm-row" data-picked={picked === LISTENER_ID}><Headphones size={15} aria-hidden /><button type="button" className="rm-name" onClick={() => setPicked(LISTENER_ID)}><b>Listener</b><span className="num">{degrees(listener.yaw)}  {metres(Math.hypot(listener.x, listener.y, listener.z))}</span></button></div>
        <Positions doc={doc} />
      </aside>
      <div className="rm-field">
        <div className="rm-bar">
          <Segmented id="room-look" value={look} onChange={setLook} options={[{ value: "plan", label: "Plan", hint: "From above and from behind, in metres" }, { value: "scene", label: "3D", hint: "Walk around it" }]} />
          <div className="flex items-center gap-1" role="group" aria-label="How much of the room is shown">
            <button type="button" className="btn btn-ghost !h-[22px] !w-[22px] p-0" aria-label="Show more" disabled={reachAt === REACH.length - 1} onClick={() => zoom(1)}><Minus size={12} /></button>
            <span className="num w-[44px] text-center">{reach} m</span>
            <button type="button" className="btn btn-ghost !h-[22px] !w-[22px] p-0" aria-label="Show less" disabled={reachAt === 0} onClick={() => zoom(-1)}><Plus size={12} /></button>
          </div>
          <span className="rm-tip">{drawing ? "Draw the path on the plan. Its speed is the speed of your hand." : placed.length === 0 ? "Switch a channel on to put it in the room." : look === "scene" ? "Drag to move on the level, with Shift to move up and down." : "Drag to move. Play in Touch or Latch to record the move."}</span>
        </div>
        {look === "plan"
          ? <div className="rm-plans"><Plan side="above" {...plan} /><Plan side="front" {...plan} drawing={null} /></div>
          : <div className="rm-scene"><Suspense fallback={<div className="label grid h-full place-items-center">Loading…</div>}><Scene {...views} /></Suspense></div>}
      </div>
      {t ? <ObjectPanel key={t.id} doc={doc} t={t} drawing={drawing} setDrawing={(on) => { setDrawing(on); if (on) setLook("plan"); }} /> : picked === LISTENER_ID ? <ListenerPanel doc={doc} /> : (
        <div className="rm-panel rm-start">
          <PathIcon size={22} aria-hidden />
          <b>Sound around the listener</b>
          <p>A channel in the room is heard from where it stands: its side, its height and its distance. Choose one on the plan to shape it or to give it a path.</p>
          <p>Exports to headphones hear the room as you do. Exports to 5.1, 7.1, 7.1.4 or your own array send each channel to the speakers around it.</p>
        </div>
      )}
    </div>
  );
}
