import { useMemo } from "react";

/**
 * The polar spectrum from the start-up screen, so the workstation and its splash share one image: each ring a band of the
 * audible range (bass inside), each bar a slice of time, a playhead turning slowly, soft wavefronts leaving the source.
 * Same geometry and seed as the splash artwork. Decorative; motion stops under Reduced motion.
 */
const RINGS: [number, number, number][] = [[54, 78, 20], [88, 102, 24], [122, 126, 27], [156, 150, 29]];
const TONE = ["#5BC4B0", "#8FC9B4", "#E8B48C", "#F15A3A"];
const SCALE: [string, number][] = [["20", 54], ["200", 88], ["2k", 122], ["20k", 156]];
const W = 486, H = 438, CX = W / 2, CY = H / 2;

const rnd = (seed: number) => () => ((seed = (seed * 1664525 + 1013904223) >>> 0) / 4294967296);
const env = (a: number, k: number) => 0.55 + 0.28 * Math.sin(a * 3 + k) + 0.2 * Math.sin(a * 7 + k * 2.1) + 0.12 * Math.sin(a * 13 - k);
const f = (n: number) => Math.round(n * 100) / 100;

export function PolarMark({ className = "" }: { className?: string }) {
  const bars = useMemo(() => {
    const r = rnd(11);
    return RINGS.map(([rad, n, len], k) => {
      let d = "";
      for (let i = 0; i < n; i++) {
        const a = (i / n) * Math.PI * 2;
        const amp = Math.max(0.1, Math.min(1, env(a, k) * (0.7 + 0.3 * r()))) * len;
        d += `M${f(CX + (rad + 3) * Math.cos(a))} ${f(CY + (rad + 3) * Math.sin(a))}L${f(CX + (rad + 3 + amp) * Math.cos(a))} ${f(CY + (rad + 3 + amp) * Math.sin(a))}`;
      }
      return d;
    });
  }, []);
  const origin = { transformOrigin: `${CX}px ${CY}px` };
  return (
    <svg viewBox={`0 0 ${W} ${H}`} className={className} role="img" aria-label="Polar spectrum" focusable="false">
      <defs>
        <radialGradient id="pm-glow"><stop offset="0" stopColor="#F15A3A" stopOpacity=".16" /><stop offset=".6" stopColor="#5BC4B0" stopOpacity=".05" /><stop offset="1" stopColor="#11100F" stopOpacity="0" /></radialGradient>
        <linearGradient id="pm-sweep" gradientUnits="userSpaceOnUse" x1={CX} y1={CY} x2={CX + 192} y2={CY}><stop offset="0" stopColor="#F15A3A" stopOpacity="0" /><stop offset="1" stopColor="#FF8A66" stopOpacity=".95" /></linearGradient>
        <filter id="pm-blur" x="-100%" y="-100%" width="300%" height="300%"><feGaussianBlur stdDeviation="9" /></filter>
      </defs>
      <circle cx={CX} cy={CY} r={f(Math.min(W, H) * 0.52)} fill="url(#pm-glow)" />
      {[0, 1.4, 2.8].map((d) => (
        <circle key={d} className="polar-wave" cx={CX} cy={CY} r={190} fill="none" stroke="#F1E9DC" strokeWidth={1} vectorEffect="non-scaling-stroke" style={{ ...origin, animationDelay: `${d}s` }} />
      ))}
      {RINGS.map(([rad], k) => (
        <g key={rad}>
          <circle cx={CX} cy={CY} r={rad} fill="none" stroke="#F1E9DC" strokeOpacity={0.1 + k * 0.02} />
          <path d={bars[k]} stroke={TONE[k]} strokeWidth={k === 3 ? 1.9 : 1.6} strokeLinecap="round" strokeOpacity={0.95 - k * 0.04} fill="none" />
        </g>
      ))}
      {SCALE.map(([t, rad]) => (
        <g key={t}>
          <line x1={CX} y1={CY - rad} x2={CX} y2={CY - rad - 7} stroke="#F1E9DC" strokeOpacity=".5" />
          <text x={CX + 6} y={CY - rad - 1.5} fill="#A49B8E" fontFamily="var(--font-mono)" fontSize="7" letterSpacing=".08em" stroke="#11100F" strokeWidth="3" paintOrder="stroke">{t}</text>
        </g>
      ))}
      <g className="polar-sweep" style={{ ...origin, transform: "rotate(-52deg)" }}>
        <line x1={CX} y1={CY} x2={CX + 192} y2={CY} stroke="url(#pm-sweep)" strokeWidth={1.4} />
        <circle cx={CX + 192} cy={CY} r={3} fill="#FF8A66" />
      </g>
      <circle cx={CX} cy={CY} r={24} fill="#F15A3A" opacity=".35" filter="url(#pm-blur)" />
      <circle cx={CX} cy={CY} r={30} fill="none" stroke="#F1E9DC" strokeOpacity=".7" strokeWidth={1.2} />
      <circle cx={CX} cy={CY} r={5} fill="#F1E9DC" />
    </svg>
  );
}
