import { useEffect, useRef, useState } from "react";
import { useCanvas } from "../hooks/useCanvas";
import { C } from "../lib/colors";
import { clamp, fmtHz } from "../lib/format";
import { actions, eqOf, useStore } from "../lib/store";
import { bridge } from "../services/audioBridge";
import type { Spectrum } from "../services/types";

const PAD = { l: 38, r: 14, t: 12, b: 24 };
const DB_RANGE = 18;
const FREQS = [20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000];
const POINTS = 256;

const xOf = (f: number, w: number) => PAD.l + (Math.log10(f / 20) / 3) * (w - PAD.l - PAD.r);
const fOf = (x: number, w: number) => 20 * 10 ** (((x - PAD.l) / (w - PAD.l - PAD.r)) * 3);
const yOf = (db: number, h: number) => PAD.t + (1 - (db + DB_RANGE) / (2 * DB_RANGE)) * (h - PAD.t - PAD.b);
/** The spectrum is drawn on its own scale, under the response: 0 dBFS at the top, this many dB below at the bottom. */
const SPEC_RANGE = 90;
const specY = (db: number, h: number) => PAD.t + (1 - (clamp(db, -SPEC_RANGE, 0) + SPEC_RANGE) / SPEC_RANGE) * (h - PAD.t - PAD.b);
const dbOf = (y: number, h: number) => (1 - (y - PAD.t) / (h - PAD.t - PAD.b)) * 2 * DB_RANGE - DB_RANGE;

