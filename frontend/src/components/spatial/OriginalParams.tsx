// Original: the file untouched, what it is, how its stereo image measures, and checks by ear.

import { useEffect, useState } from "react";
import { useCanvas } from "../../hooks/useCanvas";
import { C } from "../../lib/colors";
import { CHECK_LABEL, stereoImage, type StereoImage } from "../../lib/spatial";
import { actions, useStore } from "../../lib/store";
import { bridge } from "../../services/audioBridge";
import type { MonitorState, Scope } from "../../services/types";
import { scopePoint } from "../../visualizers/Vectorscope";
import { Segmented } from "../ui";
import { DownmixParams } from "./Downmix";

export interface LiveStereo {
  scope: Scope | null;
  image: StereoImage | null;
}

/** The output's stereo window, read while something is playing. */
export function useLiveStereo(): LiveStereo {
  const playing = useStore((s) => s.status?.state === "playing");
  const [scope, setScope] = useState<Scope | null>(null);
  useEffect(() => {
    if (!playing) return;
    let live = true;
    const id = window.setInterval(() => void bridge.scope().then((s) => { if (live && s) setScope(s); }).catch(() => {}), 100);
    return () => { live = false; window.clearInterval(id); };
  }, [playing]);
  return { scope, image: scope ? stereoImage(scope.left, scope.right) : null };
}

function Goniometer({ scope }: { scope: Scope | null }) {
  const ref = useCanvas((ctx, w, h) => {
    const cx = w / 2, cy = h / 2, r = Math.min(w, h) / 2 - 2;
    if (r < 4) return;
    ctx.strokeStyle = C.rule;
    ctx.beginPath();
    ctx.moveTo(cx - r, cy - r); ctx.lineTo(cx + r, cy + r);
    ctx.moveTo(cx + r, cy - r); ctx.lineTo(cx - r, cy + r);
    ctx.stroke();
    ctx.fillStyle = C.mute;
    ctx.font = "9px 'Martian Mono Variable', monospace";
    ctx.textAlign = "center";
    ctx.fillText("M", cx, cy - r + 9);
    ctx.fillText("S", cx + r - 5, cy - 3);
    if (!scope) return;
    ctx.fillStyle = C.oxide;
    for (let i = 0; i < scope.left.length; i += 3) {
      const [x, y] = scopePoint(scope.left[i], scope.right[i]);
      ctx.fillRect(cx + Math.max(-1, Math.min(1, x)) * r, cy - Math.max(-1, Math.min(1, y)) * r, 1.6, 1.6);
    }
  }, [scope]);
  return <canvas ref={ref} className="h-[104px] w-[104px] shrink-0 rounded-[3px] border border-edge bg-well" role="img" aria-label="Goniometer: mid up, side across" />;
}

const signed = (v: number, d = 2) => `${v >= 0 ? "+" : "−"}${Math.abs(v).toFixed(d)}`;

