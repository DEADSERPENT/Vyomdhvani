import { useEffect, useRef } from "react";
import { useCanvas } from "../hooks/useCanvas";
import { useWin } from "../hooks/useWin";
import { C } from "../lib/colors";
import { store } from "../lib/store";
import { ballistic, meterPos, vuIntegrate } from "./scales";
import { TOKENS, zoneFor } from "./tokens";

const MONO = "8.5px 'Martian Mono Variable', monospace";
const MONO_B = "9.5px 'Martian Mono Variable', monospace";
const MONO_S = "7.5px 'Martian Mono Variable', monospace";

/** Meter colour by level: oxide is healthy, bone is hot, amber is close, signal is at the ceiling. */
export const levelColor = (db: number) => C[zoneFor(db)];

const fmtDb = (db: number) => (db <= -99 ? "−∞" : `${db < 0 ? "−" : db > 0 ? "+" : ""}${Math.abs(db).toFixed(1)}`);

interface Ch { level: number; hold: number; holdAt: number; clip: boolean }

/** The smoked-glass window every meter sits in. */
function well(ctx: CanvasRenderingContext2D, w: number, h: number) {
  ctx.fillStyle = C.well;
  ctx.beginPath(); ctx.roundRect(0.5, 0.5, w - 1, h - 1, 2); ctx.fill();
  ctx.strokeStyle = "#23201b"; ctx.lineWidth = 1; ctx.stroke();
}

/**
 * Control 04, peak meter (design book sheet 15). Segmented vertical bars on a calibrated dBFS scale, one per channel,
 * a readout of the held peak above each bar, a peak-hold tick, a latching clip lamp, and a configurable range.
 * Oxide below -20, bone to -9, amber to -3, vermilion above. Click anywhere to clear the holds and the clip lamps.
 * Reads telemetry inside the animation frame, so it never re-renders React.
 */
