import { useRef } from "react";
import { useCanvas } from "../hooks/useCanvas";
import { C } from "../lib/colors";
import { store } from "../lib/store";
import { ballistic, meterPos, vuIntegrate } from "./scales";
import { TOKENS, zoneFor } from "./tokens";

const MONO = "10px 'Martian Mono Variable', monospace";

/** Meter colour by level: oxide is healthy, bone is hot, amber is close, signal is at the ceiling. */
export const levelColor = (db: number) => C[zoneFor(db)];

interface Ch { level: number; hold: number; holdAt: number; clip: boolean }

/**
 * Control 04, peak meter. Segmented vertical bars on a calibrated dBFS scale, one per channel (left and right are
 * separate), a peak-hold tick, a latching clip lamp, and a configurable range. Click anywhere on the meter to clear
 * the holds and the clip lamps. Reads telemetry inside the animation frame, so it never re-renders React.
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
  const ticks = floorDb <= -60 ? [0, -6, -12, -24, -36, -48, -60] : floorDb <= -48 ? [0, -6, -12, -24, -36, -48] : [0, -6, -12, -24, -36];

  const ref = useCanvas(
    (ctx, w, h, t) => {
      const s = st.current;
      const dt = Math.min(0.1, (t - s.last) / 1000);
      s.last = t;
      const live = source ? source() : store.get().status?.peaksDb ?? [];
      const top = 16, bottom = h - 16, left = 26, right = w - 4;
      const y = (db: number) => top + (1 - meterPos(db, floorDb)) * (bottom - top);
      ctx.font = MONO;
      ctx.textBaseline = "middle";
      ctx.textAlign = "right";
      for (const db of ticks) {
        ctx.fillStyle = db === 0 ? C.signal : C.mute;
        ctx.fillText(db === 0 ? "0" : String(db), left - 5, y(db));
        ctx.fillStyle = db === 0 ? C.signalDim : C.rule;
        ctx.fillRect(left, Math.round(y(db)), right - left, 1);
      }
      const n = idx.length;
      const slot = (right - left) / n;
      const bw = Math.max(6, Math.min(16, slot * 0.6));
      for (let i = 0; i < n; i++) {
        const c = (s.ch[i] ??= { level: floorDb, hold: floorDb, holdAt: 0, clip: false });
        const target = Math.max(floorDb, live[idx[i]] ?? floorDb);
        c.level = ballistic(c.level, target, dt, fallDbPerSec);
        if (c.level >= c.hold) { c.hold = c.level; c.holdAt = t; } else if (t - c.holdAt > holdMs) c.hold = Math.max(c.level, c.hold - 30 * dt);
        if (target >= TOKENS.meter.clipThresholdDb) c.clip = true;
        const x = left + slot * i + (slot - bw) / 2;
        for (let yy = bottom; yy > y(c.level); yy -= 3) {
          const db = floorDb + ((bottom - yy) / (bottom - top)) * -floorDb;
          ctx.fillStyle = levelColor(db);
          ctx.fillRect(x, yy - 2, bw, 2);
        }
        if (c.hold > floorDb + 1) { ctx.fillStyle = c.hold > -1 ? C.signal : C.bone; ctx.fillRect(x - 1, y(c.hold) - 1, bw + 2, 1.5); }
        // clip lamp over the bar
        ctx.fillStyle = c.clip ? C.signal : C.rule;
        ctx.fillRect(x, 3, bw, 7);
        ctx.fillStyle = C.mute;
        ctx.textAlign = "center";
        ctx.fillText(names[i], x + bw / 2, h - 6);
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
  rangeDb = 12, orientation = "horizontal", className = "", holdMs = 1000, value, label = "Gain reduction", source = "limiter",
}: {
  rangeDb?: number; orientation?: "horizontal" | "vertical"; className?: string; holdMs?: number;
  /** Which processor: the limiter (default) or the compressor. */
  source?: "limiter" | "compressor"; value?: () => number; label?: string;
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
      const pad = 22;
      const marks = rangeDb <= 6 ? [0, 1, 2, 3, 4, 5, 6].filter((v) => v <= rangeDb) : rangeDb <= 12 ? [0, 3, 6, 9, 12].filter((v) => v <= rangeDb) : [0, 6, 12, 18, 24].filter((v) => v <= rangeDb);
      if (horiz) {
        const x0 = 4, x1 = w - 4, by = 4, bh = h - 18;
        const x = (v: number) => x0 + (v / rangeDb) * (x1 - x0);
        ctx.fillStyle = C.ink; ctx.fillRect(x0, by, x1 - x0, bh);
        ctx.fillStyle = C.amber; ctx.fillRect(x0, by + 1, x(s.gr) - x0, bh - 2);
        if (s.hold > 0.05) { ctx.fillStyle = C.bone; ctx.fillRect(x(s.hold) - 1, by, 1.5, bh); }
        ctx.strokeStyle = C.rule; ctx.strokeRect(x0 + 0.5, by + 0.5, x1 - x0 - 1, bh - 1);
        ctx.fillStyle = C.signal; ctx.fillRect(x0, by, 1.5, bh); // zero-reduction reference
        ctx.textAlign = "center";
        for (const v of marks) { ctx.fillStyle = C.mute; ctx.fillText(v === 0 ? "0" : `−${v}`, Math.min(x1 - 6, Math.max(x0 + 4, x(v))), h - 6); }
      } else {
        const y0 = 4, y1 = h - 4, bx = pad, bw = w - pad - 4;
        const y = (v: number) => y0 + (v / rangeDb) * (y1 - y0);
        ctx.fillStyle = C.ink; ctx.fillRect(bx, y0, bw, y1 - y0);
        ctx.fillStyle = C.amber; ctx.fillRect(bx + 1, y0, bw - 2, y(s.gr) - y0);
        if (s.hold > 0.05) { ctx.fillStyle = C.bone; ctx.fillRect(bx, y(s.hold) - 1, bw, 1.5); }
        ctx.strokeStyle = C.rule; ctx.strokeRect(bx + 0.5, y0 + 0.5, bw - 1, y1 - y0 - 1);
        ctx.fillStyle = C.signal; ctx.fillRect(bx, y0, bw, 1.5);
        ctx.textAlign = "right";
        for (const v of marks) { ctx.fillStyle = C.mute; ctx.fillText(v === 0 ? "0" : `−${v}`, bx - 4, Math.min(y1 - 5, Math.max(y0 + 5, y(v)))); }
      }
    },
    [rangeDb, orientation, holdMs, value, source],
    true,
  );
  return <canvas ref={ref} role="img" aria-label={`${label}, 0 to ${rangeDb} dB`} title={`${label}, dB below the reference. Amber is the reduction, the white tick is the recent maximum.`} className={`block ${className}`} />;
}

