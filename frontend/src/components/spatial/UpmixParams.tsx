// 5.1 / 7.1 upmix: layout, profile, the six knobs, the low end, and every speaker with solo and mute.

import { ParamGroup, ParamKnob } from "../../controls";
import { channelNames } from "../../lib/format";
import { heard, PROFILES } from "../../lib/spatial";
import { actions, useStore } from "../../lib/store";
import type { UpmixMode, UpmixProfile, VirtualMode } from "../../services/types";
import { Segmented, Switch } from "../ui";
import { DownmixParams } from "./Downmix";

const KNOBS = [
  ["mode.surround.centreLevel", "centreLevel", "Centre"],
  ["mode.surround.surroundLevel", "surroundLevel", "Surround"],
  ["mode.surround.decorrelation", "decorrelation", "Spread"],
  ["mode.surround.rearDelayMs", "rearDelayMs", "Rear delay"],
  ["mode.surround.rearHighCutHz", "rearHighCutHz", "Rear tone"],
  ["mode.surround.frontWidth", "frontWidth", "Front width"],
] as const;

/** Meter fill for a level, 0..1 over the 60 dB the meters show. */
const fill = (db: number) => Math.max(0, Math.min(1, (db + 60) / 60));

function Speakers({ layout, speakers }: { layout: string; speakers: boolean }) {
  const playing = useStore((s) => s.status?.state === "playing");
  const peaks = useStore((s) => s.status?.peaksDb);
  const monitor = useStore((s) => s.monitor);
  return (
    <div className="hair-t pt-2">
      <div className="mb-1 flex justify-between"><span className="label">Speakers</span><span className="cap">solo one to check it</span></div>
      <ul className="m-0 list-none p-0">
        {channelNames(layout).map((name, c) => {
          // on headphones the meters show the two ears, so a single speaker has no level of its own to show
          const db = speakers && playing && heard(monitor, c) ? (peaks?.[c] ?? -120) : -120;
          const key = (on: boolean, letter: "S" | "M", toggle: () => void, what: string) => (
            <button type="button" className="btn btn-sm !h-[18px] !w-[22px] !px-0 aria-pressed:border-amber aria-pressed:bg-amber-tint aria-pressed:text-amber" aria-pressed={on} aria-label={`${what} ${name}`} onClick={toggle}>{letter}</button>
          );
          return (
            <li key={name} className="hair-b flex items-center gap-2 py-[2px] last:border-0">
              <span className="num w-[14px] text-[10px] text-mute">{c + 1}</span>
              <span className="label-b w-[30px]">{name}</span>
              <span className="relative h-[5px] flex-1 bg-well"><span className={`absolute inset-y-0 left-0 ${db > -12 ? "bg-amber" : "bg-bone"}`} style={{ width: `${fill(db) * 100}%` }} /></span>
              <span className="num w-[28px] text-right text-[10px] text-bone-dim">{!speakers ? "—" : db > -100 ? db.toFixed(0) : "−∞"}</span>
              {key((monitor.solo & (1 << c)) !== 0, "S", () => actions.toggleSpeakerSolo(c), "Solo")}
              {key((monitor.mute & (1 << c)) !== 0, "M", () => actions.toggleSpeakerMute(c), "Mute")}
            </li>
          );
        })}
      </ul>
    </div>
  );
}

export function UpmixParams({ mode }: { mode: UpmixMode | VirtualMode }) {
  const bassManagement = useStore((s) => s.params.bassManagement);
  const speakers = mode.kind === "upmix";
  const channels = useStore((s) => s.track?.channels) ?? 2;
  // a source that has its surrounds already is converted: there is nothing to derive
  const convert = speakers && channels > 2;
  const setProfile = (profile: UpmixProfile) => actions.patchMode(profile === "custom" ? { profile } : { profile, ...PROFILES[profile] });
  return (
    <div className="flex flex-col gap-2.5">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="flex flex-col gap-1">
          <span className="label">Speaker layout</span>
          <Segmented id="surround-layout" value={mode.layout} onChange={(layout) => actions.patchMode({ layout })} options={[{ value: "5.1", label: "5.1" }, { value: "7.1", label: "7.1" }]} />
        </div>
        {!convert && <div className="flex flex-col gap-1">
          <span className="label">Profile</span>
          <Segmented id="upmix-profile" value={mode.profile} onChange={setProfile} options={[{ value: "clean", label: "Clean" }, { value: "ambient", label: "Ambient" }, { value: "custom", label: "Custom" }]} />
        </div>}
      </div>

      {convert ? <div className="hair-t pt-2"><DownmixParams channels={channels} /></div> : <div className="hair-t pt-2">
        <div className="mb-2 flex items-center justify-between gap-2">
          <span className="label" title="Matrix decoding steers what is out of phase between left and right to the surrounds, where an encoder put it">Surround from</span>
          <Segmented id="upmix-decode" value={mode.decode ?? "ambience"} onChange={(decode) => actions.patchMode({ decode })} options={[{ value: "ambience", label: "Ambience" }, { value: "matrix", label: "Matrix Lt/Rt" }]} />
        </div>
        {[KNOBS.slice(0, 3), KNOBS.slice(3)].map((row, i) => (
          <ParamGroup key={i}>
            {row.map(([id, field, label]) => <ParamKnob size={34} key={id} id={id} label={label} value={mode[field]} onChange={(v) => actions.patchMode({ [field]: v, profile: "custom" })} />)}
          </ParamGroup>
        ))}
      </div>}

      <div className="hair-t grid grid-cols-2 gap-4 pt-2">
        <Switch label="Synthetic LFE" on={mode.kind === "upmix" && mode.lfe && !convert} disabled={!speakers || convert} onChange={(v) => actions.patchMode({ lfe: v })} hint="Low end below 120 Hz to the subwoofer" />
        <Switch label="Bass manager" on={speakers && bassManagement} disabled={!speakers} onChange={(v) => actions.patchParams({ bassManagement: v })} hint="For small speakers, crossover 80 Hz" />
      </div>

      <Speakers layout={mode.layout} speakers={speakers} />
    </div>
  );
}