export function OriginalParams({ live }: { live: LiveStereo }) {
  const track = useStore((s) => s.track);
  const check = useStore((s) => s.monitor.check);
  const { scope, image } = live;
  const folded = !!track && track.channels > 2 && track.outputLayout === "stereo";
  const c = scope?.correlation ?? null;
  const balance = scope?.balanceDb ?? null;
  const balanceAt = balance === null ? 50 : 50 - Math.max(-12, Math.min(12, balance)) / 24 * 100;
  const fact = (k: string, v: string, unit = "") => (
    <div className="min-w-0">
      <div className="cap">{k}</div>
      <div className="num truncate text-[13px] text-bone">{v}<span className="text-mute"> {unit}</span></div>
    </div>
  );

  return (
    <div className="flex flex-col gap-3">
      <div>
        <div className="flex items-center justify-between gap-2">
          <span className="label-b">{folded ? "Folded to stereo" : "Plays the file as it is"}</span>
          {!folded && <span className="chip text-oxide">Bit-exact path</span>}
        </div>
        <p className="cap m-0 mt-1 leading-[1.6]">{folded ? "Every channel is heard from the two speakers, at the levels below." : "Nothing is moved or mixed."} Press AB to compare with 3D or the upmix at the same loudness.</p>
      </div>

      <div className="hair-t pt-2.5">
        <div className="mb-1.5 flex justify-between"><span className="label">The file</span><span className="cap">from its header</span></div>
        <div className="grid grid-cols-4 gap-2">
          {fact("Layout", track ? (track.layout ?? (track.channels === 1 ? "mono" : track.channels === 2 ? "stereo" : `${track.channels} ch`)) : "—")}
          {fact("Rate", track ? (track.sampleRate / 1000).toFixed(1) : "—", "kHz")}
          {fact("Depth", track?.bits ? String(track.bits) : "—", "bit")}
          {fact("Out", track ? (track.outputRate / 1000).toFixed(0) : "—", "kHz")}
        </div>
      </div>

      {track && track.channels > 2 && <div className="hair-t pt-2.5"><DownmixParams channels={track.channels} /></div>}

      <div className="hair-t pt-2.5">
        <div className="mb-1.5 flex justify-between"><span className="label">Stereo image</span><span className="cap">live</span></div>
        <div className="flex gap-3">
          <Goniometer scope={scope} />
          <div className="flex flex-col justify-center gap-2">
            <div><div className="cap">Width</div><div className="num text-[18px] text-bone">{image ? image.widthPct.toFixed(0) : "—"}<span className="text-[12px] text-mute"> %</span></div></div>
            <div><div className="cap">Mono safe</div><div className={`num text-[13px] ${image && !image.monoSafe ? "text-amber" : "text-oxide"}`}>{image ? `${image.monoSafe ? "Yes" : "No"}, ${signed(image.monoLossDb, 1)} dB` : "—"}</div></div>
          </div>
        </div>
        <div className="mt-2 flex items-baseline gap-2"><span className="label">Phase correlation</span><span className="num text-[12px] text-oxide">{c === null ? "—" : signed(c)}</span></div>
        <div className="relative mt-1 h-[8px] border border-edge bg-well" role="meter" aria-label="Phase correlation" aria-valuemin={-1} aria-valuemax={1} aria-valuenow={Number((c ?? 0).toFixed(2))}>
          <div className={`absolute inset-y-0 ${(c ?? 0) >= 0 ? "bg-oxide" : "bg-signal"}`} style={{ left: (c ?? 0) >= 0 ? "50%" : `${50 + (c ?? 0) * 50}%`, width: `${Math.abs(c ?? 0) * 50}%` }} />
          <div className="absolute inset-y-0 left-1/2 w-px bg-rule-strong" />
        </div>
        <div className="cap flex justify-between"><span>−1</span><span>0</span><span>+1</span></div>
        <div className="flex items-baseline gap-2"><span className="label">Balance</span><span className="num text-[12px] text-bone">{balance === null ? "—" : Math.abs(balance) < 0.05 ? "centred" : `${Math.abs(balance).toFixed(1)} dB ${balance > 0 ? "left" : "right"}`}</span></div>
        <div className="relative mt-1 h-[8px] border border-edge bg-well">
          <div className="absolute inset-y-[-2px] w-[4px] -translate-x-1/2 bg-bone" style={{ left: `${balanceAt}%` }} />
        </div>
        <div className="cap flex justify-between"><span>L</span><span>C</span><span>R</span></div>
      </div>

      <div className="hair-t pt-2.5">
        <span className="label mb-1.5 block">Check by ear</span>
        <Segmented
          id="monitor-check" value={check} onChange={(v) => actions.setMonitor({ check: v })}
          options={(Object.keys(CHECK_LABEL) as MonitorState["check"][]).map((value) => ({ value, label: CHECK_LABEL[value] }))}
        />
        <p className="cap m-0 mt-1.5">Only changes what you hear, never the export.</p>
      </div>
    </div>
  );
}
