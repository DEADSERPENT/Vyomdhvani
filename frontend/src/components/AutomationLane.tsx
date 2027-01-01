// One automation lane of a channel: the curve of one of its settings over the work, edited by the pointer.
// Click on empty space adds a point, drag moves it, double-click removes it. The point last touched is the selected one: its shape is how
// the curve leaves it. The engine plays exactly this curve.
import { Eraser, Plus, X } from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { useDpr } from "../hooks/useDpr";
import { autoParams, laneV, laneY } from "../lib/automation";
import { actions } from "../lib/store";
import { laneValue, type LaneParam, type LanePoint, type StudioDoc, type StudioTrack } from "../lib/studio";

export const AUTO_H = 64;
const PAD = 7;
const SHAPES: { id: LanePoint["curve"]; name: string }[] = [{ id: "linear", name: "Straight" }, { id: "smooth", name: "Smooth" }, { id: "step", name: "Hold" }];

interface Props {
  doc: StudioDoc;
  track: StudioTrack;
  param: LaneParam;
  onParam: (p: LaneParam) => void;
  /** Open another lane of this channel under this one. */
  onAdd: () => void;
  onClose: () => void;
  /** The lanes of this channel that are open: a setting is shown once. */
  open: LaneParam[];
  scroll: React.RefObject<HTMLDivElement | null>;
  viewW: number;
  ppf: number;
  headW: number;
  /** Pull a frame to the grid. */
  snap: (frame: number) => number;
  /** Alternate shade, so rows read as separate. */
  shade: boolean;
}

