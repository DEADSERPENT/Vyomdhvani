import { useEffect, useRef } from "react";
import { useCanvas } from "../hooks/useCanvas";
import { C } from "../lib/colors";
import { bridge } from "../services/audioBridge";

const COLUMNS = 480;
const FLOOR_DB = -90;

/** Colour for a level: ink at the floor, through the theme's teal and bone, to signal orange at full scale. */
const STOPS: [number, [number, number, number]][] = [
  [0, [17, 16, 14]],
  [0.35, [34, 70, 66]],
  [0.6, [111, 205, 191]],
  [0.82, [233, 228, 216]],
  [1, [255, 90, 54]],
];

export function levelColour(db: number): [number, number, number] {
  const t = Math.max(0, Math.min(1, (db - FLOOR_DB) / -FLOOR_DB));
  for (let i = 1; i < STOPS.length; i++) {
    if (t <= STOPS[i][0]) {
      const [t0, c0] = STOPS[i - 1], [t1, c1] = STOPS[i];
      const k = (t - t0) / (t1 - t0);
      return [0, 1, 2].map((j) => Math.round(c0[j] + (c1[j] - c0[j]) * k)) as [number, number, number];
    }
  }
  return STOPS[STOPS.length - 1][1];
}

/**
 * Scrolling spectrogram of the engine's output. Each poll adds one column of the 128 log-spaced band levels the
 * engine measures; time runs left to right, frequency runs up (20 Hz at the bottom, 20 kHz at the top).
 */
export function Spectrogram({ active }: { active: boolean }) {
  const cols = useRef<Float32Array[]>([]);
  const image = useRef<HTMLCanvasElement | null>(null);
  const bands = useRef(128);

  useEffect(() => {
    if (!active) return;
    let live = true;
    const tick = async () => {
      const s = await bridge.spectrum().catch(() => null);
      if (!live || !s) return;
      bands.current = s.post.length;
      cols.current.push(Float32Array.from(s.post));
      if (cols.current.length > COLUMNS) cols.current.shift();
    };
    void tick();
    const id = window.setInterval(() => void tick(), 80);
    return () => {
      live = false;
      window.clearInterval(id);
    };
  }, [active]);

  const ref = useCanvas(
    (ctx, w, h) => {
      const L = 38, B = 16, pw = Math.max(1, w - L - 6), ph = Math.max(1, h - B - 6);
      const n = bands.current, count = cols.current.length;
      if (!image.current) image.current = document.createElement("canvas");
      const off = image.current;
      if (off.width !== COLUMNS || off.height !== n) {
        off.width = COLUMNS;
        off.height = n;
      }
      const octx = off.getContext("2d");
      if (octx) {
        const img = octx.createImageData(COLUMNS, n);
        const px = img.data;
        for (let x = 0; x < COLUMNS; x++) {
          const col = cols.current[x - (COLUMNS - count)];
          for (let y = 0; y < n; y++) {
            const [r, g, b] = col ? levelColour(col[n - 1 - y] ?? FLOOR_DB) : [17, 16, 14];
            const i = (y * COLUMNS + x) * 4;
            px[i] = r; px[i + 1] = g; px[i + 2] = b; px[i + 3] = 255;
          }
        }
        octx.putImageData(img, 0, 0);
        ctx.imageSmoothingEnabled = true;
        ctx.drawImage(off, L, 6, pw, ph);
      }
      ctx.strokeStyle = C.rule;
      ctx.strokeRect(L + 0.5, 6.5, pw - 1, ph - 1);
      ctx.font = "10px 'Martian Mono Variable', monospace";
      ctx.fillStyle = C.mute;
      ctx.textBaseline = "middle";
      ctx.textAlign = "right";
      for (const f of [100, 1000, 10000]) {
        const y = 6 + ph - (Math.log10(f / 20) / 3) * ph;
        ctx.fillText(f >= 1000 ? `${f / 1000}k` : String(f), L - 5, y);
        ctx.fillStyle = "rgba(233,228,216,0.12)";
        ctx.fillRect(L, y, pw, 1);
        ctx.fillStyle = C.mute;
      }
      ctx.textAlign = "left";
      ctx.fillText("older", L, h - 6);
      ctx.textAlign = "right";
      ctx.fillText("now", L + pw, h - 6);
    },
    [],
    true,
  );

  return <canvas ref={ref} className="block h-full w-full" role="img" aria-label="Spectrogram of the output: frequency upward, time to the right, level as colour" />;
}
