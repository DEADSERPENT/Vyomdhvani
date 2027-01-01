import { Folder, Snowflake, Trash2, X } from "lucide-react";
import { Fragment, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { MuteKey } from "./Mixer";
import { AutomationLane, AUTO_H } from "./AutomationLane";
import { useDpr } from "../hooks/useDpr";
import { autoParams } from "../lib/automation";
import { steer, useAuto } from "../lib/ride";
import { actions, useStore } from "../lib/store";
import {
  barTicks, dbToGain, mediaName, overviewBucket, peakRange, snapFrame, spare, timeTicks,
  type GridKind, type LaneParam, type Overview, type StudioClip, type StudioDoc, type StudioTrack,
} from "../lib/studio";
import { bridge } from "../services/audioBridge";

export const HEAD_W = 288;
export const RULER_H = 48;
/** The row under the tracks that opens the lanes of the buses and the master. */
export const OTHERS_H = 28;
export const LANE_H = 66;
const EDGE = 7;

export type Tool = "select" | "split";

/** Sent when a sound dragged out of the browser is let go somewhere on the page. */
export const SOUND_DROP = "vyom-sound-drop";
export interface SoundDrop { x: number; y: number; paths: string[] }

// Canvas colours: the same graphite, bone and vermilion as the stylesheet, as values the canvas can use.
const C = { laneA: "#151411", laneB: "#131210", bar: "#2f2b25", beat: "#1f1d19", bone: "#e9e4d8", signal: "#ff5a36", amber: "#f0b84a", mute: "#8c8576", ink: "#11100e", rule: "#2a2722" };

const mix = (hex: string, into: string, k: number) => {
  const a = parseInt(hex.slice(1), 16);
  const b = parseInt(into.slice(1), 16);
  const ch = (s: number) => Math.round(((a >> s) & 255) * (1 - k) + ((b >> s) & 255) * k);
  return `rgb(${ch(16)} ${ch(8)} ${ch(0)})`;
};

interface Geometry {
  start: number;
  length: number;
  offset: number;
  fadeIn: number;
  fadeOut: number;
  trackId: string;
}

interface Drag {
  clipId: string;
  originTrack: string;
  zone: Zone;
  cur: Geometry;
}

type Zone = "body" | "trimL" | "trimR" | "fadeIn" | "fadeOut";

interface Props {
  doc: StudioDoc;
  grid: GridKind;
  snapOn: boolean;
  tool: Tool;
  pps: number;
  setPps: (v: number) => void;
  /** Height of one track lane, px: the density the user chose. */
  laneH: number;
}

/** The arrangement: a ruler, one lane per audio track, and the clips drawn on them with their waveforms. */
export function Timeline({ doc, grid, snapOn, tool, pps, setPps, laneH }: Props) {
  const scroll = useRef<HTMLDivElement>(null);
  const rulerCv = useRef<HTMLCanvasElement>(null);
  const laneCv = useRef<(HTMLCanvasElement | null)[]>([]);
  const overviews = useRef(new Map<string, Overview>());
  const loading = useRef(new Set<string>());
  const anchor = useRef<{ frame: number; x: number } | null>(null);
  const [size, setSize] = useState({ w: 900, h: 400 });
  const [tick, setTick] = useState(0);
  const [drag, setDrag] = useState<Drag | null>(null);
  /** The automation lanes that are open, by channel, and what each one controls. */
  const [autoOpen, setAutoOpen] = useState<Record<string, LaneParam[]>>({});
  const automated = (id: string) => doc.automation.filter((l) => l.target.track === id).map((l) => l.target.param);
  const lanesOf = (t: StudioTrack) => { const known = autoParams(doc, t); return (autoOpen[t.id] ?? []).filter((p) => known.some((q) => q.name === p)); };
  /** Open every lane a channel has, or its level when it has none; or close them. */
  const toggleAuto = (t: StudioTrack) => setAutoOpen((o) => {
    const n = { ...o };
    if (lanesOf(t).length) delete n[t.id];
    else { const known = autoParams(doc, t), has = automated(t.id).filter((p) => known.some((q) => q.name === p)); n[t.id] = has.length ? has : ["gain"]; }
    return n;
  });
  const others = doc.tracks.filter((t) => t.kind !== "audio");
  const lanes = (t: StudioTrack, shade: boolean) => {
    const open = lanesOf(t);
    const put = (next: LaneParam[]) => setAutoOpen((o) => ({ ...o, [t.id]: next }));
    return open.map((p, k) => (
      <AutomationLane
        key={k} doc={doc} track={t} param={p} open={open}
        onParam={(x) => put(open.map((y, j) => (j === k ? x : y)))}
        onAdd={() => { const all = autoParams(doc, t), has = automated(t.id); const free = all.find((q) => has.includes(q.name) && !open.includes(q.name)) ?? all.find((q) => !q.off && !open.includes(q.name)); if (free) put([...open.slice(0, k + 1), free.name, ...open.slice(k + 1)]); }}
        onClose={() => put(open.filter((_, j) => j !== k))}
        scroll={scroll} viewW={viewW} ppf={ppf} headW={HEAD_W} snap={(f) => snap(f, "")} shade={shade}
      />
    ));
  };
  /** A marker or a loop edge being dragged: where it is now, before it is committed. */
  const [live, setLive] = useState<{ marker?: { id: string; frame: number }; loop?: [number, number] } | null>(null);
  const sel = useStore((s) => s.studioSel);
  const selMarker = useStore((s) => s.studioMarker);
  const cursor = useStore((s) => s.studioCursor);

  const rate = doc.sampleRate;
  const ppf = pps / rate;
  const folded = useStore((s) => s.foldedFolders);
  // a folded folder shows its first track only; the folder key in that track's head opens it again
  const tracks = useMemo(() => {
    const seen = new Set<string>();
    return doc.tracks.filter((t) => t.kind === "audio").filter((t) => {
      if (!t.folder || !folded.includes(t.folder)) return true;
      if (seen.has(t.folder)) return false;
      seen.add(t.folder);
      return true;
    });
  }, [doc.tracks, folded]);
  // a lane under 44 px has no name bar: the clip's name sits over its waveform
  const nameH = laneH >= 44 ? 14 : 0;
  // room is kept for a scrollbar, so one appearing can never push the other direction into overflow
  const viewW = Math.max(200, size.w - HEAD_W - 12);
  const totalFrames = Math.max(doc.end + Math.max(rate * 2, doc.end * 0.03), viewW / ppf);
  const innerW = HEAD_W + totalFrames * ppf;
  const tops = useMemo(() => {
    let y = RULER_H;
    return tracks.map((t) => { const top = y; y += laneH + lanesOf(t).length * AUTO_H; return top; });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tracks, laneH, autoOpen, doc]);
  const innerH = RULER_H + tracks.length * laneH + OTHERS_H + [...tracks, ...others].reduce((n, t) => n + lanesOf(t).length, 0) * AUTO_H + 4;
  const loopRange: [number, number] | null = live?.loop ?? doc.loopRange;
  const missing = useMemo(() => new Set(doc.missing.map((m) => m.media)), [doc.missing]);
  const mediaById = useMemo(() => new Map(doc.media.map((m) => [m.id, m])), [doc.media]);
  const sessionFrames = (mediaId: string) => {
    const m = mediaById.get(mediaId);
    return m ? Math.floor((m.frames * rate) / m.sampleRate) : Number.MAX_SAFE_INTEGER;
  };

  // ---- the size of the viewport
  useLayoutEffect(() => {
    const el = scroll.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    setSize({ w: el.clientWidth, h: el.clientHeight });
    return () => ro.disconnect();
  }, []);

  // ---- waveform overviews: each file's peaks are fetched once
  useEffect(() => {
    for (const m of doc.media) {
      if (overviews.current.has(m.id) || loading.current.has(m.id)) continue;
      loading.current.add(m.id);
      const frames = Math.floor((m.frames * rate) / m.sampleRate);
      const bucket = overviewBucket(frames);
      const buckets = Math.max(1, Math.ceil(frames / bucket));
      bridge.studioWaveform(m.id, 0, frames, buckets)
        .then((d) => { overviews.current.set(m.id, { bucket, data: Float32Array.from(d) }); setTick((t) => t + 1); })
        .catch(() => {})
        .finally(() => loading.current.delete(m.id));
    }
  }, [doc.media, rate]);

  // ---- zoom with the wheel keeps the time under the pointer where it is
  useEffect(() => {
    const el = scroll.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (!e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      const rect = el.getBoundingClientRect();
      const x = e.clientX - rect.left - HEAD_W;
      anchor.current = { frame: (el.scrollLeft + Math.max(0, x)) / ppf, x: Math.max(0, x) };
      setPps(Math.min(MAX_PPS, Math.max(MIN_PPS, pps * Math.exp(-e.deltaY * 0.0015))));
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [pps, ppf, setPps]);
  useLayoutEffect(() => {
    const el = scroll.current;
    if (el && anchor.current) {
      el.scrollLeft = Math.max(0, anchor.current.frame * ppf - anchor.current.x);
      anchor.current = null;
    }
  }, [pps, ppf]);

  // ---- drawing
  const dpr = useDpr();
  const drawAll = () => {
    const el = scroll.current;
    const left = el?.scrollLeft ?? 0;
    const prep = (cv: HTMLCanvasElement | null, w: number, h: number) => {
      if (!cv) return null;
      if (cv.width !== Math.round(w * dpr) || cv.height !== Math.round(h * dpr)) {
        cv.width = Math.round(w * dpr);
        cv.height = Math.round(h * dpr);
      }
      const ctx = cv.getContext("2d");
      if (!ctx) return null;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      return ctx;
    };
    const f0 = left / ppf;
    const f1 = (left + viewW) / ppf;

    // ruler: tempo and meter, bars, then time
    const rc = prep(rulerCv.current, viewW, RULER_H);
    if (rc) {
      rc.fillStyle = "#1a1915";
      rc.fillRect(0, 0, viewW, RULER_H);
      rc.fillStyle = "#13120f";
      rc.fillRect(0, 0, viewW, 14);
      rc.font = "9px 'Martian Mono', monospace";
      rc.textBaseline = "middle";
      // the tempo and meter lane: a flag where the session starts and wherever the tempo changes
      for (const m of doc.tempo) {
        const x = Math.round(m.frame * ppf - left) + 0.5;
        if (x < -120 || x > viewW) continue;
        rc.fillStyle = C.amber;
        rc.fillRect(x - 0.5, 2, 1.5, 10);
        rc.fillStyle = "#c9c2b2";
        // a marker close to the flag keeps the top band to itself
        if (!doc.markers.some((k) => k.frame * ppf - left >= x - 6 && k.frame * ppf - left < x + 110)) rc.fillText(`${m.bpm} BPM  ${m.numerator}/${m.denominator}`, x + 6, 7.5);
      }
      if (loopRange) {
        const a = loopRange[0] * ppf - left, b = loopRange[1] * ppf - left;
        rc.fillStyle = "rgb(255 90 54 / 0.2)";
        rc.fillRect(a, 14, b - a, 19);
        rc.fillStyle = C.signal;
        rc.fillRect(a - 1, 14, 3, 19);
        rc.fillRect(b - 2, 14, 3, 19);
      }
      // regions: a band along the top, under the names
      for (const mk of doc.markers) {
        if (mk.end == null) continue;
        const from = live?.marker?.id === mk.id ? live.marker.frame : mk.frame;
        const a = from * ppf - left, w = (mk.end - mk.frame) * ppf;
        if (a + w < 0 || a > viewW) continue;
        rc.fillStyle = selMarker === mk.id ? "rgb(111 205 191 / 0.42)" : "rgb(111 205 191 / 0.24)";
        rc.fillRect(a, 1, w, 12);
        rc.fillStyle = "#6fcdbf";
        rc.fillRect(a + w - 1.5, 1, 1.5, 12);
      }
      for (const mk of doc.markers) {
        const fr = live?.marker?.id === mk.id ? live.marker.frame : mk.frame;
        const x = Math.round(fr * ppf - left) + 0.5;
        if (x < -140 || x > viewW) continue;
        const on = selMarker === mk.id;
        rc.fillStyle = on ? C.bone : C.signal;
        rc.beginPath(); rc.moveTo(x - 4, 1); rc.lineTo(x + 4, 1); rc.lineTo(x, 9); rc.closePath(); rc.fill();
        rc.fillRect(x - 0.5, 1, 1.5, 12);
        rc.fillStyle = on ? C.bone : "#e9b9a8";
        rc.fillText(mk.name, x + 7, 7.5);
      }
      for (const tk of barTicks(doc, f0, f1, ppf)) {
        const x = Math.round(tk.frame * ppf - left) + 0.5;
        rc.strokeStyle = tk.major ? "#7a7367" : "#3a362f";
        rc.beginPath();
        rc.moveTo(x, tk.major ? 15 : 25);
        rc.lineTo(x, 32);
        rc.stroke();
        if (tk.label) { rc.fillStyle = C.bone; rc.fillText(tk.label, x + 4, 22); }
      }
      rc.strokeStyle = C.rule;
      rc.beginPath(); rc.moveTo(0, 32.5); rc.lineTo(viewW, 32.5); rc.stroke();
      for (const tk of timeTicks(rate, f0, f1, ppf)) {
        const x = Math.round(tk.frame * ppf - left) + 0.5;
        rc.strokeStyle = "#4a453d";
        rc.beginPath(); rc.moveTo(x, 37); rc.lineTo(x, RULER_H); rc.stroke();
        rc.fillStyle = "#8c8576";
        rc.fillText(tk.label ?? "", x + 4, 41);
      }
    }

    tracks.forEach((t, i) => {
      const ctx = prep(laneCv.current[i], viewW, laneH);
      if (!ctx) return;
      ctx.fillStyle = i % 2 ? C.laneB : C.laneA;
      ctx.fillRect(0, 0, viewW, laneH);
      for (const tk of barTicks(doc, f0, f1, ppf, 9999)) {
        const x = Math.round(tk.frame * ppf - left) + 0.5;
        ctx.strokeStyle = tk.major ? C.bar : C.beat;
        ctx.beginPath(); ctx.moveTo(x, 0); ctx.lineTo(x, laneH); ctx.stroke();
      }
      if (loopRange) {
        ctx.fillStyle = "rgb(255 90 54 / 0.07)";
        ctx.fillRect(loopRange[0] * ppf - left, 0, (loopRange[1] - loopRange[0]) * ppf, laneH);
      }
      ctx.strokeStyle = C.rule;
      ctx.beginPath(); ctx.moveTo(0, laneH - 0.5); ctx.lineTo(viewW, laneH - 0.5); ctx.stroke();
      const colour = t.colour ?? C.amber;
      for (const c of t.clips) {
        if (drag && drag.clipId === c.id) {
          if (drag.originTrack === t.id && drag.cur.trackId !== t.id) drawClip(ctx, c, { start: c.start, length: c.length, offset: c.offset, fadeIn: c.fadeIn, fadeOut: c.fadeOut, trackId: t.id }, colour, left, true);
          continue;
        }
        drawClip(ctx, c, { start: c.start, length: c.length, offset: c.offset, fadeIn: c.fadeIn, fadeOut: c.fadeOut, trackId: t.id }, colour, left, false);
      }
      if (drag && drag.cur.trackId === t.id) {
        const c = doc.tracks.flatMap((x) => x.clips).find((x) => x.id === drag.clipId);
        if (c) drawClip(ctx, c, drag.cur, colour, left, false);
      }
    });
  };

  const drawClip = (ctx: CanvasRenderingContext2D, c: StudioClip, g: Geometry, colour: string, left: number, ghost: boolean) => {
    const x0 = g.start * ppf - left;
    const w = Math.max(2, g.length * ppf);
    if (x0 + w < 0 || x0 > viewW) return;
    const y0 = 3;
    const h = laneH - 6;
    const selected = sel === c.id && !ghost;
    const isMissing = missing.has(c.media);
    const bodyTop = y0 + nameH;
    const mid = bodyTop + (h - nameH) / 2;
    const half = (h - nameH) / 2 - 2;
    ctx.save();
    ctx.globalAlpha = ghost ? 0.28 : c.mute ? 0.45 : 1;
    // body (graphite with a breath of the track colour) and its name bar
    ctx.fillStyle = mix(colour, "#171613", 0.9);
    roundRect(ctx, x0, y0, w, h, 3);
    ctx.fill();
    ctx.save();
    ctx.clip();
    ctx.fillStyle = mix(colour, "#171613", 0.7);
    ctx.fillRect(x0, y0, w, nameH);
    // the waveform: one mirrored shape in bone, scaled by the clip's gain and shaped by its fades
    const ov = overviews.current.get(c.media);
    if (ov && !isMissing) {
      ctx.fillStyle = mix(colour, "#ddd5c3", 0.94);
      const gain = dbToGain(c.gainDb);
      const from = Math.max(0, Math.floor(-x0));
      const to = Math.min(Math.ceil(w), Math.ceil(viewW - x0));
      for (let px = from; px < to; px++) {
        const sf = Math.floor(px / ppf);
        const ef = Math.max(sf + 1, Math.floor((px + 1) / ppf));
        const [mn, mx] = c.reversed ? peakRange(ov, g.offset + g.length - ef, g.offset + g.length - sf) : peakRange(ov, g.offset + sf, g.offset + ef);
        let env = gain;
        if (g.fadeIn > 0 && sf < g.fadeIn) env *= sf / g.fadeIn;
        const rest = g.length - sf;
        if (g.fadeOut > 0 && rest < g.fadeOut) env *= rest / g.fadeOut;
        const a = Math.min(1, Math.max(Math.abs(mn), Math.abs(mx)) * env) * half;
        ctx.fillRect(x0 + px, mid - a, 1, Math.max(1, a * 2));
      }
      // the zero line, so quiet passages still read as audio
      ctx.fillStyle = "rgb(233 228 216 / 0.16)";
      ctx.fillRect(x0, mid - 0.5, w, 1);
    } else if (isMissing) {
      ctx.strokeStyle = "rgb(240 184 74 / 0.3)";
      ctx.lineWidth = 1;
      for (let x = -h; x < w; x += 8) { ctx.beginPath(); ctx.moveTo(x0 + x, y0 + h); ctx.lineTo(x0 + x + h, y0); ctx.stroke(); }
    }
    // fades: the curve itself, with the part it takes away shaded
    ctx.fillStyle = "rgb(17 16 14 / 0.55)";
    ctx.strokeStyle = "rgb(233 228 216 / 0.8)";
    ctx.lineWidth = 1;
    const fadePath = (xa: number, xb: number, rising: boolean) => {
      const cx = rising ? xa + (xb - xa) * 0.15 : xb - (xb - xa) * 0.15;
      ctx.beginPath();
      if (rising) { ctx.moveTo(xa, y0 + h); ctx.quadraticCurveTo(cx, bodyTop + 2, xb, bodyTop + 2); }
      else { ctx.moveTo(xa, bodyTop + 2); ctx.quadraticCurveTo(cx, bodyTop + 2, xb, y0 + h); }
    };
    if (g.fadeIn > 0) {
      const fx = Math.max(2, g.fadeIn * ppf);
      fadePath(x0, x0 + fx, true);
      ctx.stroke();
      ctx.lineTo(x0, bodyTop); ctx.closePath(); ctx.fill();
    }
    if (g.fadeOut > 0) {
      const fx = Math.max(2, g.fadeOut * ppf);
      fadePath(x0 + w - fx, x0 + w, false);
      ctx.stroke();
      ctx.lineTo(x0 + w, bodyTop); ctx.closePath(); ctx.fill();
    }
    // the clip's name: in its bar, or on a small dark tab over the waveform when the lane is too short for a bar
    ctx.fillStyle = "#d9d2c1";
    ctx.font = "9.5px 'Instrument Sans', sans-serif";
    ctx.textBaseline = "middle";
    const label = `${c.reversed ? "◂ " : ""}${mediaName(mediaById.get(c.media))}`;
    if (w > 36) {
      ctx.save();
      if (nameH > 0) {
        ctx.beginPath(); ctx.rect(x0 + 4, y0, w - 8, nameH); ctx.clip();
        ctx.fillText(label, x0 + 6, y0 + nameH / 2 + 0.5);
        if (Math.abs(c.gainDb) >= 0.05 && w > 120) {
          ctx.textAlign = "right";
          ctx.fillStyle = C.amber;
          ctx.fillText(`${c.gainDb > 0 ? "+" : ""}${c.gainDb.toFixed(1)} dB`, x0 + w - 6, y0 + nameH / 2 + 0.5);
          ctx.textAlign = "left";
        }
      } else if (w > 60) {
        const tw = Math.min(w - 8, ctx.measureText(label).width + 10);
        ctx.fillStyle = "rgb(13 12 10 / 0.72)";
        ctx.fillRect(x0 + 2, y0 + 2, tw, 12);
        ctx.beginPath(); ctx.rect(x0 + 2, y0 + 2, tw, 12); ctx.clip();
        ctx.fillStyle = "#d9d2c1";
        ctx.fillText(label, x0 + 6, y0 + 8.5);
      }
      ctx.restore();
    }
    if (c.mute || isMissing) {
      ctx.font = "8.5px 'Martian Mono', monospace";
      const tag = isMissing ? "FILE MISSING" : "MUTED";
      const tw = ctx.measureText(tag).width + 12;
      ctx.fillStyle = "rgb(240 184 74 / 0.16)";
      roundRect(ctx, x0 + 8, y0 + h - 20, tw, 14, 2); ctx.fill();
      ctx.strokeStyle = "rgb(240 184 74 / 0.6)"; ctx.lineWidth = 1; ctx.stroke();
      ctx.fillStyle = C.amber;
      ctx.fillText(tag, x0 + 14, y0 + h - 12.5);
    }
    ctx.restore();
    // outline
    ctx.lineWidth = selected ? 1.6 : 1;
    ctx.strokeStyle = selected ? C.signal : mix(colour, "#171613", 0.62);
    roundRect(ctx, x0 + 0.5, y0 + 0.5, w - 1, h - 1, 3);
    ctx.stroke();
    if (selected) {
      // the trim grips at the edges and the fade handles on the name bar's line
      ctx.fillStyle = C.signal;
      for (const gx of [x0 - 1, x0 + w - 3]) roundRect(ctx, gx, mid - 7, 4, 14, 1.5), ctx.fill();
      for (const hx of [x0 + g.fadeIn * ppf, x0 + w - g.fadeOut * ppf]) {
        ctx.fillStyle = C.bone;
        ctx.strokeStyle = C.signal;
        ctx.lineWidth = 1.5;
        ctx.beginPath(); ctx.arc(hx, bodyTop + 4, 3.5, 0, Math.PI * 2); ctx.fill(); ctx.stroke();
      }
    }
    ctx.restore();
  };

  useLayoutEffect(() => {
    drawAll();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [doc, size, tick, pps, sel, drag, grid, tracks, missing, live, selMarker, dpr]);

  const raf = useRef(0);
  const onScroll = () => {
    cancelAnimationFrame(raf.current);
    raf.current = requestAnimationFrame(drawAll);
  };

  // ---- editing by the pointer
  const frameAt = (clientX: number) => {
    const el = scroll.current!;
    const rect = el.getBoundingClientRect();
    return Math.max(0, (el.scrollLeft + clientX - rect.left - HEAD_W) / ppf);
  };
  const laneAt = (clientY: number) => {
    const el = scroll.current!;
    const rect = el.getBoundingClientRect();
    const y = el.scrollTop + clientY - rect.top;
    let idx = 0;
    tops.forEach((top, i) => { if (y >= top) idx = i; });
    return idx;
  };

  /** A frame pulled to the grid, and to the edges of the other clips and the playhead when one is within a few pixels. */
  const snap = (frame: number, skip: string) => {
    if (!snapOn) return Math.max(0, Math.round(frame));
    let best = snapFrame(doc, frame, grid);
    let bestD = Infinity;
    const magnets = [cursor, ...doc.tracks.flatMap((t) => t.clips).filter((c) => c.id !== skip).flatMap((c) => [c.start, c.start + c.length])];
    for (const m of magnets) {
      const d = Math.abs(m - frame) * ppf;
      if (d < 8 && d < bestD) { best = m; bestD = d; }
    }
    return best;
  };

  const hit = (laneIndex: number, localX: number, localY: number): { clip: StudioClip; track: StudioTrack; zone: Zone } | null => {
    const t = tracks[laneIndex];
    if (!t) return null;
    const left = scroll.current?.scrollLeft ?? 0;
    for (const c of [...t.clips].reverse()) {
      const x0 = c.start * ppf - left;
      const w = Math.max(2, c.length * ppf);
      if (localX < x0 - 2 || localX > x0 + w + 2 || localY < 3 || localY > laneH - 3) continue;
      let zone: Zone = "body";
      if (sel === c.id) {
        const nearFadeIn = Math.abs(localX - (x0 + c.fadeIn * ppf)) <= 7 && localY < 3 + nameH + 14;
        const nearFadeOut = Math.abs(localX - (x0 + w - c.fadeOut * ppf)) <= 7 && localY < 3 + nameH + 14;
        if (nearFadeIn) zone = "fadeIn";
        else if (nearFadeOut) zone = "fadeOut";
      }
      if (zone === "body" && w > 28) {
        if (localX <= x0 + EDGE) zone = "trimL";
        else if (localX >= x0 + w - EDGE) zone = "trimR";
      }
      return { clip: c, track: t, zone };
    }
    return null;
  };

  const onLaneMove = (e: React.PointerEvent<HTMLCanvasElement>, i: number) => {
    if (drag) return;
    const h = hit(i, e.nativeEvent.offsetX, e.nativeEvent.offsetY);
    e.currentTarget.style.cursor = h?.track.frozen ? "default" : tool === "split" ? "crosshair" : !h ? "default" : h.zone === "trimL" || h.zone === "trimR" ? "ew-resize" : h.zone === "fadeIn" || h.zone === "fadeOut" ? "pointer" : "grab";
  };

  const onLaneDown = (e: React.PointerEvent<HTMLCanvasElement>, i: number) => {
    if (e.button !== 0) return;
    const h = hit(i, e.nativeEvent.offsetX, e.nativeEvent.offsetY);
    if (!h) { actions.selectClip(null); return; }
    const { clip, track } = h;
    actions.selectClip(clip.id);
    // a frozen track is looked at, not changed
    if (track.frozen) return;
    const zone = h.zone;
    if (tool === "split") {
      const at = snap(frameAt(e.clientX), "");
      if (at > clip.start && at < clip.start + clip.length) void actions.studioOp({ op: "split", clip: clip.id, at }, (d) => d.tracks.flatMap((t) => t.clips).find((c) => c.start === at && c.media === clip.media && c.id !== clip.id)?.id ?? clip.id);
      return;
    }
    const startX = e.clientX;
    const origin: Geometry = { start: clip.start, length: clip.length, offset: clip.offset, fadeIn: clip.fadeIn, fadeOut: clip.fadeOut, trackId: track.id };
    const end0 = clip.start + clip.length;
    const room = spare(clip, sessionFrames(clip.media));
    const earliest = clip.start - room.before;
    const latest = end0 + room.after;
    const minLen = Math.max(1, Math.round(ppf > 0 ? 6 / ppf : 1));
    let cur: Geometry = origin;
    let moved = false;
    const onMove = (ev: PointerEvent) => {
      const dx = ev.clientX - startX;
      if (!moved && Math.abs(dx) < 3 && Math.abs(ev.clientY - e.clientY) < 3) return;
      moved = true;
      const df = dx / ppf;
      if (zone === "body") {
        const start = snap(origin.start + df, clip.id);
        // the end snaps too, so a clip can be set against a line with either edge
        const endSnap = snap(origin.start + df + clip.length, clip.id);
        const useEnd = Math.abs(endSnap - (origin.start + df + clip.length)) < Math.abs(start - (origin.start + df)) && snapOn;
        cur = { ...origin, start: Math.max(0, useEnd ? endSnap - clip.length : start), trackId: tracks[laneAt(ev.clientY)].id };
      } else if (zone === "trimL") {
        const s = Math.min(end0 - minLen, Math.max(earliest, snap(origin.start + df, clip.id)));
        cur = { ...origin, start: s, offset: clip.reversed ? clip.offset : clip.offset + (s - clip.start), length: end0 - s, fadeIn: Math.min(clip.fadeIn, end0 - s), fadeOut: Math.min(clip.fadeOut, end0 - s) };
      } else if (zone === "trimR") {
        const en = Math.max(clip.start + minLen, Math.min(latest, snap(end0 + df, clip.id)));
        cur = { ...origin, offset: clip.reversed ? clip.offset + end0 - en : clip.offset, length: en - clip.start, fadeIn: Math.min(clip.fadeIn, en - clip.start), fadeOut: Math.min(clip.fadeOut, en - clip.start) };
      } else if (zone === "fadeIn") {
        cur = { ...origin, fadeIn: Math.round(Math.min(clip.length, Math.max(0, clip.fadeIn + df))) };
      } else {
        cur = { ...origin, fadeOut: Math.round(Math.min(clip.length, Math.max(0, clip.fadeOut - df))) };
      }
      setDrag({ clipId: clip.id, originTrack: track.id, zone, cur });
    };
    const onUp = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
      setDrag(null);
      if (!moved) return;
      if (zone === "body") {
        if (cur.start !== origin.start || cur.trackId !== origin.trackId) void actions.studioOp({ op: "move", clip: clip.id, start: cur.start, track: cur.trackId !== origin.trackId ? cur.trackId : null });
      } else if (zone === "trimL" || zone === "trimR") {
        if (cur.start !== origin.start || cur.length !== origin.length) void actions.studioOp({ op: "trim", clip: clip.id, start: cur.start, end: cur.start + cur.length });
      } else if (cur.fadeIn !== origin.fadeIn || cur.fadeOut !== origin.fadeOut) {
        void actions.studioOp({ op: "fades", clip: clip.id, fadeIn: cur.fadeIn, fadeOut: cur.fadeOut });
      }
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
  };

  // a sound let go over a lane lands on that track, on the grid; under the tracks it gets one of its own
  useEffect(() => {
    const el = scroll.current;
    if (!el) return;
    const drop = (e: Event) => {
      const { x, y, paths } = (e as CustomEvent<SoundDrop>).detail;
      const r = el.getBoundingClientRect();
      if (x < r.left + HEAD_W || x > r.right || y < r.top || y > r.bottom) return;
      const last = tracks.length - 1, over = el.scrollTop + y - r.top;
      const t = last >= 0 && over < tops[last] + laneH ? tracks[laneAt(y)] : undefined;
      void actions.studioImport(paths, snap(frameAt(x), ""), t && !t.frozen ? t.id : undefined);
    };
    window.addEventListener(SOUND_DROP, drop);
    return () => window.removeEventListener(SOUND_DROP, drop);
  });

  const onRulerDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (e.button !== 0) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const px = e.clientX - rect.left, py = e.clientY - rect.top;
    const left = scroll.current?.scrollLeft ?? 0;
    const track = (move: (frame: number) => void, done: () => void) => {
      const onMove = (ev: PointerEvent) => move(snapOn ? snapFrame(doc, frameAt(ev.clientX), grid) : Math.round(frameAt(ev.clientX)));
      const onUp = () => { window.removeEventListener("pointermove", onMove); window.removeEventListener("pointerup", onUp); done(); };
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
    };
    // a marker flag in the top band: select it and drag it
    if (py < 14) {
      const mk = doc.markers.find((m) => Math.abs(m.frame * ppf - left - px) <= 6);
      if (mk) {
        actions.selectMarker(mk.id);
        let at = mk.frame;
        track((f) => { at = f; setLive({ marker: { id: mk.id, frame: f } }); }, () => {
          setLive(null);
          if (at !== mk.frame) void actions.studioOp({ op: "moveMarker", id: mk.id, frame: at });
          else actions.studioSeek(mk.frame, rate);
        });
        return;
      }
    }
    // Shift and a drag along the bars marks the range
    if (e.shiftKey && py >= 14) {
      const f0 = snapOn ? snapFrame(doc, frameAt(e.clientX), grid) : Math.round(frameAt(e.clientX));
      let cur: [number, number] = [f0, f0];
      track((f) => { cur = [Math.max(0, Math.min(f0, f)), Math.max(f0, f)]; setLive({ loop: cur }); }, () => { setLive(null); if (cur[1] > cur[0]) void actions.studioSetLoop(cur); });
      return;
    }
    // an edge of the loop range in the bar band: drag it
    if (loopRange && py >= 14 && py < 33) {
      const edge = [0, 1].find((k) => Math.abs(loopRange[k] * ppf - left - px) <= 6);
      if (edge !== undefined) {
        let cur: [number, number] = [...loopRange];
        track((f) => {
          const min = Math.round(rate / 100);
          cur = edge === 0 ? [Math.min(f, cur[1] - min), cur[1]] : [cur[0], Math.max(f, cur[0] + min)];
          setLive({ loop: [Math.max(0, cur[0]), cur[1]] });
        }, () => { setLive(null); void actions.studioSetLoop([Math.max(0, cur[0]), cur[1]]); });
        return;
      }
    }
    const go = (x: number) => actions.studioSeek(snapOn ? snapFrame(doc, frameAt(x), grid) : Math.round(frameAt(x)), rate);
    go(e.clientX);
    const move = (ev: PointerEvent) => go(ev.clientX);
    const up = () => { window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", up); };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };

  return (
    <div ref={scroll} className="tl-scroll" onScroll={onScroll} data-testid="timeline">
      <div className="tl-inner" style={{ width: innerW, height: Math.max(innerH, size.h - 14) }}>
        <div className="tl-ruler" style={{ height: RULER_H }}>
          <div className="tl-corner" style={{ width: HEAD_W }}>
            <span className="label">Bars</span>
            <span className="label">Time</span>
          </div>
          <canvas ref={rulerCv} className="tl-canvas" style={{ width: viewW, height: RULER_H, left: HEAD_W, cursor: "col-resize" }} onPointerDown={onRulerDown} aria-label="Ruler: click to place the playhead, Shift and drag to mark a range" />
        </div>
        {tracks.map((t, i) => (
          <Fragment key={t.id}>
          <div className="tl-row" style={{ height: laneH }}>
            <TrackHead
              t={t} index={i} laneH={laneH} folder={t.folder ? { name: doc.tracks.find((x) => x.id === t.folder)?.name ?? "Folder", folded: folded.includes(t.folder), hidden: doc.tracks.filter((x) => x.kind === "audio" && x.folder === t.folder).length - 1 } : null} auto={lanesOf(t).length > 0} hasLane={doc.automation.some((l) => l.target.track === t.id)}
              onAuto={() => toggleAuto(t)}
            />
            <canvas
              ref={(el) => { laneCv.current[i] = el; }}
              className="tl-canvas" style={{ width: viewW, height: laneH, left: HEAD_W }}
              onPointerDown={(e) => onLaneDown(e, i)} onPointerMove={(e) => onLaneMove(e, i)}
              aria-label={`Track ${t.name}: clips`}
            />
            {t.frozen && <div className="tl-frozen" style={{ left: HEAD_W, width: viewW, height: laneH }} aria-hidden />}
            <Recording track={t.id} ppf={ppf} height={laneH} />
          </div>
          {lanes(t, i % 2 === 1)}
          </Fragment>
        ))}
        <div className="tl-others" style={{ height: OTHERS_H, width: HEAD_W + viewW }} role="group" aria-label="Automation of the buses and the master">
          <span className="label">Automate</span>
          {others.map((t) => {
            const on = lanesOf(t).length > 0, has = automated(t.id).length > 0;
            return <button key={t.id} type="button" className="tl-other" aria-pressed={on} data-on={on} data-has={has} style={{ ["--track" as string]: t.colour ?? "#ff5a36" }} title={on ? `Close the automation lanes of ${t.name}` : has ? `${t.name} is automated. Open its lanes` : `Open an automation lane of ${t.name}`} onClick={() => toggleAuto(t)}><i aria-hidden />{t.name}</button>;
          })}
        </div>
        {others.map((t, i) => <Fragment key={t.id}>{lanes(t, i % 2 === 1)}</Fragment>)}
        <Playhead doc={doc} ppf={ppf} scroll={scroll} height={Math.max(innerH, size.h - 14)} />
      </div>
    </div>
  );
}

/** The audio being recorded on an armed lane, from where it started to now. */
function Recording({ track, ppf, height }: { track: string; ppf: number; height: number }) {
  const rec = useStore((s) => s.recording);
  const shape = useStore((s) => s.recordShape);
  const take = rec?.takes.find((t) => t.track === track);
  if (!rec || !take) return null;
  const now = rec.at + rec.frames;
  const [from, to] = !shape ? [rec.at, now] : shape.kind === "punch" ? [shape.start, Math.min(now, shape.end)] : [shape.start, shape.start + (rec.frames % (shape.end - shape.start))];
  if (to < from) return null;
  return (
    <div
      className="tl-rec" data-testid="recording" aria-hidden
      style={{ left: HEAD_W + from * ppf, width: Math.max(2, (to - from) * ppf), height, ["--peak" as string]: `${Math.min(100, Math.sqrt(take.peak) * 100)}%` }}
    />
  );
}

export const MIN_PPS = 1;
export const MAX_PPS = 360;

function roundRect(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number) {
  const rr = Math.min(r, w / 2, h / 2);
  ctx.beginPath();
  ctx.moveTo(x + rr, y);
  ctx.arcTo(x + w, y, x + w, y + h, rr);
  ctx.arcTo(x + w, y + h, x, y + h, rr);
  ctx.arcTo(x, y + h, x, y, rr);
  ctx.arcTo(x, y, x + w, y, rr);
  ctx.closePath();
}

/** The playhead: where the engine is when it holds the timeline, otherwise the cursor the user placed. It follows the music. */
function Playhead({ doc, ppf, scroll, height }: { doc: StudioDoc; ppf: number; scroll: React.RefObject<HTMLDivElement | null>; height: number }) {
  const status = useStore((s) => s.status);
  const cursor = useStore((s) => s.studioCursor);
  const live = useStore((s) => s.track?.path === "Timeline");
  const frame = live && status ? status.positionSecs * doc.sampleRate : cursor;
  const playing = live && status?.state === "playing";
  useEffect(() => {
    const el = scroll.current;
    if (!el || !playing) return;
    const x = frame * ppf;
    const view = el.clientWidth - HEAD_W;
    if (x > el.scrollLeft + view - 48 || x < el.scrollLeft) el.scrollLeft = Math.max(0, x - view * 0.2);
  }, [frame, ppf, playing, scroll]);
  return (
    <div className="tl-playhead" style={{ transform: `translateX(${HEAD_W + frame * ppf}px)`, height }} aria-hidden>
      <span className="tl-flag" />
    </div>
  );
}

/** The left edge of a lane: colour, number, name and level. A short lane holds it all on one row; a tall one gives it two. */
function TrackHead({ t, index, laneH, auto, hasLane, onAuto, folder }: { t: StudioTrack; index: number; laneH: number; auto: boolean; hasLane: boolean; onAuto: () => void; folder: { name: string; folded: boolean; hidden: number } | null }) {
  const armed = useStore((s) => !!s.armed[t.id]);
  const recording = useStore((s) => !!s.recording);
  const [editing, setEditing] = useState(false);
  const [level, setLevel] = useState<number | null>(null);
  const now = useAuto(t.id, "gain", t.gainDb);
  const shown = Math.max(-60, level ?? now);
  const commit = () => { if (level !== null && level !== t.gainDb) void actions.studioOp({ op: "setTrack", id: t.id, gainDb: level }); setLevel(null); };
  const compact = laneH < 44;
  const db = shown <= -60 ? "−∞" : shown === 0 ? "0.0" : `${shown > 0 ? "+" : "−"}${Math.abs(shown).toFixed(1)}`;
  const nameEl = editing ? (
    <input
      className="field !h-[20px] min-w-0 flex-1 !px-1.5 text-[11.5px]" defaultValue={t.name} autoFocus aria-label={`Name of track ${index + 1}`}
      onBlur={(e) => { setEditing(false); const v = e.target.value.trim(); if (v && v !== t.name) void actions.studioOp({ op: "setTrack", id: t.id, name: v }); }}
      onKeyDown={(e) => { if (e.key === "Enter") (e.target as HTMLInputElement).blur(); if (e.key === "Escape") { (e.target as HTMLInputElement).value = t.name; (e.target as HTMLInputElement).blur(); } }}
    />
  ) : (
    <button type="button" className={`min-w-0 flex-1 cursor-text truncate border-0 bg-transparent p-0 text-left leading-none text-bone ${compact ? "text-[11.5px]" : "text-[13px]"}`} title={`${t.name} (double-click to rename)`} onDoubleClick={() => setEditing(true)}>{t.name}</button>
  );
  const ms = (
    <>
      <button type="button" className="tl-ms" aria-pressed={armed} data-on={armed} disabled={recording || !!t.frozen} title={armed ? "Armed: this track records (click to disarm)" : "Arm for recording"} aria-label={`Arm ${t.name} for recording`} onClick={() => actions.toggleArm(t.id)}>R</button>
      <MuteKey t={t} />
      <button type="button" className="tl-ms" aria-pressed={t.solo} data-on={t.solo} data-tone="solo" title="Solo track" onClick={() => void actions.studioOp({ op: "setTrack", id: t.id, solo: !t.solo })}>S</button>
    </>
  );
  const folderKey = folder && (
    <button type="button" className="tl-ms" aria-pressed={folder.folded} data-on={folder.folded} title={folder.folded ? `Open the folder ${folder.name} (${folder.hidden} more track${folder.hidden === 1 ? "" : "s"})` : `Fold the folder ${folder.name}`} aria-label={`${folder.folded ? "Open" : "Fold"} the folder ${folder.name}`} onClick={() => actions.toggleFolder(t.folder!)}><Folder size={10} /></button>
  );
  const pick = () => { actions.selectClip(null); actions.selectTrack(t.id); };
  const thaw = t.frozen && <button type="button" className="tl-ms" data-on data-tone="frozen" aria-label={`Unfreeze ${t.name}`} title="Frozen: it plays its worked-out sound. Click to unfreeze it" onClick={() => void actions.studioFreeze(t.id, false)}><Snowflake size={10} /></button>;
  const autoKey = (
    <button type="button" className="tl-ms" aria-pressed={auto} data-on={auto} data-has={hasLane} data-tone={hasLane ? "solo" : undefined} title={auto ? "Close the automation lane" : hasLane ? "Open the automation lane (this track is automated)" : "Open the automation lane"} aria-label={`Automation of ${t.name}`} onClick={onAuto}>A</button>
  );
  const fader = (
    <input
      type="range" min={-60} max={12} step={0.5} value={shown} className={`tl-level ${compact ? "!w-[46px] !flex-none" : "ml-1"}`} aria-label={`Level of track ${t.name}`} title={`Level ${db} dB. Double-click for 0 dB.`}
      style={{ ["--fill" as string]: `${((shown + 60) / 72) * 100}%` }}
      onChange={(e) => { const v = Number(e.target.value); if (!steer(t.id, "gain", v)) setLevel(v); }}
      onPointerUp={commit} onKeyUp={commit}
      onDoubleClick={() => void actions.studioOp({ op: "setTrack", id: t.id, gainDb: 0 })}
    />
  );
  return (
    <div className="tl-head" data-muted={t.mute} style={{ width: HEAD_W, height: laneH, ["--track" as string]: t.colour ?? "#f0b84a" }}>
      <span className="tl-strip" aria-hidden />
      {compact ? (
        <div className="flex min-w-0 flex-1 items-center gap-1 pr-2 pl-2">
          <button type="button" className="num h-[24px] w-4 shrink-0 cursor-pointer border-0 bg-transparent p-0 text-[9px] text-faint hover:text-bone" aria-label={`${index + 1}: select track ${t.name}`} title="Track settings" onClick={pick}>{index + 1}</button>
          {nameEl}
          {ms}
          {autoKey}
          {folderKey}
          {thaw}
          {fader}
        </div>
      ) : (
        <div className="flex min-w-0 flex-1 flex-col justify-center gap-[7px] py-1 pr-3 pl-3">
          <div className="flex items-baseline gap-2">
            <button type="button" className="num -my-[6px] h-[24px] cursor-pointer border-0 bg-transparent p-0 text-[9px] text-faint hover:text-bone" aria-label={`${String(index + 1).padStart(2, "0")}: select track ${t.name}`} title="Track settings" onClick={pick}>{String(index + 1).padStart(2, "0")}</button>
            {nameEl}
            <span className="num shrink-0 text-[11px] leading-none text-bone-dim" title="Track level">{db}</span>
          </div>
          <div className="flex items-center gap-1.5">
            {ms}
            {autoKey}
            {folderKey}
            {thaw}
            {fader}
            <button type="button" className="tl-x" aria-label="Reset level to 0 dB" title="Back to 0 dB" onClick={() => void actions.studioOp({ op: "setTrack", id: t.id, gainDb: 0 })}><X size={10} /></button>
            <button type="button" className="tl-x" aria-label={`Delete track ${t.name}`} title="Delete track" onClick={() => void actions.studioOp({ op: "removeTrack", id: t.id })}><Trash2 size={11} /></button>
          </div>
        </div>
      )}
    </div>
  );
}