export function AutomationLane({ doc, track, param, onParam, onAdd, onClose, open, scroll, viewW, ppf, headW, snap, shade }: Props) {
  const cv = useRef<HTMLCanvasElement>(null);
  const lane = doc.automation.find((l) => l.target.track === track.id && l.target.param === param) ?? null;
  const stored = lane?.points;
  const [pts, setPts] = useState<LanePoint[] | null>(null);
  const [hover, setHover] = useState<number | null>(null);
  const [picked, setPicked] = useState<number | null>(null);
  const points = pts ?? stored ?? [];
  const params = useMemo(() => autoParams(doc, track), [doc, track]);
  const q = params.find((x) => x.name === param) ?? params[0];
  const h = AUTO_H;
  const yOf = (v: number) => PAD + (1 - laneY(q, v)) * (h - 2 * PAD);
  const vOf = (y: number) => laneV(q, 1 - (y - PAD) / (h - 2 * PAD));
  const statics = q.value;
  const fmt = q.format;
  const colour = track.colour ?? (track.kind === "master" ? "#ff5a36" : "#f0b84a");
  const rate = doc.sampleRate;

  const dpr = useDpr();
  const draw = () => {
    const c = cv.current;
    if (!c) return;
    if (c.width !== Math.round(viewW * dpr) || c.height !== Math.round(h * dpr)) { c.width = Math.round(viewW * dpr); c.height = Math.round(h * dpr); }
    const ctx = c.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    const left = scroll.current?.scrollLeft ?? 0;
    ctx.fillStyle = shade ? "#141310" : "#161512";
    ctx.fillRect(0, 0, viewW, h);
    // reference line: 0 dB, the centre, or the open state, where there is one
    ctx.strokeStyle = "#2f2b25";
    ctx.lineWidth = 1;
    if (q.ref !== null) { ctx.beginPath(); ctx.moveTo(0, Math.round(yOf(q.ref)) + 0.5); ctx.lineTo(viewW, Math.round(yOf(q.ref)) + 0.5); ctx.stroke(); }
    ctx.strokeStyle = "#2a2722";
    ctx.beginPath(); ctx.moveTo(0, h - 0.5); ctx.lineTo(viewW, h - 0.5); ctx.stroke();
    if (doc.loopRange) {
      ctx.fillStyle = "rgb(255 90 54 / 0.07)";
      const a = doc.loopRange[0] * ppf - left, b = doc.loopRange[1] * ppf - left;
      ctx.fillRect(a, 0, b - a, h);
    }
    // the curve, sampled the way the engine reads it
    ctx.lineWidth = 1.5;
    if (points.length === 0) {
      ctx.setLineDash([4, 4]);
      ctx.strokeStyle = "rgb(233 228 216 / 0.35)";
      ctx.beginPath(); ctx.moveTo(0, yOf(statics)); ctx.lineTo(viewW, yOf(statics)); ctx.stroke();
      ctx.setLineDash([]);
    } else {
      ctx.strokeStyle = colour;
      ctx.globalAlpha = q.off ? 0.45 : 1;
      ctx.beginPath();
      for (let x = 0; x <= viewW; x += 1) {
        const v = laneValue(points, Math.max(0, Math.round((left + x) / ppf)), q.log);
        if (x === 0) ctx.moveTo(x, yOf(v)); else ctx.lineTo(x, yOf(v));
      }
      ctx.stroke();
      ctx.globalAlpha = 1;
      points.forEach((p, i) => {
        const x = p.frame * ppf - left;
        if (x < -8 || x > viewW + 8) return;
        ctx.fillStyle = i === hover ? "#ff5a36" : "#e9e4d8";
        ctx.strokeStyle = "#11100e";
        ctx.lineWidth = 1.5;
        ctx.beginPath(); ctx.arc(x, yOf(p.value), 4, 0, Math.PI * 2); ctx.fill(); ctx.stroke();
        if (i === picked) { ctx.strokeStyle = "#f0b84a"; ctx.beginPath(); ctx.arc(x, yOf(p.value), 6.5, 0, Math.PI * 2); ctx.stroke(); }
      });
    }
  };
  useLayoutEffect(() => { draw(); /* eslint-disable-next-line react-hooks/exhaustive-deps */ }, [doc, track, param, pts, hover, picked, viewW, ppf, shade, dpr]);
  useEffect(() => {
    const el = scroll.current;
    if (!el) return;
    let raf = 0;
    const on = () => { cancelAnimationFrame(raf); raf = requestAnimationFrame(draw); };
    el.addEventListener("scroll", on, { passive: true });
    return () => { el.removeEventListener("scroll", on); cancelAnimationFrame(raf); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [scroll, doc, track, param, pts, hover, picked, viewW, ppf, dpr]);

  const frameOf = (x: number) => Math.max(0, Math.round(((scroll.current?.scrollLeft ?? 0) + x) / ppf));
  const nearest = (x: number, y: number, list: LanePoint[]) => {
    const left = scroll.current?.scrollLeft ?? 0;
    let best = -1, bd = 9;
    list.forEach((p, i) => {
      const d = Math.hypot(p.frame * ppf - left - x, yOf(p.value) - y);
      if (d < bd) { bd = d; best = i; }
    });
    return best;
  };
  const commit = (list: LanePoint[]) => void actions.studioOp({ op: "lane", track: track.id, param, points: list });
  // another lane, or points taken away by undo: nothing is selected that is not there
  useEffect(() => setPicked(null), [param]);
  const point = picked !== null ? points[picked] : undefined;

  const onDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (e.button !== 0) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const x = e.clientX - rect.left, y = e.clientY - rect.top;
    let list = [...points];
    let idx = nearest(x, y, list);
    let changed = false;
    if (idx < 0) {
      const frame = snap(frameOf(x));
      const at = list.findIndex((p) => p.frame === frame);
      const pt: LanePoint = { frame, value: vOf(y), curve: param === "mute" ? "step" : "linear" };
      if (at >= 0) { list[at] = pt; idx = at; } else { list.push(pt); list.sort((a, b) => a.frame - b.frame); idx = list.indexOf(pt); }
      changed = true;
      setPts(list);
    }
    setPicked(idx);
    const target = e.currentTarget;
    target.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent) => {
      const px = ev.clientX - rect.left, py = ev.clientY - rect.top;
      const prev = list[idx - 1]?.frame ?? -1;
      const next = list[idx + 1]?.frame ?? Number.MAX_SAFE_INTEGER;
      const f = Math.min(next - 1, Math.max(prev + 1, snap(frameOf(px))));
      const v = vOf(py);
      if (f === list[idx].frame && v === list[idx].value) return;
      list = list.map((p, i) => (i === idx ? { ...p, frame: Math.max(0, f), value: v } : p));
      changed = true;
      setPts(list);
    };
    const up = () => {
      target.removeEventListener("pointermove", move);
      target.removeEventListener("pointerup", up);
      target.removeEventListener("pointercancel", up);
      if (changed) commit(list);
      setPts(null);
    };
    target.addEventListener("pointermove", move);
    target.addEventListener("pointerup", up);
    target.addEventListener("pointercancel", up);
  };
  const onDouble = (e: React.MouseEvent<HTMLCanvasElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const i = nearest(e.clientX - rect.left, e.clientY - rect.top, points);
    if (i >= 0) { setPicked(null); commit(points.filter((_, k) => k !== i)); }
  };
  const onHover = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (pts) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const i = nearest(e.clientX - rect.left, e.clientY - rect.top, points);
    setHover(i >= 0 ? i : null);
    e.currentTarget.style.cursor = i >= 0 ? "grab" : "crosshair";
  };

  const groups = [...new Set(params.map((x) => x.group))];
  const shown = hover !== null && points[hover] ? points[hover] : point;
  return (
    <div className="tl-row" style={{ height: h }} data-lane={`${track.id}:${param}`}>
      <div className="tl-head tl-auto-head" style={{ width: headW, height: h, ["--track" as string]: colour }}>
        <span className="tl-strip" aria-hidden />
        <div className="flex min-w-0 flex-1 flex-col justify-center gap-1.5 pr-3 pl-3">
          <div className="flex items-center gap-1.5">
            <select className="field !h-[22px] min-w-0 flex-1 !px-1.5 !text-[12px]" aria-label={`Automated control of ${track.name}`} title={q.off ? `${q.full}: this section is switched off, so its automation is not heard` : q.full} value={q.name} onChange={(e) => onParam(e.target.value)}>
              {groups.map((g) => (
                <optgroup key={g} label={params.find((x) => x.group === g)?.off ? `${g} (off)` : g}>
                  {params.filter((x) => x.group === g).map((x) => <option key={x.name} value={x.name} disabled={x.name !== q.name && open.includes(x.name)}>{x.group === "Channel" || x.group === "Sends" ? x.full : `${x.group} · ${x.label}`}{doc.automation.some((l) => l.target.track === track.id && l.target.param === x.name) ? " •" : ""}</option>)}
                </optgroup>
              ))}
            </select>
            <button type="button" className="tl-ms grid place-items-center" aria-label={`Open another automation lane of ${track.name}`} title="Open another lane" onClick={onAdd}><Plus size={11} /></button>
            <button type="button" className="tl-ms grid place-items-center" aria-label={`Close the ${q.full} lane of ${track.name}`} title="Close this lane. Its automation stays" onClick={onClose}><X size={11} /></button>
          </div>
          <div className="flex items-center gap-1.5">
            <select className="field !h-[22px] !w-[78px] !px-1.5 !text-[12px]" aria-label={`Shape after the selected point of ${q.full}`} title="How the curve goes on from the selected point" disabled={!point} value={point?.curve ?? "linear"} onChange={(e) => commit(points.map((x, i) => (i === picked ? { ...x, curve: e.target.value as LanePoint["curve"] } : x)))}>
              {SHAPES.map((x) => <option key={x.id} value={x.id}>{x.name}</option>)}
            </select>
            <button type="button" className="tl-ms grid place-items-center disabled:opacity-40" disabled={points.length === 0} title="Clear this automation" aria-label={`Clear the ${q.full} automation of ${track.name}`} onClick={() => { setPicked(null); commit([]); }}><Eraser size={11} /></button>
            <span className="num min-w-0 flex-1 truncate text-right text-[11px] text-bone-dim">
              {shown ? `${fmt(shown.value)} · ${(shown.frame / rate).toFixed(2)} s` : points.length ? `${points.length} point${points.length === 1 ? "" : "s"}` : fmt(statics)}
            </span>
          </div>
        </div>
      </div>
      <canvas ref={cv} className="tl-canvas" style={{ width: viewW, height: h, left: headW }} onPointerDown={onDown} onPointerMove={onHover} onPointerLeave={() => setHover(null)} onDoubleClick={onDouble} aria-label={`${q.full} automation of ${track.name}`} />
    </div>
  );
}
