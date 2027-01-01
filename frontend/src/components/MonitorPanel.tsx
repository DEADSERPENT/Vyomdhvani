// What is on the output right now, and how it is listened to.
import { Knob, PeakMeter } from "../controls";
import { channelNames, fmtRate } from "../lib/format";
import { CHECK_LABEL } from "../lib/spatial";
import { DIM_DB, LEVEL_MIN, outputKey, roomOf } from "../lib/speakers";
import { actions, useStore } from "../lib/store";
import type { MonitorState } from "../services/types";
import { Panel, Segmented, Spec } from "./ui";

const CHECKS: MonitorState["check"][] = ["off", "mono", "left", "right", "swap"];
const db = (v: number) => `${v < 0 ? "−" : ""}${Math.abs(v).toFixed(1)} dB`;

export function MonitorPanel() {
  const track = useStore((s) => s.track);
  const status = useStore((s) => s.status);
  const monitor = useStore((s) => s.monitor);
  const listen = useStore((s) => s.listen);
  const reference = useStore((s) => roomOf(s.speakers, outputKey(s.deviceId, s.devices)).referenceDb);
  const names = channelNames(track?.outputLayout ?? "stereo");
  const state = !track ? "no signal" : status?.state ?? "idle";
  const key = (c: number, kind: "solo" | "mute") => {
    const on = (monitor[kind] & (1 << c)) !== 0;
    return <button type="button" className="tl-ms" data-on={on} data-tone={kind === "solo" ? "solo" : undefined} aria-pressed={on} aria-label={`${kind === "solo" ? "Solo" : "Mute"} ${names[c]}`} onClick={() => (kind === "solo" ? actions.toggleSpeakerSolo(c) : actions.toggleSpeakerMute(c))}>{kind === "solo" ? "S" : "M"}</button>;
  };
  return (
    <Panel fig="Fig. 15" title="Monitoring" className="min-h-fit flex-1 shrink-0" bodyClass="flex min-h-0 flex-1 flex-col gap-3 p-3" aside={<span className={`chip ${state === "playing" ? "chip-ok" : ""}`}>{state}</span>}>
      <div className="flex min-h-[200px] flex-1 items-stretch gap-3">
        <div className="flex min-w-0 flex-1 flex-col gap-1.5">
          <PeakMeter className="min-h-[150px] w-full flex-1 basis-0" channels={names.map((_, i) => i)} labels={names} ariaLabel="Output level of each speaker in dBFS" />
          {names.length > 2 && (
            <div className="mx-auto grid w-full max-w-[420px] gap-1" style={{ gridTemplateColumns: `repeat(${names.length}, minmax(0, 1fr))` }}>
              {names.map((n, i) => <span key={n} className="flex flex-col items-center gap-1">{key(i, "solo")}{key(i, "mute")}</span>)}
            </div>
          )}
        </div>
        <div className="flex w-[116px] shrink-0 flex-col items-center gap-2">
          <Knob label="Listening level" value={listen.levelDb} min={LEVEL_MIN} max={0} step={0.5} defaultValue={0} format={db} onChange={(levelDb) => actions.setListen({ levelDb })} hint="How loud the speakers are driven. Meters and exports stay as they are" />
          <button type="button" className={`btn btn-sm w-full justify-center ${listen.dim ? "btn-signal" : ""}`} aria-pressed={listen.dim} title={`Turns listening down by ${-DIM_DB} dB`} onClick={() => actions.setListen({ dim: !listen.dim })}>Dim</button>
          <button type="button" className="btn btn-sm w-full justify-center" disabled={reference === null || reference === listen.levelDb} title="Go back to the level kept for this output" onClick={() => reference !== null && actions.setListen({ levelDb: reference, dim: false })}>{reference === null ? "Reference" : `Ref ${db(reference)}`}</button>
          <button type="button" className="btn btn-sm btn-ghost w-full justify-center" disabled={reference === listen.levelDb} title="Keep this listening level as the reference of this output" onClick={() => actions.patchRoom({ referenceDb: listen.levelDb })}>Set reference</button>
        </div>
      </div>
      {names.length === 2 && <Segmented<MonitorState["check"]> id="device-check" value={monitor.check} onChange={(check) => actions.setMonitor({ check })} options={CHECKS.map((value) => ({ value, label: value === "off" ? "Stereo" : CHECK_LABEL[value] }))} />}
      <dl className="m-0 grid grid-cols-2 gap-x-6">
        <Spec k="Layout" v={track?.outputLayout ?? "—"} />
        <Spec k="Sample rate" v={track ? fmtRate(track.outputRate) : "—"} />
        <Spec k="Buffered" v={status ? `${status.bufferedMs.toFixed(0)} ms` : "—"} />
        <Spec k="Underruns" v={String(status?.underruns ?? 0)} tone={status?.underruns ? "amber" : undefined} />
        <Spec k="Clipped" v={String(status?.clippedSamples ?? 0)} tone={status?.clippedSamples ? "signal" : undefined} />
        <Spec k="Processing" v={status ? `${status.latencyFrames} fr` : "—"} />
      </dl>
    </Panel>
  );
}
