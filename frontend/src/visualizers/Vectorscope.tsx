import { useEffect, useRef, useState } from "react";
import { useCanvas } from "../hooks/useCanvas";
import { C } from "../lib/colors";
import { bridge } from "../services/audioBridge";
import type { Scope } from "../services/types";

/** Where a left and right sample lands: mid up, side across (a mono signal is a vertical line). */
export function scopePoint(l: number, r: number): [number, number] {
  const k = Math.SQRT1_2;
  return [(l - r) * k, (l + r) * k];
}

/** What the correlation reading means, in words. */
export function correlationLabel(c: number): string {
  return c > 0.9 ? "near mono" : c > 0.3 ? "good stereo" : c > -0.2 ? "very wide" : "out of phase";
}

/**
 * Vectorscope of the engine's output (post limiter): left and right plotted as mid against side, with a faint
 * trail of earlier frames. Alongside it, the correlation from the same window, as a meter from -1 to +1.
 */
export function Vectorscope({ active }: { active: boolean }) {
  const [scope, setScope] = useState<Scope | null>(null);
  const latest = useRef<Scope | null>(null);
  latest.current = scope;

  useEffect(() => {
    if (!active) return;
    let live = true;
    const tick = async () => {
      const s = await bridge.scope().catch(() => null);
      if (live && s) setScope(s);
    };
    void tick();
    const id = window.setInterval(() => void tick(), 50);
    return () => {
      live = false;
      window.clearInterval(id);
    };
  }, [active]);

  const ref = useCanvas(
    (ctx, w, h) => {
      const cx = w / 2, cy = h / 2, rad = Math.max(1, Math.min(w, h) / 2 - 22);
      if (w < 8 || h < 8) return;
      ctx.font = "8.5px 'Martian Mono Variable', monospace";
      ctx.textBaseline = "middle";
      ctx.strokeStyle = C.rule;
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.arc(cx, cy, rad, 0, Math.PI * 2);
      ctx.moveTo(cx - rad, cy); ctx.lineTo(cx + rad, cy);
      ctx.moveTo(cx, cy - rad); ctx.lineTo(cx, cy + rad);
      ctx.stroke();
      // the L and R axes sit at 45 degrees
      ctx.setLineDash([3, 4]);
      ctx.beginPath();
      const d = rad * Math.SQRT1_2;
      ctx.moveTo(cx - d, cy + d); ctx.lineTo(cx + d, cy - d);
      ctx.moveTo(cx - d, cy - d); ctx.lineTo(cx + d, cy + d);
      ctx.stroke();
      ctx.setLineDash([]);
      ctx.fillStyle = C.mute;
      ctx.textAlign = "center";
      ctx.fillText("M", cx, cy - rad - 10);
      ctx.fillText("L", cx - d - 10, cy - d - 8);
      ctx.fillText("R", cx + d + 10, cy - d - 8);
      ctx.fillText("S", cx + rad + 10, cy);
      const s = latest.current;
      if (!s) return;
      const n = Math.min(s.left.length, s.right.length);
      ctx.strokeStyle = "rgba(111, 205, 191, 0.55)";
      ctx.lineWidth = 1;
      ctx.beginPath();
      for (let i = 0; i < n; i++) {
        const [x, y] = scopePoint(s.left[i], s.right[i]);
        const px = cx + Math.max(-1, Math.min(1, x)) * rad, py = cy - Math.max(-1, Math.min(1, y)) * rad;
        if (i) ctx.lineTo(px, py);
        else ctx.moveTo(px, py);
      }
      ctx.stroke();
    },
    [scope],
  );

  const c = scope?.correlation ?? 0;
  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <div className="min-h-0 flex-1">
        <canvas ref={ref} className="block h-full w-full" role="img" aria-label={scope ? `Vectorscope. Correlation ${c.toFixed(2)}, ${correlationLabel(c)}.` : "Vectorscope, waiting for playback"} />
      </div>
      <div>
        <div className="mb-1 flex items-baseline justify-between">
          <span className="label">Correlation</span>
          <span className="num text-[12.5px] text-bone" aria-live="off">{scope ? `${c >= 0 ? "+" : "−"}${Math.abs(c).toFixed(2)} · ${correlationLabel(c)}` : "—"}</span>
        </div>
        <div className="relative h-[8px] border border-rule" role="meter" aria-label="Stereo correlation" aria-valuemin={-1} aria-valuemax={1} aria-valuenow={Number(c.toFixed(2))}>
          <div className="absolute inset-y-0 left-1/2 w-px bg-rule-strong" />
          <div className={`absolute inset-y-0 ${c >= 0 ? "bg-oxide" : "bg-signal"}`} style={{ left: c >= 0 ? "50%" : `${50 + c * 50}%`, width: `${Math.abs(c) * 50}%` }} />
        </div>
        <div className="mt-1 flex justify-between"><span className="label">−1</span><span className="label">0</span><span className="label">+1</span></div>
        <div className="mt-2 flex items-baseline justify-between">
          <span className="label">Balance L − R</span>
          <span className="num text-[12.5px] text-bone">{scope ? `${scope.balanceDb >= 0 ? "+" : "−"}${Math.abs(scope.balanceDb).toFixed(1)} dB` : "—"}</span>
        </div>
      </div>
    </div>
  );
}
