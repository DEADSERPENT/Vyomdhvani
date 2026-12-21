// The two flat views beside the 3D scene in the split layout: the room from above and from the front, with each speaker where it stands.
// Drawn from the same placement the scene uses; clicking a speaker selects it in both.
import type { SpeakerInfo } from "../lib/sceneGeometry";

const R = 4.2;
const fmtDeg = (v: number) => `${v > 0 ? "+" : v < 0 ? "−" : ""}${Math.abs(Math.round(v))}°`;

function Pane({ title, hint, children, viewBox, grow }: { title: string; hint?: string; children: React.ReactNode; viewBox: string; grow: number }) {
  return (
    <section className="flex min-h-0 flex-col border-b border-rule last:border-b-0" style={{ flex: `${grow} 1 0` }}>
      <header className="flex items-baseline justify-between px-3 pt-2">
        <span className="label">{title}</span>
        {hint && <span className="label">{hint}</span>}
      </header>
      <svg className="min-h-0 flex-1" viewBox={viewBox} preserveAspectRatio="xMidYMid meet" role="img" aria-label={`${title} view of the speakers`}>{children}</svg>
    </section>
  );
}

export function SplitPanes({ speakers, selected, onSelect }: { speakers: SpeakerInfo[]; selected: string | null; onSelect: (name: string | null) => void }) {
  const sel = speakers.find((s) => s.name === selected) ?? null;
  const box = (s: SpeakerInfo, cx: number, cy: number) => {
    const on = s.name === selected;
    return (
      <g key={s.name} className="cursor-pointer" onClick={(e) => { e.stopPropagation(); onSelect(on ? null : s.name); }}>
        <rect x={cx - 0.17} y={cy - 0.17} width={0.34} height={0.34} rx={0.05} fill={on ? "#ff5a36" : "#26231e"} stroke={on ? "#ff5a36" : "#8c8576"} strokeWidth={0.04} />
        <text x={cx} y={cy - 0.3} textAnchor="middle" fontSize={0.34} fill={on ? "#ff5a36" : "#bdb6a6"} style={{ font: "600 0.34px Inter, sans-serif" }}>{s.name}</text>
      </g>
    );
  };
  return (
    <aside className="absolute inset-y-0 right-0 flex w-[232px] flex-col border-l border-rule bg-[#100f0d]" aria-label="Plan and front views" onClick={() => onSelect(null)}>
      <Pane title="Top" hint="front is up" grow={1.5} viewBox={`${-R} ${-R} ${2 * R} ${2 * R}`}>
        <circle cx={0} cy={0} r={3} fill="none" stroke="#3a362f" strokeWidth={0.04} />
        <circle cx={0} cy={0} r={1.5} fill="none" stroke="#2a2722" strokeWidth={0.03} />
        <line x1={-R} y1={0} x2={R} y2={0} stroke="#2a2722" strokeWidth={0.03} />
        <line x1={0} y1={-R} x2={0} y2={R} stroke="#2a2722" strokeWidth={0.03} />
        <circle cx={0} cy={0} r={0.2} fill="none" stroke="#e9e4d8" strokeWidth={0.05} />
        {speakers.map((s) => box(s, s.position[0], s.position[2]))}
      </Pane>
      <Pane title="Front" grow={0.8} viewBox={`${-R} ${-2.9} ${2 * R} 3.6`}>
        <line x1={-R} y1={0} x2={R} y2={0} stroke="#3a362f" strokeWidth={0.04} />
        <line x1={-R} y1={-1.5} x2={R} y2={-1.5} stroke="#2a2722" strokeWidth={0.03} strokeDasharray="0.15 0.15" />
        <circle cx={0} cy={-1.5} r={0.18} fill="none" stroke="#e9e4d8" strokeWidth={0.05} />
        {speakers.map((s) => box(s, s.position[0], -s.position[1]))}
      </Pane>
      <div className="flex flex-col gap-1 border-t border-rule px-3 py-2.5">
        <span className="label-b">Selected</span>
        <span className="num text-[12px] text-bone">{sel ? `${sel.name} · ${fmtDeg(sel.azimuthDeg)} · ${fmtDeg(sel.elevationDeg)} · ${sel.distanceM.toFixed(1)} m` : "—"}</span>
      </div>
    </aside>
  );
}
