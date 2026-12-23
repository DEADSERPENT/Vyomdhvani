// The strip under the listening field: the numbers that matter for the mode on the left, the output bus on the right.

import { useEffect, useRef, type ReactNode } from "react";
import { channelNames } from "../lib/format";
import { CHECK_LABEL, SCENE_LABEL } from "../lib/spatial";
import { useStore } from "../lib/store";
import type { LiveStereo } from "./spatial/OriginalParams";

const FLOOR = -60;
const SEGMENTS = 20;

function Cell({ k, note, children }: { k: string; note: string; children: ReactNode }) {
  return (
    <div className="flex min-w-0 flex-col justify-center gap-0.5 border-l border-rule px-2.5 first:border-l-0">
      <span className="label">{k}</span>
      <span className="num whitespace-nowrap text-[16px] leading-[1.3] text-bone">{children}</span>
      <span className="cap leading-[1.35]">{note}</span>
    </div>
  );
}

/** Heading and note of the output bus, and what the field's badge reads. */
export function useOutput(): { name: string; note: string; badge: string } {
  const mode = useStore((s) => s.mode);
  const layout = useStore((s) => s.track?.outputLayout ?? "stereo");
  const monitor = useStore((s) => s.monitor);
  if (monitor.check !== "off") {
    const said = { mono: "Both speakers play L+R", left: "Both speakers play L", right: "Both speakers play R", swap: "Left and right are swapped", off: "" }[monitor.check];
    const name = `${CHECK_LABEL[monitor.check]} check`;
    return { name, note: said, badge: name };
  }
  const binaural = mode.kind === "virtualSurround" || mode.kind === "binauralOrbit" || ((mode.kind === "space3d" || mode.kind === "objects") && mode.target === "headphones");
  const name = binaural ? "Binaural" : layout === "stereo" ? "Stereo" : layout;
  const solo = monitor.solo ? channelNames(mode.kind === "virtualSurround" ? mode.layout : layout).filter((_, c) => monitor.solo & (1 << c)) : [];
  const note = solo.length ? `Solo ${solo.join(", ")}, others quiet` : "Peak per channel, dBFS";
  const badge = mode.kind === "virtualSurround" ? `Virtual ${mode.layout} out` : `${name} out`;
  return { name, note, badge };
}

/** A long segmented meter per channel with peak hold, 0 to -60 dBFS. */
function Meters({ names }: { names: string[] }) {
  const playing = useStore((s) => s.status?.state === "playing");
  const peaks = useStore((s) => s.status?.peaksDb);
  const held = useRef<{ db: number; at: number }[]>([]);
  useEffect(() => { held.current = []; }, [names.length]);
  const now = performance.now();
  const at = (db: number) => Math.max(0, Math.min(1, (db - FLOOR) / -FLOOR));
  return (
    <div className="flex min-h-0 flex-1 justify-center gap-2">
      <div className="cap num flex flex-col justify-between pb-[14px] text-right text-[9px]" aria-hidden><span>0</span><span>−12</span><span>−24</span><span>−48</span></div>
      {names.map((name, i) => {
        const db = playing ? (peaks?.[i] ?? -120) : -120;
        const h = held.current[i];
        if (!h || db >= h.db || now - h.at > 1500) held.current[i] = { db, at: now };
        const hold = held.current[i].db;
        return (
          <div key={name} className="flex w-[22px] min-w-0 shrink flex-col items-center gap-1" title={`${name} ${db > -100 ? db.toFixed(1) : "−∞"} dBFS`}>
            <div className="relative flex w-[18px] max-w-full flex-1 flex-col-reverse gap-px bg-well p-px">
              {Array.from({ length: SEGMENTS }, (_, k) => {
                const level = FLOOR + ((k + 1) / SEGMENTS) * -FLOOR;
                const tone = level > -3 ? "bg-signal" : level > -12 ? "bg-amber" : level > -24 ? "bg-bone" : "bg-oxide";
                return <span key={k} className={`min-h-0 flex-1 ${db >= level - 2.9 ? tone : ""}`} />;
              })}
              {hold > FLOOR && <span className="absolute inset-x-px h-[2px] bg-bone" style={{ bottom: `${at(hold) * 100}%` }} />}
            </div>
            <span className="cap text-[9px]">{name}</span>
          </div>
        );
      })}
    </div>
  );
}

