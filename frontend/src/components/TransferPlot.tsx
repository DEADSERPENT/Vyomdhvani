import { useEffect, useId, useRef, useState } from "react";
import { useWin, winOf } from "../hooks/useWin";

interface Tick {
  v: number;
  label: string;
}

/** A small, labelled transfer-function plot: `fn` evaluated across the x range and drawn as one line. */
export function TransferPlot({
  fn, x0, x1, y0, y1, logX = false, unity = false, xTicks, yTicks, marks = [], ariaLabel, caption,
}: {
  fn: (x: number) => number;
  x0: number; x1: number; y0: number; y1: number;
  logX?: boolean;
  /** Draw the y = x diagonal for reference (no processing). */
  unity?: boolean;
  xTicks: Tick[];
  yTicks: Tick[];
  /** Vertical reference lines, e.g. the compressor threshold. */
  marks?: { x: number; label: string }[];
  ariaLabel: string;
  caption?: string;
}) {
  const id = useId();
  // drawn at the real pixel size so scale numerals stay 8.5 px mono instead of growing with the panel
  const box = useRef<HTMLDivElement>(null);
  const [W, setW] = useState(232);
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new (winOf(el).ResizeObserver)(() => setW(Math.max(120, Math.round(el.getBoundingClientRect().width))));
    ro.observe(el);
    setW(Math.max(120, Math.round(el.getBoundingClientRect().width)));
    return () => ro.disconnect();
  }, []);
  // a short window gets a shorter plot, so the controls under it stay on screen
  const win = useWin();
  const cap = win.innerHeight < 820 ? 150 : 220;
  const H = Math.round(Math.min(cap, Math.max(110, W * 0.54))), L = 34, R = 8, T = 6, B = 18;
  const px = (x: number) => L + (logX ? Math.log(x / x0) / Math.log(x1 / x0) : (x - x0) / (x1 - x0)) * (W - L - R);
  const py = (y: number) => T + (1 - (Math.min(y1, Math.max(y0, y)) - y0) / (y1 - y0)) * (H - T - B);
  const N = 96;
  const pts = Array.from({ length: N }, (_, i) => {
    const t = i / (N - 1);
    const x = logX ? x0 * (x1 / x0) ** t : x0 + (x1 - x0) * t;
    return `${i ? "L" : "M"}${px(x).toFixed(1)} ${py(fn(x)).toFixed(1)}`;
  }).join(" ");
  return (
    <figure className="m-0">
      <div ref={box} className="w-full">
      <svg viewBox={`0 0 ${W} ${H}`} width={W} height={H} className="block" role="img" aria-label={ariaLabel} aria-describedby={caption ? `${id}-cap` : undefined}>
        <rect x={L} y={T} width={W - L - R} height={H - T - B} fill="none" stroke="var(--color-rule, #2c2924)" />
        {yTicks.map((t) => (
          <g key={`y${t.v}`}>
            <line x1={L} x2={W - R} y1={py(t.v)} y2={py(t.v)} stroke="var(--color-rule, #2c2924)" strokeDasharray={t.v === 0 ? undefined : "2 3"} />
            <text x={L - 4} y={py(t.v) + 3} textAnchor="end" fontSize="8.5" fill="var(--color-mute, #8c8576)" fontFamily="var(--font-mono)">{t.label}</text>
          </g>
        ))}
        {xTicks.map((t) => (
          <g key={`x${t.v}`}>
            <line y1={T} y2={H - B} x1={px(t.v)} x2={px(t.v)} stroke="var(--color-rule, #2c2924)" strokeDasharray="2 3" />
            <text x={px(t.v)} y={H - 6} textAnchor="middle" fontSize="8.5" fill="var(--color-mute, #8c8576)" fontFamily="var(--font-mono)">{t.label}</text>
          </g>
        ))}
        {unity && <line x1={px(x0)} y1={py(y0)} x2={px(x1)} y2={py(y1)} stroke="var(--color-mute, #8c8576)" strokeOpacity="0.55" strokeDasharray="3 3" />}
        {marks.map((m) => (
          <g key={m.label}>
            <line x1={px(m.x)} x2={px(m.x)} y1={T} y2={H - B} stroke="var(--color-signal, #ff5a36)" strokeOpacity="0.6" />
            <text x={px(m.x) + 3} y={T + 9} fontSize="8.5" fill="var(--color-signal, #ff5a36)" fontFamily="var(--font-mono)">{m.label}</text>
          </g>
        ))}
        <path d={pts} fill="none" stroke="var(--color-oxide, #6fcdbf)" strokeWidth="1.5" strokeLinejoin="round" />
      </svg>
      </div>
      {caption && <figcaption id={`${id}-cap`} className="sr-only">{caption}</figcaption>}
    </figure>
  );
}
