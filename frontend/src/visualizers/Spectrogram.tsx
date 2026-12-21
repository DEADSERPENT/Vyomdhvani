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
  const image = useRef<HTMLCanvasElement | null>(null);
  const bands = useRef(0);
  const column = useRef<ImageData | null>(null);

  /** The history lives in an offscreen canvas: a new frame scrolls it one pixel and paints one column, nothing else. */
  const pushColumn = (levels: number[]) => {
    const n = levels.length;
    if (!image.current) image.current = document.createElement("canvas");
    const off = image.current;
    const octx = off.getContext("2d");
    if (!octx) return;
    if (off.width !== COLUMNS || off.height !== n || bands.current !== n) {
      off.width = COLUMNS;
      off.height = n;
      bands.current = n;
      octx.fillStyle = "rgb(17,16,14)";
      octx.fillRect(0, 0, COLUMNS, n);
      column.current = null;
    }
    octx.drawImage(off, -1, 0);
    if (!column.current || column.current.height !== n) column.current = octx.createImageData(1, n);
    const px = column.current.data;
    for (let y = 0; y < n; y++) {
      const [r, g, b] = levelColour(levels[n - 1 - y] ?? FLOOR_DB);
      const i = y * 4;
      px[i] = r; px[i + 1] = g; px[i + 2] = b; px[i + 3] = 255;
    }
    octx.putImageData(column.current, COLUMNS - 1, 0);
  };

  useEffect(() => {
    if (!active) return;
    let live = true;
    const tick = async () => {
      const s = await bridge.spectrum().catch(() => null);
      if (!live || !s) return;
      pushColumn(s.post);
    };
    void tick();
    const id = window.setInterval(() => void tick(), 80);
    return () => {
      live = false;
      window.clearInterval(id);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [active]);

  // Only redraw while frames are arriving; paused, the picture is still and costs nothing.
  const ref = useCanvas(
    (ctx, w, h) => {
      const L = 38, B = 16, pw = Math.max(1, w - L - 6), ph = Math.max(1, h - B - 6);
      if (image.current && bands.current > 0) {
        ctx.imageSmoothingEnabled = true;
        ctx.drawImage(image.current, L, 6, pw, ph);
      }
      ctx.strokeStyle = C.rule;
      ctx.strokeRect(L + 0.5, 6.5, pw - 1, ph - 1);
      ctx.font = "8.5px 'Martian Mono Variable', monospace";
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
    [active],
    active,
  );

  return <canvas ref={ref} className="block h-full w-full" role="img" aria-label="Spectrogram of the output: frequency upward, time to the right, level as colour" />;
}
