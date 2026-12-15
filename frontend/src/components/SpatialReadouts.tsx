import type { ReactNode } from "react";
import { channelNames } from "../lib/format";
import { useStore } from "../lib/store";

const FLOOR = -60;

function Cell({ k, children, tone }: { k: string; children: ReactNode; tone?: "signal" | "oxide" }) {
  return (
    <div className="min-w-0 border-l border-rule pl-3 first:border-l-0 first:pl-0">
      <div className="label">{k}</div>
      <div className={`num text-[15px] leading-[1.3] ${tone === "signal" ? "text-signal" : tone === "oxide" ? "text-oxide" : "text-bone"}`}>{children}</div>
    </div>
  );
}

/** Where the source is right now, read from the processor: azimuth, elevation and the orbit settings. */
function PositionReadout() {
  const mode = useStore((s) => s.mode);
  const phase = useStore((s) => s.status?.orbitPhase ?? null);
  const orbiting = mode.kind === "orbit" || mode.kind === "binauralOrbit";
  const az = orbiting && phase !== null ? (((phase * 180) / Math.PI) % 360 + 360) % 360 : null;
  const el = mode.kind === "binauralOrbit" ? mode.elevationDeg : orbiting ? 0 : null;
  const dash = <span className="text-mute">--</span>;
  return (
    <div className="lcd grid grid-cols-4 gap-3 px-3 py-2" role="group" aria-label="Source position">
      <Cell k="Azimuth" tone={az !== null ? "signal" : undefined}>{az !== null ? <>{az.toFixed(1)}<span className="text-mute">°</span></> : dash}</Cell>
      <Cell k="Elevation">{el !== null ? <>{el >= 0 ? "+" : ""}{el.toFixed(0)}<span className="text-mute">°</span></> : dash}</Cell>
      <Cell k={orbiting ? "Period" : mode.kind === "objects" ? "Sources" : "Mode"}>
        {orbiting ? <>{mode.periodSecs.toFixed(1)}<span className="text-mute"> s</span></> : mode.kind === "objects" ? mode.objects.length : <span className="text-[13px]">{mode.kind === "bypass" ? "Original" : mode.kind === "upmix" ? `Upmix ${mode.layout}` : "Virtual"}</span>}
      </Cell>
      <Cell k="Wet mix">{orbiting ? <>{(mode.mix * 100).toFixed(0)}<span className="text-mute"> %</span></> : dash}</Cell>
    </div>
  );
}

/** One strip per output channel with its live peak, like a renderer's output monitor. */
function OutputBus() {
  const layout = useStore((s) => s.track?.outputLayout);
  const names = channelNames(layout);
  const playing = useStore((s) => s.status?.state === "playing");
  const peaks = useStore((s) => s.status?.peaksDb);
  return (
    <div className="lcd flex items-stretch gap-1 px-3 py-2" role="group" aria-label="Output bus">
      <div className="mr-2 flex flex-col justify-between">
        <span className="label">Bus</span>
        <span className="num text-[12px] text-bone-dim">{layout ?? "stereo"}</span>
      </div>
      {names.map((n, i) => {
        const db = playing ? (peaks?.[i] ?? -120) : -120;
        const pct = Math.max(0, Math.min(1, (db - FLOOR) / -FLOOR)) * 100;
        const tone = db > -1 ? "bg-signal" : db > -6 ? "bg-amber" : "bg-oxide";
        return (
          <div key={n} className="flex min-w-0 flex-1 flex-col items-center gap-1" title={`${n} ${db > -100 ? db.toFixed(1) : "-inf"} dBFS`}>
            <div className="relative h-[34px] w-full max-w-[26px] border border-rule bg-panel">
              <div className={`absolute inset-x-0 bottom-0 ${tone}`} style={{ height: `${pct}%` }} />
            </div>
            <span className="label text-[10px] tracking-[0.08em]">{n}</span>
          </div>
        );
      })}
    </div>
  );
}

export function SpatialReadouts() {
  return (
    <div className="grid shrink-0 grid-cols-[minmax(0,1.15fr)_minmax(0,1fr)] gap-2.5">
      <PositionReadout />
      <OutputBus />
    </div>
  );
}
