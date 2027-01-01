// The clip editor: the selected clip, zoomed to fill the dock, with its gain line and its fades under the pointer.
// Gain mode: drag the line up or down. Fades mode: drag the handles at the top corners. Every change is one edit in the history.
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useDpr } from "../hooks/useDpr";
import { actions } from "../lib/store";
import { dbToGain, fmtBars, type StudioClip, type StudioDoc } from "../lib/studio";
import { bridge } from "../services/audioBridge";
import { Segmented } from "./ui";

export type EditorMode = "gain" | "fades";
const DB_TOP = 12, DB_BOTTOM = -36;
const PAD = 10;

export function ClipEditorHeader({ doc, clip, mode, onMode }: { doc: StudioDoc; clip: StudioClip | null; mode: EditorMode; onMode: (m: EditorMode) => void }) {
  return (
    <>
      {clip && <span className="label mr-2 normal-case">Bar {fmtBars(doc, clip.start)} to {fmtBars(doc, clip.start + clip.length)}</span>}
      <Segmented id="editor-mode" value={mode} onChange={onMode} options={[{ value: "gain", label: "Gain" }, { value: "fades", label: "Fades" }]} />
    </>
  );
}

export function ClipEditor({ clip, colour, mode }: { clip: StudioClip | null; colour: string; mode: EditorMode }) {
  const box = useRef<HTMLDivElement>(null);
  const cv = useRef<HTMLCanvasElement>(null);
  const dpr = useDpr();
  const [size, setSize] = useState({ w: 600, h: 160 });
  const [peaks, setPeaks] = useState<{ key: string; data: Float32Array } | null>(null);
  /** The values being dragged, before they are committed. */
  const [live, setLive] = useState<{ gainDb?: number; fadeIn?: number; fadeOut?: number } | null>(null);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }));
    ro.observe(el);
    setSize({ w: el.clientWidth, h: el.clientHeight });
    return () => ro.disconnect();
  }, []);

  // the clip's own range of its file, at about two buckets a pixel
  const buckets = Math.max(32, Math.min(4000, Math.round(size.w - 2 * PAD)));
  const key = clip ? `${clip.media}:${clip.offset}:${clip.length}:${buckets}` : "";
  useEffect(() => {
    if (!clip) return;
    let alive = true;
    bridge.studioWaveform(clip.media, clip.offset, clip.offset + clip.length, buckets)
      .then((d) => { if (alive) setPeaks({ key, data: Float32Array.from(d) }); })
      .catch(() => {});
    return () => { alive = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key]);

  const gainDb = live?.gainDb ?? clip?.gainDb ?? 0;
  const fadeIn = live?.fadeIn ?? clip?.fadeIn ?? 0;
  const fadeOut = live?.fadeOut ?? clip?.fadeOut ?? 0;
  const W = size.w, H = size.h;
  const innerW = Math.max(10, W - 2 * PAD), innerH = Math.max(10, H - 2 * PAD);
  const yOfDb = (db: number) => PAD + (1 - (Math.min(DB_TOP, Math.max(DB_BOTTOM, db)) - DB_BOTTOM) / (DB_TOP - DB_BOTTOM)) * innerH;
  const dbOfY = (y: number) => Math.round((DB_BOTTOM + (1 - (y - PAD) / innerH) * (DB_TOP - DB_BOTTOM)) * 10) / 10;

  useLayoutEffect(() => {
    const c = cv.current;
    if (!c) return;
    c.width = Math.round(W * dpr); c.height = Math.round(H * dpr);
    const ctx = c.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.fillStyle = "#0f0e0c"; ctx.fillRect(0, 0, W, H);
    if (!clip) return;
    const mid = H / 2;
    const half = innerH / 2 - 2;
    // time grid: ten steps across the clip
    ctx.strokeStyle = "#1f1d19"; ctx.lineWidth = 1;
    for (let k = 1; k < 10; k++) { const x = Math.round(PAD + (innerW * k) / 10) + 0.5; ctx.beginPath(); ctx.moveTo(x, PAD); ctx.lineTo(x, H - PAD); ctx.stroke(); }
    ctx.fillStyle = "rgb(233 228 216 / 0.14)"; ctx.fillRect(PAD, mid - 0.5, innerW, 1);
    // the waveform, scaled by the gain and shaped by the fades
    const data = peaks && peaks.key === key ? peaks.data : null;
    if (data) {
      const n = data.length / 2;
      const gain = dbToGain(gainDb);
      ctx.fillStyle = `${colour}cc`;
      for (let px = 0; px < innerW; px++) {
        const b = Math.min(n - 1, Math.floor((px / innerW) * n));
        const frame = (px / innerW) * clip.length;
        let env = gain;
        if (fadeIn > 0 && frame < fadeIn) env *= frame / fadeIn;
        const rest = clip.length - frame;
        if (fadeOut > 0 && rest < fadeOut) env *= rest / fadeOut;
        const k = clip.reversed ? n - 1 - b : b;
        const lo = Math.max(-1, Math.min(1, data[k * 2] * env)), hi = Math.max(-1, Math.min(1, data[k * 2 + 1] * env));
        ctx.fillRect(PAD + px, mid - hi * half, 1, Math.max(1, (hi - lo) * half));
      }
    }
    // fades: the curve and what it takes away
    const fx = (f: number) => (f / clip.length) * innerW;
    ctx.strokeStyle = "#e9e4d8"; ctx.fillStyle = "rgb(15 14 12 / 0.5)"; ctx.lineWidth = 1.5;
    if (fadeIn > 0) { ctx.beginPath(); ctx.moveTo(PAD, H - PAD); ctx.lineTo(PAD + fx(fadeIn), PAD + 2); ctx.stroke(); ctx.lineTo(PAD, PAD + 2); ctx.closePath(); ctx.fill(); }
    if (fadeOut > 0) { ctx.beginPath(); ctx.moveTo(PAD + innerW - fx(fadeOut), PAD + 2); ctx.lineTo(PAD + innerW, H - PAD); ctx.stroke(); ctx.lineTo(PAD + innerW, PAD + 2); ctx.closePath(); ctx.fill(); }
    // the gain line
    const gy = yOfDb(gainDb);
    ctx.strokeStyle = mode === "gain" ? "#ff5a36" : "rgb(255 90 54 / 0.4)"; ctx.lineWidth = 1.5;
    ctx.setLineDash(mode === "gain" ? [] : [5, 4]);
    ctx.beginPath(); ctx.moveTo(PAD, gy); ctx.lineTo(PAD + innerW, gy); ctx.stroke(); ctx.setLineDash([]);
    ctx.font = "600 11px Inter, sans-serif"; ctx.textBaseline = "middle";
    const label = `Gain ${gainDb >= 0 ? "+" : "−"}${Math.abs(gainDb).toFixed(1)} dB`;
    const tw = ctx.measureText(label).width + 14;
    ctx.fillStyle = "rgb(13 12 10 / 0.85)"; ctx.fillRect(PAD + innerW / 2 - tw / 2, gy - (gy < 22 ? -6 : 24), tw, 18);
    ctx.fillStyle = "#e9e4d8"; ctx.fillText(label, PAD + innerW / 2 - tw / 2 + 7, gy - (gy < 22 ? -15 : 15));
    // handles
    const dot = (x: number, y: number, on: boolean) => { ctx.fillStyle = on ? "#ff5a36" : "#e9e4d8"; ctx.strokeStyle = "#11100e"; ctx.lineWidth = 1.5; ctx.beginPath(); ctx.arc(x, y, 5, 0, Math.PI * 2); ctx.fill(); ctx.stroke(); };
    if (mode === "gain") dot(PAD + innerW / 2, gy, true);
    else { dot(PAD + fx(fadeIn), PAD + 2, true); dot(PAD + innerW - fx(fadeOut), PAD + 2, true); }
  }, [clip, peaks, key, gainDb, fadeIn, fadeOut, mode, W, H, colour, innerW, innerH, dpr]); // eslint-disable-line react-hooks/exhaustive-deps

  const onDown = (e: React.PointerEvent<HTMLCanvasElement>) => {
    if (!clip || e.button !== 0) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const frameOf = (x: number) => Math.round(Math.min(clip.length, Math.max(0, ((x - rect.left - PAD) / innerW) * clip.length)));
    let target: "gain" | "in" | "out" | null = null;
    const x0 = e.clientX - rect.left, y0 = e.clientY - rect.top;
    if (mode === "gain") target = Math.abs(y0 - yOfDb(gainDb)) <= 12 ? "gain" : null;
    else {
      const inX = PAD + (fadeIn / clip.length) * innerW, outX = PAD + innerW - (fadeOut / clip.length) * innerW;
      target = Math.abs(x0 - inX) <= 12 && y0 < PAD + 24 ? "in" : Math.abs(x0 - outX) <= 12 && y0 < PAD + 24 ? "out" : null;
    }
    if (!target) return;
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    let cur = {} as { gainDb?: number; fadeIn?: number; fadeOut?: number };
    const move = (ev: PointerEvent) => {
      if (target === "gain") cur = { gainDb: Math.max(-150, Math.min(24, dbOfY(ev.clientY - rect.top))) };
      else if (target === "in") cur = { fadeIn: Math.min(clip.length - fadeOut, frameOf(ev.clientX)) };
      else cur = { fadeOut: Math.min(clip.length - fadeIn, clip.length - frameOf(ev.clientX)) };
      setLive(cur);
    };
    const up = () => {
      el.removeEventListener("pointermove", move); el.removeEventListener("pointerup", up); el.removeEventListener("pointercancel", up);
      setLive(null);
      if (cur.gainDb !== undefined && cur.gainDb !== clip.gainDb) void actions.studioOp({ op: "gain", clip: clip.id, db: cur.gainDb });
      if ((cur.fadeIn !== undefined && cur.fadeIn !== clip.fadeIn) || (cur.fadeOut !== undefined && cur.fadeOut !== clip.fadeOut)) {
        void actions.studioOp({ op: "fades", clip: clip.id, fadeIn: cur.fadeIn ?? clip.fadeIn, fadeOut: cur.fadeOut ?? clip.fadeOut });
      }
    };
    el.addEventListener("pointermove", move); el.addEventListener("pointerup", up); el.addEventListener("pointercancel", up);
    move(e.nativeEvent);
  };

  return (
    <div ref={box} className="relative h-full w-full" data-testid="clip-editor">
      <canvas
        ref={cv} className="absolute inset-0 block touch-none" style={{ width: W, height: H, cursor: clip ? (mode === "gain" ? "ns-resize" : "ew-resize") : "default" }}
        onPointerDown={onDown} aria-label={clip ? `Clip editor: ${mode === "gain" ? "drag the gain line" : "drag the fade handles"}` : "Clip editor"}
      />
      {!clip && <div className="label absolute inset-0 grid place-items-center">Select a clip</div>}
    </div>
  );
}
