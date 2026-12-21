import { actions, useStore } from "../lib/store";

/** A/B: the processed signal against the original, with the original raised or lowered to the same measured loudness. */
export function AbToggle() {
  const ab = useStore((s) => s.ab);
  const loaded = useStore((s) => s.track !== null);
  const busy = useStore((s) => s.busy === "Measuring loudness");
  const btn = (label: string, on: boolean, title: string, onClick: () => void) => (
    <button type="button" aria-pressed={on} title={title} disabled={!loaded || busy} onClick={onClick}>{label}</button>
  );
  return (
    <div className="flex items-center gap-2" role="group" aria-label="A/B comparison"><span className="seg seg-signal">
      {btn("A", !ab, "As set: EQ, effects and gain on", () => actions.exitAb())}
      {btn("B", !!ab, "Original: EQ, effects and gain off, raised or lowered to the same measured loudness", () => void actions.toggleAb(true))}
      </span>
      <span className={`num text-[9px] tracking-[0.04em] text-mute ${ab || busy ? "" : "hidden"}`} title={ab ? `Processed ${ab.processedLufs.toFixed(1)} LUFS, original ${ab.rawLufs.toFixed(1)} LUFS over ${ab.measuredSecs.toFixed(0)} s` : "Loudness-matched against the original"}>
        {busy ? "measuring…" : ab ? `B ${ab.matchDb >= 0 ? "+" : "\u2212"}${Math.abs(ab.matchDb).toFixed(1)} dB match` : "level matched"}
      </span>
    </div>
  );
}
