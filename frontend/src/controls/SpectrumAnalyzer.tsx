import { useEffect, useRef, useState } from "react";
import { useCanvas } from "../hooks/useCanvas";
import { C } from "../lib/colors";
import { fmtHz } from "../lib/format";
import { useStore } from "../lib/store";
import { bridge } from "../services/audioBridge";
import type { Spectrum } from "../services/types";

const FLOOR = -90;
const RANGES = { full: [20, 20000], low: [20, 500], mid: [200, 6000], high: [2000, 20000] } as const;
type RangeId = keyof typeof RANGES;
const AVERAGING = { fast: 0.35, medium: 0.6, slow: 0.82 } as const;
type AvgId = keyof typeof AVERAGING;

const Chip = ({ on, onClick, children, title }: { on: boolean; onClick: () => void; children: React.ReactNode; title?: string }) => (
  <button
    type="button" aria-pressed={on} title={title} onClick={onClick}
    className={`h-[22px] cursor-pointer border px-2 font-[inherit] text-[10.5px] tracking-[0.12em] uppercase transition-colors ${on ? "border-signal bg-signal/15 text-bone" : "border-rule-strong bg-transparent text-mute hover:text-bone"}`}
  >
    {children}
  </button>
);

/**
 * Control 08, spectrum analyser. The engine's measured spectrum of the output (filled) and the source (outline) on a
 * logarithmic frequency axis and a dBFS scale. Hover reads the exact frequency and level, the range buttons zoom the
 * frequency axis, averaging smooths the trace, peak-hold keeps the maximum, and Freeze holds the display.
 */