export function PeakMeter({
  channels, labels, floorDb = TOKENS.meter.floorDb, holdMs = TOKENS.meter.holdMs, fallDbPerSec = TOKENS.meter.peakFallDbPerSec, className = "", ariaLabel = "Peak meter in dBFS", source,
}: {
  /** Indices into the engine's per-channel peaks. */
  channels?: number[]; labels?: string[]; floorDb?: number; holdMs?: number; fallDbPerSec?: number; className?: string; ariaLabel?: string;
  /** Override for the live values, dBFS per channel. Defaults to the engine's output peaks. */
  source?: () => number[];
}) {
  const st = useRef({ ch: [] as Ch[], last: performance.now() });
  const idx = channels ?? [0, 1];
  const names = labels ?? idx.map((i) => (i === 0 ? "L" : i === 1 ? "R" : String(i + 1)));
  const ticks = floorDb <= -60 ? [0, -6, -12, -18, -24, -36, -48, -60] : floorDb <= -48 ? [0, -6, -12, -24, -36, -48] : [0, -6, -12, -24, -36];

  const ref = useCanvas(
    (ctx, w, h, t) => {
      const s = st.current;
      const dt = Math.min(0.1, (t - s.last) / 1000);
      s.last = t;
      const live = source ? source() : store.get().status?.peaksDb ?? [];
      well(ctx, w, h);
      const n = idx.length;
      const readout = h >= 120;
      const top = readout ? 40 : 14, bottom = h - 18;
      const wide = w >= 120; // narrow meters keep the scale on the left only
      const left = wide ? 28 : 22, right = w - (wide ? 28 : 2);
      const pitch = Math.min(50, (right - left) / idx.length);
      const gx0 = left + ((right - left) - pitch * idx.length) / 2;
      const y = (db: number) => top + (1 - meterPos(db, floorDb)) * (bottom - top);
      ctx.font = MONO;
      ctx.textBaseline = "middle";
      for (const db of ticks) {
        const label = db === 0 ? "0" : `−${Math.abs(db)}`;
        ctx.fillStyle = C.bone;
        ctx.textAlign = "right";
        ctx.fillText(label, gx0 - 8, y(db));
        if (wide) {
          ctx.textAlign = "left";
          ctx.fillText(label, gx0 + pitch * idx.length + 8, y(db));
        }
      }
      const slot = pitch;
      const bw = Math.max(6, Math.min(14, slot * 0.7));
      for (let i = 0; i < n; i++) {
        const c = (s.ch[i] ??= { level: floorDb, hold: floorDb, holdAt: 0, clip: false });
        const target = Math.max(floorDb, live[idx[i]] ?? floorDb);
        c.level = ballistic(c.level, target, dt, fallDbPerSec);
        if (c.level >= c.hold) { c.hold = c.level; c.holdAt = t; } else if (t - c.holdAt > holdMs) c.hold = Math.max(c.level, c.hold - 30 * dt);
        if (target >= TOKENS.meter.clipThresholdDb) c.clip = true;
        const x = Math.round(gx0 + slot * i + (slot - bw) / 2);
        // segments: 3 px lit, 1 px gap, coloured by the level they stand for
        const lit = y(c.level);
        for (let yy = bottom - 3; yy >= top - 1; yy -= 4) {
          const db = floorDb + ((bottom - yy - 1.5) / (bottom - top)) * -floorDb;
          const colour = levelColor(db);
          const on = yy + 3 > lit;
          ctx.globalAlpha = on ? 1 : 0.1;
          ctx.fillStyle = colour;
          ctx.fillRect(x, yy, bw, 3);
        }
        ctx.globalAlpha = 1;
        if (c.hold > floorDb + 1) { ctx.fillStyle = levelColor(c.hold); ctx.fillRect(x, Math.round(y(c.hold)) - 1, bw, 2); }
        // clip lamp above the bar
        ctx.fillStyle = c.clip ? C.signal : "#2a2622";
        ctx.beginPath(); ctx.roundRect(x, top - 9, bw, 5, 1); ctx.fill();
        // held-peak readout
        if (readout) {
          const rw = Math.min(44, Math.max(34, slot - 6));
          const rx = Math.round(gx0 + slot * i + (slot - rw) / 2);
          const g = ctx.createLinearGradient(0, 8, 0, 26);
          g.addColorStop(0, "#0a0908"); g.addColorStop(1, "#12110e");
          ctx.fillStyle = g; ctx.beginPath(); ctx.roundRect(rx + 0.5, 8.5, rw, 18, 2); ctx.fill();
          ctx.strokeStyle = "#26231e"; ctx.stroke();
          ctx.font = MONO_B; ctx.textAlign = "center"; ctx.textBaseline = "middle";
          ctx.fillStyle = c.hold >= TOKENS.meter.clipThresholdDb - 0.4 || c.hold > -1 ? C.signal : C.bone;
          ctx.fillText(fmtDb(c.hold), rx + 0.5 + rw / 2, 18);
          ctx.font = MONO;
        }
        ctx.font = MONO_S;
        ctx.fillStyle = C.mute;
        ctx.textAlign = "center";
        ctx.fillText(names[i], x + bw / 2, h - 8);
        ctx.font = MONO;
      }
    },
    [idx.join(","), floorDb, holdMs, fallDbPerSec, source],
    true,
  );
  const reset = () => { st.current.ch.forEach((c) => { c.clip = false; c.hold = floorDb; }); };

  return (
    <canvas
      ref={ref} onClick={reset} role="img" aria-label={`${ariaLabel}. Click to clear peak hold and clip indicators.`}
      title="Peak meter, dBFS. Click to clear peak hold and clip lamps." className={`block cursor-pointer ${className}`}
    />
  );
}

/**
 * Control 12, gain-reduction meter. Hangs down from the 0 dB reference, fast attack, a short hold tick, and a
 * configurable range. Horizontal or vertical.
 */
