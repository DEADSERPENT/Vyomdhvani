import { motion } from "motion/react";
import { Pause, Play, SkipBack, SkipForward, Square, Volume2, VolumeX } from "lucide-react";
import { useRef, useState } from "react";
import { fmtTime } from "../lib/format";
import { actions, useStore } from "../lib/store";
import { Slider } from "./ui";

function Clock() {
  const pos = useStore((s) => s.status?.positionSecs ?? 0);
  const dur = useStore((s) => s.status?.durationSecs ?? s.track?.durationSecs ?? null);
  return (
    <div className="lcd flex items-baseline gap-3 px-3 py-1.5">
      <span className="display-i num text-[30px] leading-none text-bone">{fmtTime(pos)}</span>
      <span className="label num">/ {dur != null ? fmtTime(dur, false) : "--:--"}</span>
    </div>
  );
}

function Scrubber() {
  const pos = useStore((s) => s.status?.positionSecs ?? 0);
  const dur = useStore((s) => s.status?.durationSecs ?? s.track?.durationSecs ?? 0);
  const [drag, setDrag] = useState<number | null>(null);
  const lastSent = useRef(0);
  const value = drag ?? pos;
  const fill = dur > 0 ? (Math.min(value, dur) / dur) * 100 : 0;
  return (
    <input
      type="range" aria-label="Seek" min={0} max={dur || 1} step={0.01} value={Math.min(value, dur || 1)} disabled={!dur}
      style={{ "--fill": `${fill}%` } as React.CSSProperties}
      onChange={(e) => {
        const v = parseFloat(e.target.value);
        setDrag(v);
        const now = performance.now();
        if (now - lastSent.current > 70) {
          lastSent.current = now;
          void actions.seek(v);
        }
      }}
      onPointerUp={() => {
        if (drag !== null) void actions.seek(drag);
        setDrag(null);
      }}
      onKeyUp={() => setDrag(null)}
    />
  );
}

export function Transport() {
  const state = useStore((s) => s.status?.state ?? "paused");
  const loaded = useStore((s) => s.track !== null);
  const sys = useStore((s) => s.systemVolume);
  const underruns = useStore((s) => s.status?.underruns ?? 0);
  const buffered = useStore((s) => s.status?.bufferedMs ?? 0);
  const latency = useStore((s) => s.status?.latencyFrames ?? 0);
  const playing = state === "playing";
  const hasNext = useStore((s) => s.queueIndex + 1 < s.queue.length);

  return (
    <footer className="hair-t grid h-[72px] shrink-0 grid-cols-[auto_1fr_auto] items-center gap-6 bg-panel px-4 backdrop-blur-sm">
      <div className="flex items-center gap-4">
        <motion.button
          type="button" aria-label={playing ? "Pause" : "Play"} title={playing ? "Pause (Space or K)" : "Play (Space or K)"} disabled={!loaded}
          onClick={() => void actions.togglePlay()}
          whileHover={{ scale: 1.05 }} whileTap={{ scale: 0.93 }} transition={{ type: "spring", stiffness: 420, damping: 24 }}
          className={`flex h-[44px] w-[44px] cursor-pointer items-center justify-center rounded-full border transition-colors disabled:cursor-not-allowed disabled:opacity-30 ${
            playing ? "border-signal bg-signal text-ink" : "border-bone-dim bg-transparent text-bone hover:border-bone"
          }`}
        >
          {playing ? <Pause size={20} strokeWidth={2.2} /> : <Play size={20} strokeWidth={2.2} className="translate-x-[1px]" />}
        </motion.button>
        <button type="button" aria-label="Previous track" title="Previous track, or back to the start" disabled={!loaded} onClick={() => void actions.queuePrev()} className="btn btn-ghost h-[36px] w-[36px] p-0"><SkipBack size={14} /></button>
        <button type="button" aria-label="Next track" title="Next track in the queue" disabled={!hasNext} onClick={() => void actions.queueNext()} className="btn btn-ghost h-[36px] w-[36px] p-0"><SkipForward size={14} /></button>
        <button type="button" aria-label="Stop" title="Stop and return to the start" disabled={!loaded} onClick={() => void actions.stop()} className="btn btn-ghost h-[36px] w-[36px] p-0">
          <Square size={14} />
        </button>
        <div className="ml-2"><Clock /></div>
      </div>

      <div className="px-2" title="Seek. J back 5 s, L forward 5 s, K or Space play and pause."><Scrubber /></div>

      <div className="flex items-center gap-6">
        <div className="flex w-[190px] items-end gap-2" title="The Windows volume of the selected output. The volume keys and the Windows mixer move this too.">
          <div className="min-w-0 flex-1">
            <Slider
              label="System volume" value={sys?.volume ?? 0} min={0} max={1} step={0.01} disabled={!sys}
              onChange={actions.setSystemVolume} format={(v) => (sys ? `${Math.round(v * 100)} %` : "n/a")}
            />
          </div>
          <button
            type="button" aria-label={sys?.muted ? "Unmute" : "Mute"} aria-pressed={sys?.muted ?? false} disabled={!sys}
            onClick={() => void actions.toggleMute()} className={`btn btn-ghost mb-[1px] h-[26px] w-[26px] shrink-0 p-0 ${sys?.muted ? "!text-signal" : ""}`}
          >
            {sys?.muted ? <VolumeX size={14} /> : <Volume2 size={14} />}
          </button>
        </div>
        <dl className="m-0 grid grid-cols-[auto_auto] gap-x-4 gap-y-0 text-[11.5px]">
          <dt className="label">Buffer</dt><dd className="num m-0 text-right text-bone">{buffered.toFixed(0)} ms</dd>
          <dt className="label">Underruns</dt>
          <dd className={`num m-0 text-right ${underruns ? "text-signal" : "text-oxide"}`}>{underruns}</dd>
          <dt className="label">Latency</dt><dd className="num m-0 text-right text-bone">{latency} fr</dd>
        </dl>
      </div>
    </footer>
  );
}