/**
 * Control 03, VU meter. An analogue-style needle with a calibrated -20..+3 VU scale and 0 VU at a configurable
 * reference level. The needle integrates the engine's measured RMS level with VU ballistics (300 ms), so it shows the
 * average movement of the programme rather than every transient.
 */
export function VuMeter({
  referenceDb = -18, channel, className = "", label = "VU", source,
}: {
  /** dBFS that reads 0 VU. */
  referenceDb?: number; /** Channel index, or undefined for the louder of all channels. */ channel?: number; className?: string; label?: string;
  source?: () => number;
}) {
  const st = useRef({ db: -120, last: performance.now() });
  const ref = useCanvas(
    (ctx, w, h, t) => {
      const s = st.current;
      const dt = Math.min(0.1, (t - s.last) / 1000);
      s.last = t;
      const peaks = store.get().status?.rmsDb ?? [];
      const target = source ? source() : channel !== undefined ? peaks[channel] ?? -120 : peaks.length ? Math.max(...peaks) : -120;
      s.db = vuIntegrate(s.db, Number.isFinite(target) ? target : -120, dt);
      const vu = s.db - referenceDb; // VU units: dB relative to the reference
      const cx = w / 2, cy = h - 10, r = Math.min(w / 2 - 10, h - 24);
      const a0 = (-52 * Math.PI) / 180 - Math.PI / 2, a1 = (52 * Math.PI) / 180 - Math.PI / 2;
      const ang = (v: number) => a0 + ((Math.max(-20, Math.min(3, v)) + 20) / 23) * (a1 - a0);
      ctx.font = MONO;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      // red zone above 0 VU
      ctx.lineWidth = 3;
      ctx.strokeStyle = C.rule; ctx.beginPath(); ctx.arc(cx, cy, r, ang(-20), ang(0)); ctx.stroke();
      ctx.strokeStyle = C.signal; ctx.beginPath(); ctx.arc(cx, cy, r, ang(0), ang(3)); ctx.stroke();
      ctx.lineWidth = 1;
      for (const v of [-20, -10, -7, -5, -3, -2, -1, 0, 1, 2, 3]) {
        const major = [-20, -10, -5, 0, 3].includes(v);
        const a = ang(v);
        const r0 = r - (major ? 9 : 5), r1 = r + 4;
        ctx.strokeStyle = v >= 0 ? C.signal : C.boneDim;
        ctx.beginPath(); ctx.moveTo(cx + Math.cos(a) * r0, cy + Math.sin(a) * r0); ctx.lineTo(cx + Math.cos(a) * r1, cy + Math.sin(a) * r1); ctx.stroke();
        if (major) { ctx.fillStyle = v >= 0 ? C.signal : C.mute; ctx.fillText(v > 0 ? `+${v}` : String(v), cx + Math.cos(a) * (r - 19), cy + Math.sin(a) * (r - 19)); }
      }
      ctx.fillStyle = C.mute;
      ctx.fillText(label, cx, cy - r * 0.42);
      // needle
      const a = ang(vu);
      ctx.strokeStyle = C.bone; ctx.lineWidth = 1.6;
      ctx.beginPath(); ctx.moveTo(cx, cy); ctx.lineTo(cx + Math.cos(a) * (r - 3), cy + Math.sin(a) * (r - 3)); ctx.stroke();
      ctx.fillStyle = C.panel; ctx.strokeStyle = C.ruleStrong; ctx.lineWidth = 1;
      ctx.beginPath(); ctx.arc(cx, cy, 4, 0, Math.PI * 2); ctx.fill(); ctx.stroke();
    },
    [referenceDb, channel, label, source],
    true,
  );
  return <canvas ref={ref} role="img" aria-label={`${label} meter, 0 VU at ${referenceDb} dBFS`} title={`VU, 0 VU = ${referenceDb} dBFS. RMS, 300 ms integration.`} className={`block ${className}`} />;
}