export function GainReductionMeter({
  rangeDb = 12, orientation = "horizontal", className = "", holdMs = 1000, value, label = "Gain reduction", source = "limiter", caption,
}: {
  rangeDb?: number; orientation?: "horizontal" | "vertical"; className?: string; holdMs?: number;
  /** Which processor: the limiter (default) or the compressor. */
  source?: "limiter" | "compressor"; value?: () => number; label?: string;
  /** Short engraved caption under a vertical meter, e.g. "GR". */
  caption?: string;
}) {
  const st = useRef({ gr: 0, hold: 0, holdAt: 0, last: performance.now() });
  const horiz = orientation === "horizontal";
  const ref = useCanvas(
    (ctx, w, h, t) => {
      const s = st.current;
      const dt = Math.min(0.1, (t - s.last) / 1000);
      s.last = t;
      const target = Math.max(0, Math.min(rangeDb, value ? value() : source === "compressor" ? store.get().status?.compressorReductionDb ?? 0 : store.get().status?.gainReductionDb ?? 0));
      s.gr = target > s.gr ? target : Math.max(target, s.gr - TOKENS.meter.reductionFallDbPerSec * dt); // fast: 24 dB/s release
      if (s.gr >= s.hold) { s.hold = s.gr; s.holdAt = t; } else if (t - s.holdAt > holdMs) s.hold = Math.max(s.gr, s.hold - 18 * dt);
      ctx.font = MONO;
      ctx.textBaseline = "middle";
      const marks = rangeDb <= 6 ? [0, 1, 2, 3, 4, 5, 6].filter((v) => v <= rangeDb) : rangeDb <= 12 ? [0, 3, 6, 9, 12].filter((v) => v <= rangeDb) : [0, 6, 12, 18, 24].filter((v) => v <= rangeDb);
      if (horiz) {
        const x0 = 1, x1 = w - 1, by = 1, bh = h - 16;
        const x = (v: number) => x0 + (v / rangeDb) * (x1 - x0);
        ctx.fillStyle = C.well; ctx.fillRect(x0, by, x1 - x0, bh);
        ctx.fillStyle = C.amber; ctx.fillRect(x0 + 1, by + 1, x(s.gr) - x0 - 1, bh - 2);
        if (s.hold > 0.05) { ctx.fillStyle = C.bone; ctx.fillRect(x(s.hold) - 1, by, 1.5, bh); }
        ctx.strokeStyle = "#23201b"; ctx.strokeRect(x0 + 0.5, by + 0.5, x1 - x0 - 1, bh - 1);
        ctx.textAlign = "center";
        for (const v of marks) { ctx.fillStyle = C.bone; ctx.fillText(v === 0 ? "0" : `−${v}`, Math.min(x1 - 6, Math.max(x0 + 6, x(v))), h - 5); }
      } else {
        const y0 = 4, y1 = h - (caption ? 18 : 4), bw = Math.min(8, w - 22), bx = 2;
        const y = (v: number) => y0 + (v / rangeDb) * (y1 - y0);
        ctx.fillStyle = C.well; ctx.beginPath(); ctx.roundRect(bx + 0.5, y0 + 0.5, bw, y1 - y0, 1); ctx.fill();
        ctx.strokeStyle = "#23201b"; ctx.stroke();
        ctx.fillStyle = C.amber; ctx.fillRect(bx + 1.5, y0 + 1, bw - 2, y(s.gr) - y0);
        if (s.hold > 0.05) { ctx.fillStyle = C.bone; ctx.fillRect(bx + 1.5, y(s.hold) - 1, bw - 2, 1.5); }
        if (caption) { ctx.font = MONO_S; ctx.fillStyle = C.mute; ctx.textAlign = "left"; ctx.fillText(caption, bx, h - 8); ctx.font = MONO; }
        ctx.textAlign = "left";
        for (const v of marks) { ctx.fillStyle = C.bone; ctx.fillText(v === 0 ? "0" : `−${v}`, bx + bw + 6, Math.min(y1 - 5, Math.max(y0 + 5, y(v)))); }
      }
    },
    [rangeDb, orientation, holdMs, value, source, caption],
    true,
  );
  return <canvas ref={ref} role="img" aria-label={`${label}, 0 to ${rangeDb} dB`} title={`${label}, dB below the reference. Amber is the reduction, the white tick is the recent maximum.`} className={`block ${className}`} />;
}

/* ---------- VU meter: analogue face drawn on a 196 x 136 plate ---------- */

