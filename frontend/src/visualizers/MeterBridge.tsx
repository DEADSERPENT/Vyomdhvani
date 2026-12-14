import { useRef } from "react";
import { useCanvas } from "../hooks/useCanvas";
import { C } from "../lib/colors";
import { store } from "../lib/store";

const FLOOR = -60;
const TICKS = [0, -6, -12, -18, -24, -36, -48, -60];

interface Ballistic {
  level: number;
  hold: number;
  holdAt: number;
}

/**
 * Per-channel peak bridge plus a gain-reduction column. Reads telemetry straight from the store
 * inside a rAF loop (no React re-render), with fast attack / slow release and a peak-hold tick.
 */
export function MeterBridge({ names, className = "" }: { names: string[]; className?: string }) {
  const stateRef = useRef({ bars: [] as Ballistic[], gr: 0, last: performance.now() });

  const ref = useCanvas(
    (ctx, w, h, t) => {
      const state = stateRef.current;
      const dt = Math.min(0.1, (t - state.last) / 1000);
      state.last = t;
      const st = store.get().status;
      const peaks = st?.peaksDb ?? [];
      const n = names.length;
      const top = 14, bottom = h - 22, left = 34, right = w - 34;
      const y = (db: number) => top + (1 - (Math.max(FLOOR, Math.min(0, db)) - FLOOR) / -FLOOR) * (bottom - top);

      // scale
      ctx.font = "11px 'Martian Mono Variable', monospace";
      ctx.textBaseline = "middle";
      ctx.textAlign = "right";
      for (const db of TICKS) {
        ctx.fillStyle = C.mute;
        ctx.fillText(String(db), left - 8, y(db));
        ctx.strokeStyle = db === 0 ? C.ruleStrong : C.rule;
        ctx.lineWidth = 1;
        ctx.beginPath();
        ctx.moveTo(left, Math.round(y(db)) + 0.5);
        ctx.lineTo(right, Math.round(y(db)) + 0.5);
        ctx.stroke();
      }

      const slot = (right - left) / n;
      const bw = Math.min(26, slot * 0.46);
      for (let i = 0; i < n; i++) {
        const b = (state.bars[i] ??= { level: FLOOR, hold: FLOOR, holdAt: 0 });
        const target = Math.max(FLOOR, peaks[i] ?? FLOOR);
        b.level = target > b.level ? target : Math.max(target, b.level - 22 * dt); // 22 dB/s release
        if (b.level >= b.hold) {
          b.hold = b.level;
          b.holdAt = t;
        } else if (t - b.holdAt > 1400) b.hold = Math.max(b.level, b.hold - 30 * dt);

        const x = left + slot * i + (slot - bw) / 2;
        // segmented bar: oxide -> bone -> amber -> signal
        const seg = 2;
        for (let yy = bottom; yy > y(b.level); yy -= seg + 1) {
          const db = FLOOR + ((bottom - yy) / (bottom - top)) * -FLOOR;
          ctx.fillStyle = db > -3 ? C.signal : db > -12 ? C.amber : db > -30 ? C.bone : C.oxide;
          ctx.fillRect(x, yy - seg, bw, seg);
        }
        if (b.hold > FLOOR + 1) {
          ctx.fillStyle = b.hold > -1 ? C.signal : C.bone;
          ctx.fillRect(x - 2, y(b.hold) - 1, bw + 4, 1.5);
        }
        ctx.textAlign = "center";
        ctx.fillStyle = names[i] === "LFE" ? C.amber : C.boneDim;
        ctx.fillText(names[i], x + bw / 2, h - 8);
      }

      // gain reduction (hangs from the top, 0..-12 dB)
      const gr = st?.gainReductionDb ?? 0;
      state.gr = gr > state.gr ? gr : Math.max(gr, state.gr - 12 * dt);
      const gx = right + 10;
      ctx.strokeStyle = C.rule;
      ctx.strokeRect(gx + 0.5, top + 0.5, 8, bottom - top);
      ctx.fillStyle = C.amber;
      ctx.fillRect(gx + 1, top + 1, 7, Math.min(1, state.gr / 12) * (bottom - top - 2));
      ctx.textAlign = "center";
      ctx.fillStyle = state.gr > 0.05 ? C.amber : C.mute;
      ctx.fillText("GR", gx + 4.5, h - 8);
    },
    [names.join("|")],
    true,
  );

  return <canvas ref={ref} className={`block h-full w-full ${className}`} role="img" aria-label="Peak meters in dBFS" />;
}
