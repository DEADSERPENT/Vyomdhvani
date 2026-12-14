import { actions, useStore } from "../lib/store";

/** A/B: the processed signal against the original, with the original raised or lowered to the same measured loudness. */
export function AbToggle() {
  const ab = useStore((s) => s.ab);
  const loaded = useStore((s) => s.track !== null);
  const busy = useStore((s) => s.busy === "Measuring loudness");
  const btn = (label: string, on: boolean, title: string, onClick: () => void) => (
    <button
      type="button" aria-pressed={on} title={title} disabled={!loaded || busy} onClick={onClick}
      className={`h-[24px] min-w-[44px] cursor-pointer border px-2 font-[inherit] text-[11px] tracking-[0.14em] uppercase transition-colors disabled:cursor-not-allowed disabled:opacity-35 ${on ? "border-signal bg-signal/15 text-bone" : "border-rule-strong bg-transparent text-mute hover:text-bone"}`}
    >
      {label}
    </button>
  );
  return (
    <div className="flex items-center gap-2" role="group" aria-label="A/B comparison">
      {btn("A", !ab, "As set: EQ, effects and gain on", () => actions.exitAb())}
      {btn("B", !!ab, "Original: EQ, effects and gain off, raised or lowered to the same measured loudness", () => void actions.toggleAb(true))}
      <span className={`label num normal-case tracking-[0.04em] ${ab || busy ? "" : "hidden"}`} title={ab ? `Processed ${ab.processedLufs.toFixed(1)} LUFS, original ${ab.rawLufs.toFixed(1)} LUFS over ${ab.measuredSecs.toFixed(0)} s` : "Loudness-matched against the original"}>
        {busy ? "measuring…" : ab ? `B ${ab.matchDb >= 0 ? "+" : "\u2212"}${Math.abs(ab.matchDb).toFixed(1)} dB match` : "level matched"}
      </span>
    </div>
  );
}