const VU_CX = 98, VU_CY = 139;
const A_LO = -47.7, A_HI = 47.7; // degrees either side of vertical
const AMP_LO = 0.1; // -20 VU
const AMP_HI = Math.pow(10, 3 / 20); // +3 VU
/** Needle angle for a reading in VU: the scale is linear in voltage, with 0 VU at about two thirds of the arc. */
const vuAngle = (vu: number) => {
  const amp = Math.pow(10, Math.max(-20, Math.min(3, vu)) / 20);
  return A_LO + ((amp - AMP_LO) / (AMP_HI - AMP_LO)) * (A_HI - A_LO);
};
const vp = (r: number, deg: number) => [VU_CX + r * Math.sin((deg * Math.PI) / 180), VU_CY - r * Math.cos((deg * Math.PI) / 180)] as const;
const vArc = (r: number, a: number, b: number) => {
  const [x0, y0] = vp(r, a), [x1, y1] = vp(r, b);
  return `M${x0.toFixed(2)} ${y0.toFixed(2)}A${r} ${r} 0 0 1 ${x1.toFixed(2)} ${y1.toFixed(2)}`;
};
const VU_MAJOR: [number, string][] = [[-20, "20"], [-10, "10"], [-7, "7"], [-5, "5"], [-3, "3"], [-2, "2"], [-1, "1"], [0, "0"], [1, "+1"], [2, "+2"], [3, "+3"]];
const VU_MINOR = [-19, -18, -17, -16, -15, -14, -13, -12, -11, -9, -8, -6, -4];

/**
 * Control 03, VU meter (design book sheet 15). An analogue face with a calibrated -20..+3 VU scale, 0 VU at a configurable
 * reference level. The needle integrates the engine's measured RMS level with VU ballistics (300 ms), so it shows the
 * average movement of the programme rather than every transient. The PK lamp lights on overs.
 */