export function EqCurve({ selected, onSelect }: { selected: number | null; onSelect: (i: number) => void }) {
  const bands = useStore((s) => eqOf(s.params, s.eqChannel));
  /** The other curves in use, drawn faintly behind the one being shaped. */
  const params = useStore((s) => s.params), channel = useStore((s) => s.eqChannel);
  const [others, setOthers] = useState<number[][]>([]);
  const rate = useStore((s) => s.track?.outputRate ?? 48000);
  const [curve, setCurve] = useState<number[]>([]);
  const solo = useStore((s) => s.params.eqSolo ?? null);
  const playing = useStore((s) => s.status?.state === "playing");
  const [spectrum, setSpectrum] = useState<Spectrum | null>(null);
  const smooth = useRef<{ pre: number[]; post: number[] } | null>(null);

  // The live spectrum of the source and of the output, measured by the engine while it plays. Smoothed here
  // (fast rise, slower fall) so it is readable; the numbers themselves are the engine's.
  useEffect(() => {
    if (!playing) return;
    let live = true;
    const tick = async () => {
      const s = await bridge.spectrum().catch(() => null);
      if (!live || !s) return;
      const prev = smooth.current;
      const mix = (cur: number[], old: number[] | undefined) => cur.map((v, i) => (old && old[i] !== undefined ? (v > old[i] ? v : old[i] * 0.72 + v * 0.28) : v));
      smooth.current = { pre: mix(s.pre, prev?.pre), post: mix(s.post, prev?.post) };
      setSpectrum({ ...s, ...smooth.current });
    };
    void tick();
    const id = window.setInterval(() => void tick(), 70);
    return () => {
      live = false;
      window.clearInterval(id);
    };
  }, [playing]);
  const dragging = useRef<number | null>(null);
  const size = useRef({ w: 1, h: 1 });

  // The curve comes from the same coefficient code the audio path runs.
  useEffect(() => {
    let live = true;
    const t = window.setTimeout(() => {
      bridge.eqResponse(bands, POINTS, rate).then((c) => live && setCurve(c)).catch(() => {});
    }, 20);
    return () => {
      live = false;
      window.clearTimeout(t);
    };
  }, [bands, rate]);

  useEffect(() => {
    const own = params.eqChannels ?? [];
    const rest = [...(channel === null || !own[channel] ? [] : [params.eq]), ...own.filter((c, i): c is typeof bands => !!c && i !== channel)];
    if (!rest.length) { setOthers((o) => (o.length ? [] : o)); return; }
    let live = true;
    const t = window.setTimeout(() => void Promise.all(rest.map((b) => bridge.eqResponse(b, POINTS, rate))).then((c) => live && setOthers(c)).catch(() => {}), 30);
    return () => { live = false; window.clearTimeout(t); };
  }, [params.eq, params.eqChannels, channel, rate]);

  const ref = useCanvas(
    (ctx, w, h) => {
      size.current = { w, h };
      ctx.font = "9px 'Martian Mono Variable', monospace";
      ctx.textBaseline = "middle";
      // grid
      for (let db = -DB_RANGE; db <= DB_RANGE; db += 6) {
        const y = Math.round(yOf(db, h)) + 0.5;
        ctx.strokeStyle = db === 0 ? C.ruleStrong : C.rule;
        ctx.beginPath(); ctx.moveTo(PAD.l, y); ctx.lineTo(w - PAD.r, y); ctx.stroke();
        ctx.fillStyle = db === 0 ? C.boneDim : C.mute;
        ctx.textAlign = "right";
        ctx.fillText(`${db > 0 ? "+" : ""}${db}`, PAD.l - 8, y);
      }
      ctx.textAlign = "center";
      for (const f of FREQS) {
        const x = Math.round(xOf(f, w)) + 0.5;
        ctx.strokeStyle = C.rule;
        ctx.beginPath(); ctx.moveTo(x, PAD.t); ctx.lineTo(x, h - PAD.b); ctx.stroke();
        ctx.fillStyle = C.mute;
        ctx.fillText(fmtHz(f), x, h - 9);
      }
      // spectrum: source (outline) and output (filled), measured by the engine
      if (spectrum && spectrum.freqs.length > 1) {
        const trace = (vals: number[]) => spectrum.freqs.map((f, i) => [xOf(f, w), specY(vals[i] ?? -SPEC_RANGE, h)] as const);
        const bottom = h - PAD.b;
        const post = trace(spectrum.post);
        ctx.beginPath();
        ctx.moveTo(post[0][0], bottom);
        post.forEach(([x, y]) => ctx.lineTo(x, y));
        ctx.lineTo(post[post.length - 1][0], bottom);
        ctx.closePath();
        ctx.fillStyle = "rgba(255, 90, 54, 0.14)";
        ctx.fill();
        ctx.beginPath();
        post.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
        ctx.strokeStyle = "rgba(255, 90, 54, 0.6)";
        ctx.stroke();
        const pre = trace(spectrum.pre);
        ctx.beginPath();
        pre.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
        ctx.strokeStyle = "rgba(233, 228, 216, 0.38)";
        ctx.stroke();
      }
      for (const c of others) {
        ctx.beginPath();
        c.forEach((db, i) => { const x = xOf(20 * 1000 ** (i / (c.length - 1)), w), y = yOf(clamp(db, -DB_RANGE, DB_RANGE), h); if (i) ctx.lineTo(x, y); else ctx.moveTo(x, y); });
        ctx.strokeStyle = "rgba(111, 205, 191, 0.32)";
        ctx.stroke();
      }
      // response
      if (curve.length > 1) {
        const pts = curve.map((db, i) => [xOf(20 * 1000 ** (i / (curve.length - 1)), w), yOf(clamp(db, -DB_RANGE, DB_RANGE), h)] as const);
        ctx.beginPath();
        ctx.moveTo(pts[0][0], yOf(0, h));
        pts.forEach(([x, y]) => ctx.lineTo(x, y));
        ctx.lineTo(pts[pts.length - 1][0], yOf(0, h));
        ctx.closePath();
        ctx.fillStyle = "rgba(111, 205, 191, 0.10)";
        ctx.fill();
        ctx.beginPath();
        pts.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
        ctx.strokeStyle = C.oxide;
        ctx.lineWidth = 1.6;
        ctx.stroke();
        ctx.lineWidth = 1;
      }
      // nodes
      bands.forEach((b, i) => {
        const x = xOf(b.freq, w), y = yOf(clamp(b.gainDb, -DB_RANGE, DB_RANGE), h);
        const sel = i === selected;
        ctx.beginPath();
        ctx.arc(x, y, sel ? 8 : 6, 0, Math.PI * 2);
        const off = b.enabled === false;
        ctx.globalAlpha = off ? 0.4 : solo !== null && solo !== i ? 0.55 : 1;
        ctx.fillStyle = Math.abs(b.gainDb) > 0.05 && !off ? (sel ? C.signal : C.bone) : C.ink;
        ctx.fill();
        ctx.strokeStyle = solo === i ? C.oxide : sel ? C.signal : C.boneDim;
        ctx.lineWidth = sel ? 2 : 1.2;
        ctx.stroke();
        ctx.lineWidth = 1;
        ctx.fillStyle = Math.abs(b.gainDb) > 0.05 ? C.ink : C.boneDim;
        ctx.textAlign = "center";
        ctx.fillText(String(i + 1), x, y + 0.5);
        ctx.globalAlpha = 1;
      });
    },
    [curve, others, bands, selected, spectrum, solo],
  );

  const local = (e: React.MouseEvent) => {
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    return { x: e.clientX - r.left, y: e.clientY - r.top };
  };

  const hit = (x: number, y: number) => {
    const { w, h } = size.current;
    let best = -1, bestD = 16;
    bands.forEach((b, i) => {
      const d = Math.hypot(xOf(b.freq, w) - x, yOf(clamp(b.gainDb, -DB_RANGE, DB_RANGE), h) - y);
      if (d < bestD) { best = i; bestD = d; }
    });
    return best;
  };

  return (
    <canvas
      ref={ref} className="block h-full w-full cursor-crosshair touch-none" role="img"
      aria-label="Equaliser response. Drag a band node to change frequency and gain; scroll to change Q."
      onPointerDown={(e) => {
        const { x, y } = local(e);
        const i = hit(x, y);
        if (i >= 0) {
          dragging.current = i;
          onSelect(i);
          e.currentTarget.setPointerCapture(e.pointerId);
        }
      }}
      onPointerMove={(e) => {
        const i = dragging.current;
        if (i === null) return;
        const { x, y } = local(e);
        const { w, h } = size.current;
        actions.patchBand(i, { freq: clamp(fOf(x, w), 20, 20000), gainDb: clamp(dbOf(y, h), -DB_RANGE, DB_RANGE) });
      }}
      onPointerUp={() => (dragging.current = null)}
      onDoubleClick={(e) => {
        const { x, y } = local(e);
        const i = hit(x, y);
        if (i >= 0) actions.patchBand(i, { gainDb: 0 });
      }}
      onWheel={(e) => {
        if (selected === null) return;
        const b = bands[selected];
        if (b) actions.patchBand(selected, { q: clamp(b.q * Math.exp(-e.deltaY * 0.0012), 0.2, 12) });
      }}
    />
  );
}