function ModeCells({ live }: { live: LiveStereo }) {
  const mode = useStore((s) => s.mode);
  const phase = useStore((s) => s.status?.orbitPhase ?? null);
  const monitor = useStore((s) => s.monitor);
  const deg = (v: number) => `${v.toFixed(0)}°`;
  const pct = (v: number) => `${(v * 100).toFixed(0)}%`;

  if (mode.kind === "space3d") {
    const rotating = mode.motion === "rotate";
    const turn = phase === null ? null : (((phase * 180) / Math.PI) % 360 + 360) % 360;
    return (
      <>
        <Cell k="Mode" note={rotating ? "Rotate" : `${SCENE_LABEL[mode.scene]} scene`}>3D</Cell>
        {rotating ? (
          <>
            <Cell k="Turn" note="of the scene">{turn === null ? "—" : `${turn.toFixed(1)}°`}</Cell>
            <Cell k="One turn" note={`to the ${mode.turnDir}`}>{mode.turnSecs.toFixed(1)} s</Cell>
            <Cell k="Room" note="early reflections">{mode.room === "dry" ? "Dry" : mode.room === "studio" ? "Studio" : "Hall"}</Cell>
          </>
        ) : (
          <>
            <Cell k="Width" note="left to right">{deg(mode.width)}</Cell>
            <Cell k="Height" note="above ear level">{deg(mode.height)}</Cell>
            {mode.scene === "dome" ? <Cell k="Above" note="of the ambience">{pct(mode.above)}</Cell> : <Cell k="Movement" note="of the parts">{mode.motion === "drift" ? "Drift" : "Still"}</Cell>}
          </>
        )}
      </>
    );
  }
  if (mode.kind === "upmix" || mode.kind === "virtualSurround") {
    const soloed = monitor.solo ? channelNames(mode.layout).filter((_, c) => monitor.solo & (1 << c)) : [];
    return (
      <>
        <Cell k="Mode" note={`upmix, ${mode.profile === "clean" ? "Clean" : mode.profile === "ambient" ? "Ambient" : "Custom"}`}>{mode.layout}</Cell>
        {soloed.length ? <Cell k="Solo" note="monitoring only">{soloed.join(" ")}</Cell> : <Cell k="Centre" note="pulled to FC">{pct(mode.centreLevel)}</Cell>}
        <Cell k="Surround" note={mode.layout === "7.1" ? "sides and back" : "to BL and BR"}>{pct(mode.surroundLevel)}</Cell>
      </>
    );
  }
  if (mode.kind === "objects") {
    return (
      <>
        <Cell k="Mode" note="3D workspace">3D</Cell>
        <Cell k="Sources" note="placed by you">{mode.objects.length}</Cell>
        <Cell k="Listener" note="turn">{deg(mode.listenerYaw)}</Cell>
      </>
    );
  }
  const c = live.scope?.correlation ?? null;
  const b = live.scope?.balanceDb ?? null;
  return (
    <>
      <Cell k="Mode" note={monitor.check === "off" ? "nothing moved" : `${CHECK_LABEL[monitor.check].toLowerCase()} check on`}>Original</Cell>
      <Cell k="Correlation" note={c === null ? "" : c >= 0 ? "in phase" : "out of phase"}>{c === null ? "—" : `${c >= 0 ? "+" : "−"}${Math.abs(c).toFixed(2)}`}</Cell>
      <Cell k="Balance" note="dB">{b === null ? "—" : `${Math.abs(b).toFixed(1)} ${Math.abs(b) < 0.05 ? "" : b > 0 ? "L" : "R"}`}</Cell>
      <Cell k="Width" note={monitor.check === "mono" ? "while checking" : "stereo image"}>{monitor.check === "mono" ? "0%" : live.image ? `${live.image.widthPct.toFixed(0)}%` : "—"}</Cell>
    </>
  );
}

export function SpatialReadouts({ live }: { live: LiveStereo }) {
  const layout = useStore((s) => s.track?.outputLayout);
  const output = useOutput();
  // headphones get two ears, whatever the layout being rendered for them
  const ears = useStore((s) => s.mode.kind === "virtualSurround" || ((s.mode.kind === "space3d" || s.mode.kind === "objects") && s.mode.target === "headphones"));
  return (
    <div className="grid h-[122px] shrink-0 grid-cols-[minmax(0,1.35fr)_minmax(0,1fr)] gap-2">
      <div className="lcd grid grid-flow-col auto-cols-fr" role="group" aria-label="Mode read-outs"><ModeCells live={live} /></div>
      <div className="lcd flex items-stretch gap-3 px-3 py-2" role="group" aria-label="Output bus">
        <div className="flex w-[104px] shrink-0 flex-col justify-center gap-0.5">
          <span className="label">Output bus</span>
          <span className="num whitespace-nowrap text-[15px] text-bone">{output.name}</span>
          <span className="cap leading-[1.4]">{output.note}</span>
        </div>
        <Meters names={ears ? ["L", "R"] : channelNames(layout)} />
      </div>
    </div>
  );
}