export function VuMeter({
  referenceDb = -18, channel, className = "", label = "VU", source,
}: {
  /** dBFS that reads 0 VU. */
  referenceDb?: number; /** Channel index, or undefined for the louder of all channels. */ channel?: number; className?: string; label?: string;
  source?: () => number;
}) {
  const needle = useRef<SVGLineElement>(null);
  const lamp = useRef<SVGCircleElement>(null);
  const st = useRef({ db: -120, last: performance.now() });
  const win = useWin();
  useEffect(() => {
    let raf = 0;
    const loop = () => {
      // not the time the frame is given: on the second screen that one counts from when its window opened
      const s = st.current, t = performance.now();
      const dt = Math.min(0.1, (t - s.last) / 1000);
      s.last = t;
      const peaks = store.get().status?.rmsDb ?? [];
      const target = source ? source() : channel !== undefined ? peaks[channel] ?? -120 : peaks.length ? Math.max(...peaks) : -120;
      s.db = vuIntegrate(s.db, Number.isFinite(target) ? target : -120, dt);
      const vu = s.db - referenceDb;
      needle.current?.setAttribute("transform", `rotate(${vuAngle(vu).toFixed(2)} ${VU_CX} ${VU_CY})`);
      const over = vu > 3;
      if (lamp.current) { lamp.current.setAttribute("fill", over ? "#ff5a36" : "#2b2723"); lamp.current.setAttribute("filter", over ? "drop-shadow(0 0 3px #ff5a36)" : ""); }
      raf = win.requestAnimationFrame(loop);
    };
    raf = win.requestAnimationFrame(loop);
    return () => win.cancelAnimationFrame(raf);
  }, [referenceDb, channel, source, win]);
  const id = useRef(`vu${Math.random().toString(36).slice(2, 8)}`).current;
  const ch = channel === 0 ? "L" : channel === 1 ? "R" : "";
  return (
    <svg viewBox="0 0 196 136" role="img" aria-label={`${label} meter, 0 VU at ${referenceDb} dBFS`} className={`block ${className}`} preserveAspectRatio="xMidYMid meet">
      <title>{`VU, 0 VU = ${referenceDb} dBFS. RMS, 300 ms integration.`}</title>
      <defs>
        <linearGradient id={`${id}b`} x1="0" y1="0" x2="0" y2="1"><stop offset="0" stopColor="#3a3731" /><stop offset=".08" stopColor="#2a2823" /><stop offset=".92" stopColor="#1d1b18" /><stop offset="1" stopColor="#0e0d0b" /></linearGradient>
        <radialGradient id={`${id}f`} cx="50%" cy="105%" r="95%"><stop offset="0" stopColor="#3a2c1c" /><stop offset=".45" stopColor="#1f1913" /><stop offset="1" stopColor="#0f0d0b" /></radialGradient>
        <linearGradient id={`${id}h`} x1="0" y1="0" x2="0" y2="1"><stop offset="0" stopColor="#34312b" /><stop offset="1" stopColor="#141310" /></linearGradient>
        <linearGradient id={`${id}g`} x1="0" y1="0" x2="1" y2="1"><stop offset="0" stopColor="#fff" stopOpacity=".1" /><stop offset=".38" stopColor="#fff" stopOpacity=".03" /><stop offset=".39" stopColor="#fff" stopOpacity="0" /><stop offset="1" stopColor="#fff" stopOpacity="0" /></linearGradient>
        <clipPath id={`${id}c`}><rect x="7" y="7" width="182" height="116" /></clipPath>
      </defs>
      <rect x="7" y="7" width="182" height="116" rx="2" fill="rgb(0 0 0 / 0.25)" />
      <rect x=".5" y=".5" width="195" height="135" rx="4" fill={`url(#${id}b)`} stroke="#0a0908" />
      <rect x="1.5" y="1.5" width="193" height="133" rx="3" fill="none" stroke="rgb(255 255 255 / 0.06)" />
      {[[4.5, 4.5], [191.5, 4.5], [4.5, 131.5], [191.5, 131.5]].map(([x, y]) => <circle key={`${x}${y}`} cx={x} cy={y} r="2" fill="#4a463e" stroke="#0a0908" strokeWidth=".6" />)}
      <rect x="6" y="6" width="184" height="118" rx="3" fill="#0a0908" />
      <rect x="7" y="7" width="182" height="116" fill={`url(#${id}f)`} />
      <g clipPath={`url(#${id}c)`}>
        {/* the scale: black below 0 VU, red above */}
        <path d={vArc(107.97, A_LO, vuAngle(0))} fill="none" stroke="#e9e4d8" strokeWidth=".9" />
        <path d={vArc(107.97, vuAngle(0), A_HI)} fill="none" stroke="#ff5a36" strokeWidth=".9" />
        <path d={vArc(111.17, vuAngle(0) + 0.5, A_HI - 0.5)} fill="none" stroke="#ff5a36" strokeWidth="4.2" />
        <path d={vArc(94.97, -43, 43)} fill="none" stroke="#e9e4d8" strokeWidth=".5" />
        {VU_MINOR.map((v) => { const a = vuAngle(v); const [x0, y0] = vp(104, a), [x1, y1] = vp(108, a); return <line key={v} x1={x0} y1={y0} x2={x1} y2={y1} stroke="#e9e4d8" strokeWidth=".6" />; })}
        {VU_MAJOR.map(([v, text]) => {
          const a = vuAngle(v); const hot = v > 0;
          const [x0, y0] = vp(v >= 0 ? 104 : 101, a), [x1, y1] = vp(v >= 0 ? 116 : 108, a);
          const [tx, ty] = vp(v === -20 ? 122 : 121, a);
          return (
            <g key={v}>
              <line x1={x0} y1={y0} x2={x1} y2={y1} stroke={hot || v === 0 ? "#ff5a36" : "#e9e4d8"} strokeWidth={hot ? 1.1 : 0.9} />
              <text x={tx} y={ty} textAnchor="middle" dominantBaseline="middle" fontFamily="'Martian Mono Variable', monospace" fontSize={v === -20 || v === -10 ? 10 : 9} fill={hot ? "#ff5a36" : "#e9e4d8"} fontWeight={500}>{text}</text>
            </g>
          );
        })}
        {[[0.2, "20"], [0.4, "40"], [0.6, "60"], [0.8, "80"], [1, "100"]].map(([f, text]) => {
          const amp = Number(f);
          const a = A_LO + ((amp - AMP_LO) / (AMP_HI - AMP_LO)) * (A_HI - A_LO);
          const [tx, ty] = vp(86, a);
          return <text key={String(text)} x={tx} y={ty} textAnchor="middle" dominantBaseline="middle" fontFamily="'Martian Mono Variable', monospace" fontSize="6.5" fill="#a8a293">{text}</text>;
        })}
        <text x="14" y="102" fontFamily="'Instrument Serif', serif" fontStyle="italic" fontSize="26" fill="#e9e4d8" opacity=".85">VU</text>
        {ch && <text x="12" y="114" fontFamily="'Martian Mono Variable', monospace" fontSize="8" fill="#e9e4d8">{ch}</text>}
        <text x="170" y="114.5" textAnchor="end" fontFamily="'Martian Mono Variable', monospace" fontSize="6.5" fill="#a8a293" letterSpacing=".6">PK</text>
        <circle ref={lamp} cx="181" cy="114" r="2.6" fill="#2b2723" stroke="#0a0908" strokeWidth=".6" />
        {/* needle, emerging from behind the hub cover */}
        <line ref={needle} x1={VU_CX} y1={VU_CY} x2={VU_CX} y2={VU_CY - 115} stroke="#e9e4d8" strokeWidth="1" strokeLinecap="round" transform={`rotate(${vuAngle(-120)} ${VU_CX} ${VU_CY})`} />
        <path d="M48.5 123Q98 96.8 147.5 123Z" fill={`url(#${id}h)`} stroke="#0a0908" strokeWidth=".8" />
        <path d="M52.9 122.5Q98 98.5 143.1 122.5" fill="none" stroke="rgb(255 255 255 / 0.08)" strokeWidth=".8" />
      </g>
      <rect x="7" y="7" width="182" height="116" fill={`url(#${id}g)`} />
      <rect x="7" y="7" width="182" height="116" fill="none" stroke="rgb(0 0 0 / 0.25)" strokeWidth="3" />
      <circle cx="98" cy="129.5" r="2.8" fill="#3c3832" stroke="#0a0908" strokeWidth=".6" />
    </svg>
  );
}

