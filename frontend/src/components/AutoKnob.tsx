import { Knob, type KnobProps } from "../controls/Knob";
import { steer, useAuto, useHasLane } from "../lib/ride";

/** A knob of a channel that automation can move: it follows its lane, in amber, and records the hand in Touch and Latch. */
export function AutoKnob({ track, param, log, ...k }: KnobProps & { track: string; param: string | null; log?: boolean }) {
  const name = param ?? "-";
  const value = useAuto(track, name, k.value, log), lane = useHasLane(track, name);
  return <Knob {...k} value={Math.min(k.max, Math.max(k.min, value))} tone={lane ? "amber" : k.tone} onChange={(v) => { if (!param || !steer(track, param, v)) k.onChange(v); }} />;
}
