import { useRef } from "react";
import { useCanvas } from "../hooks/useCanvas";
import { C } from "../lib/colors";
import { fmtTime } from "../lib/format";
import { actions, store, useStore } from "../lib/store";

/**
 * Min/max waveform summary with a time ruler and a live playhead. The summary is computed in Rust
 * (decimated to ~1400 bins); the playhead is drawn from telemetry in its own rAF layer, so the
 * waveform itself only repaints on resize or new data.
 */
export function WaveformCanvas({ data, duration, className = "" }: { data: Float32Array | null; duration: number | null; className?: string }) {
  const dragging = useRef(false);
  // Whole seconds only: assistive tech needs a current value, not 30 updates a second.
  const nowSecs = useStore((s) => Math.floor(s.status?.positionSecs ?? 0));

  const waveRef = useCanvas(
    (ctx, w, h) => {
      const mid = h / 2;
      const rulerH = 18;
      // ruler
      ctx.font = "11px 'Martian Mono Variable', monospace";
      ctx.textBaseline = "top";
      ctx.fillStyle = C.mute;
      ctx.strokeStyle = C.rule;
      if (duration) {
        const targetTicks = Math.max(4, Math.floor(w / 110));
        const steps = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600];
        const step = steps.find((s) => duration / s <= targetTicks) ?? 600;
        for (let t = 0; t <= duration; t += step) {
          const x = Math.round((t / duration) * (w - 1)) + 0.5;
          ctx.beginPath();
          ctx.moveTo(x, 0);
          ctx.lineTo(x, 6);
          ctx.stroke();
          ctx.fillText(fmtTime(t, false), x + 4, 2);
        }
      }
      // centre line + -6 dB guides
      ctx.strokeStyle = C.rule;
      ctx.beginPath();
      ctx.moveTo(0, mid + rulerH / 2);
      ctx.lineTo(w, mid + rulerH / 2);
      ctx.stroke();
      if (!data || data.length < 4) {
        ctx.fillStyle = C.mute;
        ctx.textAlign = "center";
        ctx.fillText(data === null ? "LOADING SUMMARY" : "NO DATA", w / 2, mid + rulerH / 2 - 4);
        return;
      }
      const bins = data.length / 2;
      const cy = mid + rulerH / 2;
      const amp = (h - rulerH) / 2 - 4;
      ctx.fillStyle = C.bone;
      for (let x = 0; x < w; x++) {
        const b0 = Math.floor((x / w) * bins), b1 = Math.max(b0 + 1, Math.floor(((x + 1) / w) * bins));
        let lo = 0, hi = 0;
        for (let b = b0; b < b1 && b < bins; b++) {
          lo = Math.min(lo, data[b * 2]);
          hi = Math.max(hi, data[b * 2 + 1]);
        }
        const y0 = cy - Math.min(1, hi) * amp, y1 = cy - Math.max(-1, lo) * amp;
        ctx.globalAlpha = 0.85;
        ctx.fillRect(x, y0, 1, Math.max(1, y1 - y0));
      }
      ctx.globalAlpha = 1;
    },
    [data, duration],
  );

  const headRef = useCanvas(
    (ctx, w, h) => {
      const st = store.get().status;
      if (!st || !duration) return;
      const x = Math.round(Math.min(1, st.positionSecs / duration) * (w - 1)) + 0.5;
      // played region wash
      ctx.fillStyle = "rgba(255, 90, 54, 0.10)";
      ctx.fillRect(0, 18, x, h - 18);
      ctx.strokeStyle = C.signal;
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(x, 0);
      ctx.lineTo(x, h);
      ctx.stroke();
      ctx.fillStyle = C.signal;
      ctx.beginPath();
      ctx.moveTo(x - 4, 0);
      ctx.lineTo(x + 4, 0);
      ctx.lineTo(x, 6);
      ctx.closePath();
      ctx.fill();
    },
    [duration],
    true,
  );

  const seekFrom = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!duration) return;
    const r = e.currentTarget.getBoundingClientRect();
    void actions.seek(Math.max(0, Math.min(1, (e.clientX - r.left) / r.width)) * duration);
  };

  return (
    <div
      className={`relative cursor-crosshair touch-none ${className}`}
      onPointerDown={(e) => {
        dragging.current = true;
        e.currentTarget.setPointerCapture(e.pointerId);
        seekFrom(e);
      }}
      onPointerMove={(e) => dragging.current && seekFrom(e)}
      onPointerUp={() => (dragging.current = false)}
      role="slider"
      aria-label="Playback position"
      aria-valuemin={0}
      aria-valuemax={Math.floor(duration ?? 0)}
      aria-valuenow={nowSecs}
      aria-valuetext={`${fmtTime(nowSecs, false)} of ${fmtTime(duration ?? 0, false)}`}
      tabIndex={duration ? 0 : -1}
      onKeyDown={(e) => {
        if (!duration) return;
        const step = e.shiftKey ? 15 : 5;
        if (e.key === "ArrowRight" || e.key === "ArrowUp") actions.nudge(step);
        else if (e.key === "ArrowLeft" || e.key === "ArrowDown") actions.nudge(-step);
        else if (e.key === "Home") void actions.seek(0);
        else if (e.key === "End") void actions.seek(Math.max(0, duration - 1));
        else return;
        e.preventDefault();
        e.stopPropagation(); // the global ArrowLeft/Right shortcut must not seek a second time
      }}
    >
      <canvas ref={waveRef} className="absolute inset-0 h-full w-full" />
      <canvas ref={headRef} className="pointer-events-none absolute inset-0 h-full w-full" />
    </div>
  );
}