export function SpectrumAnalyzer({ className = "" }: { className?: string }) {
  const playing = useStore((s) => s.status?.state === "playing");
  const [range, setRange] = useState<RangeId>("full");
  const [avg, setAvg] = useState<AvgId>("medium");
  const [hold, setHold] = useState(false);
  const [freeze, setFreeze] = useState(false);
  const data = useRef<{ s: Spectrum | null; pre: number[]; post: number[]; peak: number[] }>({ s: null, pre: [], post: [], peak: [] });
  const hover = useRef<{ x: number; y: number } | null>(null);
  const opts = useRef({ range, hold, freeze });
  opts.current = { range, hold, freeze };

  useEffect(() => {
    if (!playing) return;
    let live = true;
    const k = AVERAGING[avg];
    const tick = async () => {
      if (opts.current.freeze) return;
      const s = await bridge.spectrum().catch(() => null);
      if (!live || !s) return;
      const d = data.current;
      const mix = (cur: number[], old: number[]) => cur.map((v, i) => (old[i] === undefined ? v : v > old[i] ? v * 0.7 + old[i] * 0.3 : old[i] * k + v * (1 - k)));
      d.s = s;
      d.pre = mix(s.pre, d.pre);
      d.post = mix(s.post, d.post);
      d.peak = s.post.map((v, i) => (d.peak[i] === undefined ? v : Math.max(v, d.peak[i] - 0.15)));
    };
    void tick();
    const id = window.setInterval(() => void tick(), 70);
    return () => { live = false; window.clearInterval(id); };
  }, [playing, avg]);

  const ref = useCanvas(
    (ctx, w, h) => {
      const L = 38, R = 10, T = 8, B = 20;
      const pw = w - L - R, ph = h - T - B;
      const [f0, f1] = RANGES[opts.current.range];
      const lo = Math.log10(f0), hi = Math.log10(f1);
      const x = (f: number) => L + ((Math.log10(Math.max(f0, Math.min(f1, f))) - lo) / (hi - lo)) * pw;
      const y = (db: number) => T + (1 - (Math.max(FLOOR, Math.min(0, db)) - FLOOR) / -FLOOR) * ph;
      ctx.font = "8.5px 'Martian Mono Variable', monospace";
      ctx.textBaseline = "middle";
      ctx.textAlign = "right";
      for (const db of [0, -20, -40, -60, -80]) {
        ctx.fillStyle = C.mute; ctx.fillText(String(db), L - 6, y(db));
        ctx.fillStyle = db === 0 ? C.ruleStrong : C.rule; ctx.fillRect(L, Math.round(y(db)), pw, 1);
      }
      ctx.textAlign = "center";
      const marks = [20, 50, 100, 200, 500, 1000, 2000, 5000, 10000, 20000].filter((f) => f >= f0 && f <= f1);
      for (const f of marks) {
        ctx.fillStyle = C.rule; ctx.fillRect(Math.round(x(f)), T, 1, ph);
        ctx.fillStyle = C.mute; ctx.fillText(fmtHz(f), Math.min(w - 14, Math.max(L + 8, x(f))), h - 7);
      }
      const d = data.current;
      const freqs = d.s?.freqs ?? [];
      const trace = (vals: number[]) => {
        ctx.beginPath();
        let started = false;
        vals.forEach((v, i) => {
          const f = freqs[i];
          if (f === undefined || f < f0 * 0.8 || f > f1 * 1.25) return;
          const px = x(f), py = y(v);
          if (started) ctx.lineTo(px, py); else { ctx.moveTo(px, py); started = true; }
        });
      };
      if (freqs.length > 1) {
        trace(d.post);
        ctx.lineTo(x(f1), y(FLOOR)); ctx.lineTo(x(f0), y(FLOOR)); ctx.closePath();
        ctx.fillStyle = "rgb(255 90 54 / 0.22)"; ctx.fill();
        trace(d.post); ctx.strokeStyle = C.signal; ctx.lineWidth = 1.4; ctx.stroke();
        trace(d.pre); ctx.strokeStyle = C.oxide; ctx.lineWidth = 1; ctx.stroke();
        if (opts.current.hold) { trace(d.peak); ctx.strokeStyle = C.bone; ctx.lineWidth = 1; ctx.setLineDash([3, 3]); ctx.stroke(); ctx.setLineDash([]); }
        ctx.lineWidth = 1;
      } else {
        ctx.fillStyle = C.mute; ctx.textAlign = "center"; ctx.fillText("Plays while the engine runs", L + pw / 2, T + ph / 2);
      }
      const hv = hover.current;
      if (hv && hv.x >= L && hv.x <= L + pw && freqs.length > 1) {
        const f = Math.pow(10, lo + ((hv.x - L) / pw) * (hi - lo));
        let k = 0;
        for (let i = 1; i < freqs.length; i++) if (Math.abs(freqs[i] - f) < Math.abs(freqs[k] - f)) k = i;
        const db = d.post[k] ?? FLOOR;
        ctx.fillStyle = C.bone; ctx.fillRect(Math.round(hv.x), T, 1, ph);
        const label = `${f >= 1000 ? (f / 1000).toFixed(2) + " kHz" : f.toFixed(0) + " Hz"}   ${db <= FLOOR + 0.5 ? "−∞" : db.toFixed(1)} dBFS`;
        const tw = ctx.measureText(label).width + 12;
        const bx = Math.min(L + pw - tw, Math.max(L, hv.x + 8));
        ctx.fillStyle = C.panel; ctx.fillRect(bx, T + 4, tw, 18); ctx.strokeStyle = C.ruleStrong; ctx.strokeRect(bx + 0.5, T + 4.5, tw - 1, 17);
        ctx.fillStyle = C.bone; ctx.textAlign = "left"; ctx.fillText(label, bx + 6, T + 13);
      }
    },
    [],
    true,
  );

  return (
    <div className={`flex min-h-0 flex-col gap-2 ${className}`}>
      <div className="flex flex-wrap items-center gap-1.5" role="group" aria-label="Spectrum analyser settings">
        {(Object.keys(RANGES) as RangeId[]).map((r) => <Chip key={r} on={range === r} onClick={() => setRange(r)} title={`Frequency range ${RANGES[r][0]} Hz to ${RANGES[r][1]} Hz`}>{r}</Chip>)}
        <span className="mx-1 h-4 w-px bg-rule" aria-hidden />
        {(Object.keys(AVERAGING) as AvgId[]).map((a) => <Chip key={a} on={avg === a} onClick={() => setAvg(a)} title={`Averaging: ${a}`}>{a}</Chip>)}
        <span className="mx-1 h-4 w-px bg-rule" aria-hidden />
        <Chip on={hold} onClick={() => setHold((v) => !v)} title="Keep the maximum of each band">Peak hold</Chip>
        <Chip on={freeze} onClick={() => setFreeze((v) => !v)} title="Freeze the display">Freeze</Chip>
      </div>
      <canvas
        ref={ref} role="img" aria-label="Spectrum analyser, output level against frequency in dBFS. Hover to read a frequency and level."
        className="block min-h-0 w-full flex-1 cursor-crosshair"
        onPointerMove={(e) => { const r = e.currentTarget.getBoundingClientRect(); hover.current = { x: e.clientX - r.left, y: e.clientY - r.top }; }}
        onPointerLeave={() => { hover.current = null; }}
      />
    </div>
  );
}

