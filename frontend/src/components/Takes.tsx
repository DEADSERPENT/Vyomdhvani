// The takes of a track, one lane each under a common ruler. Drag across a take to use that part of it: the parts used make up the
// track, and every take stays whole. What the track plays is lit in the lane it comes from.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useDpr } from "../hooks/useDpr";
import { actions } from "../lib/store";
import { barTicks, fmtBars, overviewBucket, peakRange, snapFrame, usedParts, type GridKind, type Overview, type StudioClip, type StudioDoc, type StudioTrack } from "../lib/studio";
import { bridge } from "../services/audioBridge";

const HEAD = 150, RULER = 18, LANE = 44;
const overviews = new Map<string, Overview>();

export function Takes({ doc, track, grid, snapOn }: { doc: StudioDoc; track: StudioTrack | null; grid: GridKind; snapOn: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const ruler = useRef<HTMLCanvasElement>(null);
  const lanes = useRef<(HTMLCanvasElement | null)[]>([]);
  const [w, setW] = useState(800);
  const [tick, setTick] = useState(0);
  const [swipe, setSwipe] = useState<{ id: string; a: number; b: number } | null>(null);
  // the one that plays is on top, over the takes it is made of
  const lists = track ? doc.playlists.filter((p) => p.track === track.id).sort((a, b) => Number(b.active) - Number(a.active)) : [];
  const rate = doc.sampleRate;

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setW(el.clientWidth));
    ro.observe(el);
    setW(el.clientWidth);
    return () => ro.disconnect();
  }, [lists.length === 0]); // eslint-disable-line react-hooks/exhaustive-deps

  const clipsOf = (id: string): StudioClip[] => { const p = lists.find((x) => x.id === id); return !p ? [] : p.active ? track!.clips : p.clips; };
  const all = lists.flatMap((p) => clipsOf(p.id));
  // the loop range with a little on both sides, where the takes were made; without one, everything the track holds
  const span: [number, number] = (() => {
    const r = doc.loopRange;
    if (r) { const m = (r[1] - r[0]) * 0.06; return [Math.max(0, r[0] - m), r[1] + m]; }
    const a = Math.min(...all.map((c) => c.start)), b = Math.max(...all.map((c) => c.start + c.length));
    return all.length ? [a, b] : [0, rate * 8];
  })();
  const vw = Math.max(100, w - HEAD);
  const ppf = vw / (span[1] - span[0]);

  const wanted = [...new Set(all.map((c) => c.media))].sort().join();
  useEffect(() => {
    let alive = true;
    for (const id of wanted.split(",").filter(Boolean)) {
      const m = doc.media.find((x) => x.id === id);
      const frames = m ? Math.floor((m.frames * rate) / m.sampleRate) : 0;
      // a new project may use an id again for other audio, so the file is part of the key
      const key = `${id}|${m?.path}|${frames}`;
      if (!frames || overviews.has(key)) continue;
      const bucket = overviewBucket(frames);
      bridge.studioWaveform(id, 0, frames, Math.max(1, Math.ceil(frames / bucket)))
        .then((d) => { if (overviews.size > 200) overviews.clear(); overviews.set(key, { bucket, data: Float32Array.from(d) }); if (alive) setTick((t) => t + 1); })
        .catch(() => {});
    }
    return () => { alive = false; };
  }, [wanted]); // eslint-disable-line react-hooks/exhaustive-deps

  const dpr = useDpr();
  useLayoutEffect(() => {
    const prep = (cv: HTMLCanvasElement | null, h: number) => {
      const ctx = cv?.getContext("2d");
      if (!cv || !ctx) return null;
      cv.width = Math.round(vw * dpr); cv.height = Math.round(h * dpr);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      return ctx;
    };
    const x = (f: number) => (f - span[0]) * ppf;
    const rc = prep(ruler.current, RULER);
    if (rc) {
      rc.fillStyle = "#1a1915"; rc.fillRect(0, 0, vw, RULER);
      if (doc.loopRange) { rc.fillStyle = "rgb(255 90 54 / 0.2)"; rc.fillRect(x(doc.loopRange[0]), 0, (doc.loopRange[1] - doc.loopRange[0]) * ppf, RULER); }
      rc.font = "9px 'Martian Mono', monospace"; rc.textBaseline = "middle";
      for (const t of barTicks(doc, span[0], span[1], ppf)) {
        const px = Math.round(x(t.frame)) + 0.5;
        rc.strokeStyle = t.major ? "#7a7367" : "#3a362f"; rc.beginPath(); rc.moveTo(px, t.major ? 2 : 11); rc.lineTo(px, RULER); rc.stroke();
        if (t.label) { rc.fillStyle = "#e9e4d8"; rc.fillText(t.label, px + 4, 9); }
      }
    }
    // what each lane gives to the one that plays; audio several takes share is lit in the first of them
    const gives = lists.map((p) => (p.active ? [] : usedParts(track!.clips, p.clips)));
    const inside = (parts: [number, number][], f: number) => parts.some(([a, b]) => f >= a && f < b);
    lists.forEach((p, i) => {
      const ctx = prep(lanes.current[i], LANE);
      if (!ctx) return;
      ctx.fillStyle = i % 2 ? "#131210" : "#151411"; ctx.fillRect(0, 0, vw, LANE);
      const on: boolean[] = [];
      for (let px = 0; px < vw; px++) { const f = span[0] + px / ppf; on.push(p.active || (inside(gives[i], f) && !gives.slice(0, i).some((g) => inside(g, f)))); }
      ctx.fillStyle = "rgb(255 90 54 / 0.13)";
      const clips = clipsOf(p.id);
      const holds = (f: number) => clips.some((c) => f >= c.start && f < c.start + c.length);
      for (let px = 0; px < vw; px++) if (on[px] && holds(span[0] + px / ppf)) ctx.fillRect(px, 0, 1, LANE);
      const mid = LANE / 2, half = LANE / 2 - 4;
      for (const c of clips) {
        const m = doc.media.find((y) => y.id === c.media);
        const ov = m && overviews.get(`${m.id}|${m.path}|${Math.floor((m.frames * rate) / m.sampleRate)}`);
        const x0 = x(c.start), x1 = x(c.start + c.length);
        for (let px = Math.max(0, Math.floor(x0)); px < Math.min(vw, x1); px++) {
          const f = Math.max(0, Math.round((px - x0) / ppf)), g = Math.max(f + 1, Math.round((px + 1 - x0) / ppf));
          const [lo, hi] = !ov ? [0, 0] : c.reversed ? peakRange(ov, c.offset + c.length - g, c.offset + c.length - f) : peakRange(ov, c.offset + f, c.offset + g);
          const a = Math.min(1, Math.max(Math.abs(lo), Math.abs(hi))) * half;
          ctx.fillStyle = on[px] ? "#ff9a7d" : "#6f685d";
          ctx.fillRect(px, mid - a, 1, Math.max(1, a * 2));
        }
      }
      if (swipe?.id === p.id) {
        const a = Math.min(swipe.a, swipe.b), b = Math.max(swipe.a, swipe.b);
        ctx.fillStyle = "rgb(233 228 216 / 0.16)"; ctx.fillRect(x(a), 0, (b - a) * ppf, LANE);
        ctx.fillStyle = "#e9e4d8"; ctx.fillRect(x(a), 0, 1, LANE); ctx.fillRect(x(b) - 1, 0, 1, LANE);
      }
      ctx.fillStyle = "#2a2722"; ctx.fillRect(0, LANE - 1, vw, 1);
    });
  }, [doc, track, vw, ppf, swipe, tick, dpr]); // eslint-disable-line react-hooks/exhaustive-deps

  if (!track || lists.length < 2) {
    return <div className="label grid h-full place-items-center px-6 text-center" data-testid="takes">{!track ? "Select a track to see its takes" : "Set Record to Takes and record: each time round the range is a take here"}</div>;
  }
  const down = (id: string, active: boolean) => (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (e.button !== 0 || active || track.frozen) return;
    const el = e.currentTarget, rect = el.getBoundingClientRect();
    const at = (cx: number) => { const f = Math.max(0, Math.round(span[0] + Math.min(vw, Math.max(0, cx - rect.left)) / ppf)); return snapOn ? snapFrame(doc, f, grid) : f; };
    const cur = { id, a: at(e.clientX), b: at(e.clientX) };
    el.setPointerCapture(e.pointerId);
    const move = (ev: PointerEvent) => { cur.b = at(ev.clientX); setSwipe({ ...cur }); };
    const done = (ev: PointerEvent) => {
      el.removeEventListener("pointermove", move); el.removeEventListener("pointerup", done); el.removeEventListener("pointercancel", done);
      setSwipe(null);
      const a = Math.min(cur.a, cur.b), b = Math.max(cur.a, cur.b);
      if (ev.type === "pointerup" && b > a) void actions.studioOp({ op: "comp", track: track.id, from: id, start: a, end: b });
    };
    el.addEventListener("pointermove", move); el.addEventListener("pointerup", done); el.addEventListener("pointercancel", done);
  };
  const whole = doc.loopRange ?? [span[0], span[1]].map(Math.round) as [number, number];
  return (
    <div ref={box} className="h-full overflow-y-auto overflow-x-hidden" data-testid="takes">
      <div className="sticky top-0 z-10 flex" style={{ height: RULER }}>
        <div className="label flex shrink-0 items-center px-2.5" style={{ width: HEAD, background: "#1a1915" }}>{track.name}</div>
        <canvas ref={ruler} className="block" style={{ width: vw, height: RULER }} aria-hidden />
      </div>
      {lists.map((p, i) => (
        <div key={p.id} className="flex" style={{ height: LANE }} data-take={p.name}>
          <div className="flex shrink-0 items-center gap-1 border-b border-rule px-2.5" style={{ width: HEAD }}>
            <span className={`min-w-0 flex-1 truncate text-[12px] ${p.active ? "text-signal" : "text-bone"}`} title={p.name}>{p.name}</span>
            {p.active
              ? <span className="label" title="The track plays this one. Drag across a take under it to use that part">Playing</span>
              : <button type="button" className="btn btn-sm" disabled={!!track.frozen} aria-label={`Use all of ${p.name}`} title={`Use it from bar ${fmtBars(doc, whole[0])} to ${fmtBars(doc, whole[1])}`} onClick={() => void actions.studioOp({ op: "comp", track: track.id, from: p.id, start: whole[0], end: whole[1] })}>Use</button>}
          </div>
          <canvas
            ref={(el) => { lanes.current[i] = el; }} className="block touch-none" style={{ width: vw, height: LANE, cursor: p.active || track.frozen ? "default" : "text" }}
            onPointerDown={down(p.id, p.active)} aria-label={p.active ? `${p.name}, playing` : `${p.name}: drag across the part to use`}
          />
        </div>
      ))}
    </div>
  );
}
