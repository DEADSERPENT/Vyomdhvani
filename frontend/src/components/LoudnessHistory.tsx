import { useCanvas } from "../hooks/useCanvas";
import { C } from "../lib/colors";
import { fmtTime } from "../lib/format";
import { useStore } from "../lib/store";
import type { Analysis } from "../services/types";

/** Momentary loudness over the programme with the delivery target and the playhead. */
export function LoudnessHistory({ analysis, targetLufs }: { analysis: Analysis; targetLufs: number }) {
  const pos = useStore((s) => s.status?.positionSecs ?? 0);
  const series = analysis.loudnessSeries;
  const ref = useCanvas(
    (ctx, w, h) => {
      const L = 34, R = 8, T = 6, B = 14, pw = w - L - R, ph = h - T - B;
      const lo = -50, hi = -5;
      const y = (v: number) => T + (1 - (Math.max(lo, Math.min(hi, v)) - lo) / (hi - lo)) * ph;
      ctx.font = "8.5px 'Martian Mono Variable', monospace";
      ctx.textBaseline = "middle";
      ctx.textAlign = "right";
      for (const v of [-40, -30, -20, -10]) {
        ctx.fillStyle = C.mute;
        ctx.fillText(String(v), L - 5, y(v));
        ctx.fillStyle = C.rule;
        ctx.fillRect(L, y(v), pw, 1);
      }
      ctx.strokeStyle = C.signal;
      ctx.setLineDash([4, 4]);
      ctx.beginPath();
      ctx.moveTo(L, y(targetLufs));
      ctx.lineTo(L + pw, y(targetLufs));
      ctx.stroke();
      ctx.setLineDash([]);
      if (series.length > 1) {
        ctx.strokeStyle = C.oxide;
        ctx.lineWidth = 1.4;
        ctx.beginPath();
        series.forEach((v, i) => {
          const px = L + (i / (series.length - 1)) * pw;
          if (i) ctx.lineTo(px, y(v));
          else ctx.moveTo(px, y(v));
        });
        ctx.stroke();
        ctx.lineWidth = 1;
      }
      if (analysis.durationSecs > 0) {
        const px = L + Math.min(1, pos / analysis.durationSecs) * pw;
        ctx.fillStyle = C.bone;
        ctx.fillRect(px, T, 1, ph);
      }
      ctx.fillStyle = C.mute;
      ctx.textAlign = "left";
      ctx.fillText("0:00", L, h - 4);
      ctx.textAlign = "right";
      ctx.fillText(fmtTime(analysis.durationSecs, false), L + pw, h - 4);
    },
    [series, targetLufs, pos, analysis.durationSecs],
  );
  return <canvas ref={ref} className="block h-[170px] w-full" role="img" aria-label={`Momentary loudness over the programme in LUFS, with the ${targetLufs} LUFS target as a dashed line`} />;
}