/**
 * Correlation meter (design book sheet 15). A left/right correlation bar from -1 (out of phase) to +1 (mono) with the
 * reading above it. Oxide fill while in phase; vermilion tint on the out-of-phase side.
 */
export function CorrelationMeter({ value, label = "L/R correlation", className = "" }: { value: number | null; label?: string; className?: string }) {
  const v = value === null || !Number.isFinite(value) ? 0 : Math.max(-1, Math.min(1, value));
  const pos = ((v + 1) / 2) * 100;
  const good = v >= 0.5, warn = v < 0.5 && v >= 0;
  const colour = good ? "var(--color-oxide)" : warn ? "var(--color-amber)" : "var(--color-signal)";
  return (
    <div className={className} role="img" aria-label={`${label}, ${value === null ? "no reading" : v.toFixed(3)}`}>
      <div className="flex items-baseline justify-between">
        <span className="label">{label}</span>
        <span className="num text-[13px]" style={{ color: colour }}>{value === null ? "—" : `${v >= 0 ? "+" : "−"}${Math.abs(v).toFixed(3)}`}</span>
      </div>
      <div className="relative mt-1.5 h-[14px] rounded-[2px] border border-[#23201b] bg-well">
        <span className="absolute inset-y-0 left-0 bg-[#2a1510]" style={{ width: "25%", opacity: 0.8 }} />
        <span className="absolute inset-y-[5px]" style={{ left: "50%", width: `${Math.max(0, pos - 50)}%`, background: colour }} />
        <span className="absolute inset-y-[5px]" style={{ left: `${pos}%`, width: `${Math.max(0, 50 - pos)}%`, transform: "translateX(-100%)", background: colour }} />
        <span className="absolute inset-y-[-1px] w-[2px] bg-bone" style={{ left: `calc(${pos}% - 1px)` }} />
      </div>
      <div className="relative h-[8px] border-x border-[#4b463d]">
        {Array.from({ length: 21 }, (_, i) => <i key={i} className="absolute top-0 block w-px bg-[#38342d]" style={{ left: `${i * 5}%`, height: i % 5 === 0 ? 7 : 4 }} />)}
      </div>
      <div className="mt-0.5 flex justify-between font-mono text-[8px] tracking-[0.1em] text-bone-dim uppercase"><span>−1 out of phase</span><span>0 wide</span><span>mono +1</span></div>
    </div>
  );
}
