// Speaker calibration of the output in use: distance, level and polarity of each speaker, and the profiles kept by name.
import { useEffect, useState } from "react";
import { RotateCcw, Save, Square, Trash2, Volume1 } from "lucide-react";
import { NumericField } from "../controls";
import { channelNames } from "../lib/format";
import { delaysMs, DISTANCE, flatSpeakers, isFlat, matchLevels, outputKey, roomOf, speakersOf, TRIM_MIN, type SpeakerCal } from "../lib/speakers";
import { actions, useStore } from "../lib/store";
import { FULL_NAME } from "../lib/speakerNames";
import { Panel, Switch } from "./ui";

const LAYOUTS = ["stereo", "5.1", "7.1"];

/** Where each speaker stands, degrees to the right of straight ahead (ITU-R BS.775). The subwoofer's direction does not matter. */
const ANGLE: Record<string, number> = { FL: -30, FR: 30, FC: 0, LFE: 60, BL: -135, BR: 135, SL: -90, SR: 90, TFL: -45, TFR: 45, TBL: -145, TBR: 145 };

/** The room from above, to scale: every speaker at its distance from the listener. */
function RoomPlan({ names, list, delay, active }: { names: string[]; list: SpeakerCal[]; delay: number[]; active: number | null }) {
  const far = Math.max(...list.map((s) => s.distanceM)), step = far > 5 ? 2 : far > 2 ? 1 : 0.5;
  const rings = Array.from({ length: Math.ceil(far / step) }, (_, i) => (i + 1) * step), R = rings[rings.length - 1];
  const surround = names.length > 2;
  // the front half is all a stereo pair needs
  const top = -126, height = surround ? 236 : 150, r = (m: number) => (m / R) * 100;
  return (
    <div className="flex-1 basis-0 border border-rule bg-[#0d0c0a]" style={{ minHeight: surround ? 290 : 170 }}>
      <svg viewBox={`-190 ${top} 380 ${height}`} className="block h-full max-h-full w-full" style={{ minHeight: surround ? 288 : 168 }} role="img" aria-label={`Plan of the room: ${names.map((n, i) => `${FULL_NAME[n] ?? n} at ${list[i].distanceM.toFixed(2)} metres`).join(", ")}`}>
        <g className="fill-none stroke-rule-strong" strokeWidth={0.6}>
          {rings.map((m) => <circle key={m} r={r(m)} strokeDasharray="2 3" />)}
          <path d="M-100 0H100M0 -100V100" strokeOpacity={0.4} />
        </g>
        {rings.map((m) => <text key={m} x={r(m) * 0.985} y={-3} textAnchor="end" fontSize={6.5} className="fill-mute">{m} m</text>)}
        <circle r={7} className="fill-ink stroke-bone-dim" strokeWidth={1} /><path d="M-3 -6.5L0 -11L3 -6.5" className="fill-bone-dim" />
        {names.map((n, i) => {
          const a = ((ANGLE[n] ?? 0) * Math.PI) / 180, d = r(list[i].distanceM), x = Math.sin(a) * d, y = -Math.cos(a) * d, on = active === i;
          // the centre has speakers on both sides: its label goes over it
          const mid = Math.abs(x) < 1, side = x < 0 ? -1 : 1;
          const label = { x: mid ? 0 : x + side * 11, textAnchor: mid ? "middle" as const : side < 0 ? "end" as const : "start" as const };
          return (
            <g key={n}>
              <line x1={0} y1={0} x2={x} y2={y} className={on ? "stroke-signal" : "stroke-rule-strong"} strokeWidth={on ? 1.4 : 0.7} />
              <g transform={`translate(${x} ${y}) rotate(${ANGLE[n] ?? 0})`}><rect x={-7} y={-6} width={14} height={9} rx={1.5} className={on ? "fill-signal" : "fill-oxide"} /></g>
              <text {...label} y={mid ? y - 16 : y - 2} fontSize={8} className="fill-bone">{n}{list[i].invert ? " −" : ""}</text>
              <text {...label} y={mid ? y - 9 : y + 6} fontSize={6.5} className="fill-bone-dim">{delay[i].toFixed(2)} ms · {list[i].trimDb.toFixed(1)} dB</text>
            </g>
          );
        })}
      </svg>
    </div>
  );
}

export function SpeakerCalibration() {
  const setup = useStore((s) => s.speakers);
  const room = useStore((s) => roomOf(s.speakers, outputKey(s.deviceId, s.devices)));
  const key = useStore((s) => outputKey(s.deviceId, s.devices));
  const playing = useStore((s) => s.track?.outputLayout ?? "stereo");
  const test = useStore((s) => s.channelTest);
  const [chosen, setChosen] = useState<string | null>(null);
  const layout = chosen ?? playing;
  const names = channelNames(layout);
  const list = speakersOf(room, layout, names.length);
  const delay = delaysMs(list);
  const [spl, setSpl] = useState<(number | null)[]>([]);
  const [name, setName] = useState("");
  // readings belong to the speakers they were taken from
  useEffect(() => setSpl([]), [layout, key]);
  const set = (i: number, patch: Partial<SpeakerCal>) => actions.setSpeakers(layout, list.map((s, k) => (k === i ? { ...s, ...patch } : s)));
  const read = spl.filter((v) => v != null).length;
  const profiles = setup.profiles.filter((p) => p.layout === layout);
  const same = (a: SpeakerCal[], b: SpeakerCal[]) => JSON.stringify(a) === JSON.stringify(b);

  return (
    <Panel
      fig="Fig. 13" title="Speaker calibration" className="min-h-fit flex-1 shrink-0" bodyClass="flex min-h-0 flex-1 flex-col gap-3 p-3"
      aside={<span className={`chip ${room.on && !isFlat(list) ? "chip-on" : ""}`}>{!room.on ? "off" : isFlat(list) ? "flat" : "in use"}</span>}
    >
      <div className="flex flex-wrap items-center gap-2">
        {(LAYOUTS.includes(playing) ? LAYOUTS : [...LAYOUTS, playing]).map((l) => (
          <button key={l} type="button" aria-pressed={layout === l} disabled={!!test} onClick={() => setChosen(l)} className={`btn btn-sm ${layout === l ? "btn-signal" : ""}`}>{l}</button>
        ))}
        <span className="ml-auto w-[210px]"><Switch label="Use on this output" on={room.on} onChange={(on) => actions.patchRoom({ on })} hint="Changes what you hear on this output. Meters and exports stay as they are" /></span>
      </div>

      <table className="tbl tbl-c table-fixed [&_td]:!px-1.5 [&_th]:!px-1.5 [&_td_input]:!w-full" aria-label={`Speakers of ${layout}`}>
        <thead><tr><th className="w-[50px] min-[1600px]:w-[160px]">Speaker</th><th className="!text-right">Distance m</th><th className="!text-right">Delay ms</th><th className="!text-right">Trim dB</th><th className="w-[62px] !text-center">Polarity</th><th className="!text-right" title="What a sound level meter reads at the listening position">Reading dB</th><th className="w-[50px] !text-center">Noise</th></tr></thead>
        <tbody>
          {names.map((n, i) => {
            const on = test?.channelIndex === i, full = FULL_NAME[n] ?? n;
            return (
              <tr key={n} className={on ? "bg-signal/10" : ""}>
                <td className="truncate" title={full}><span className="num text-bone">{n}</span> <span className="text-bone-dim max-[1599px]:hidden">{full}</span></td>
                <td><NumericField label={`Distance of ${full}`} value={list[i].distanceM} min={DISTANCE.min} max={DISTANCE.max} step={0.01} format={(v) => v.toFixed(2)} onCommit={(distanceM) => set(i, { distanceM })} /></td>
                <td className="num text-right text-bone-dim">{delay[i].toFixed(2)}</td>
                <td><NumericField label={`Trim of ${full}`} value={list[i].trimDb} min={TRIM_MIN} max={0} step={0.1} format={(v) => v.toFixed(1)} onCommit={(trimDb) => set(i, { trimDb })} /></td>
                <td className="text-center"><button type="button" className="btn btn-sm" aria-pressed={list[i].invert} aria-label={`Turn the polarity of ${full} over`} title={list[i].invert ? "Turned over" : "Normal"} onClick={() => set(i, { invert: !list[i].invert })}>{list[i].invert ? "−" : "+"}</button></td>
                <td>
                  <input
                    className="field num !h-[22px] w-full !px-2 text-right" inputMode="decimal" aria-label={`Meter reading of ${full}`} placeholder="–" key={`${layout}-${key}-${spl[i] ?? ""}`} defaultValue={spl[i] ?? ""}
                    onKeyDown={(e) => { if (e.key === "Enter") e.currentTarget.blur(); }}
                    onBlur={(e) => { const t = e.target.value.trim().replace(",", "."), v = Number(t), ok = t !== "" && Number.isFinite(v) && v >= 20 && v <= 130; if (!ok) e.target.value = ""; setSpl(names.map((_, k) => (k === i ? (ok ? v : null) : spl[k] ?? null))); }}
                  />
                </td>
                <td className="text-center"><button type="button" className={`btn btn-sm ${on ? "btn-signal" : ""}`} disabled={!!test && !on} aria-label={on ? "Stop the noise" : `Play noise on ${full}`} title={on ? "Stop" : "Noise at −20 dBFS, for a sound level meter"} onClick={() => (on ? void actions.stopChannelTest() : void actions.startLevelNoise(layout, list, i))}>{on ? <Square size={11} /> : <Volume1 size={12} />}</button></td>
              </tr>
            );
          })}
        </tbody>
      </table>

      <div className="flex flex-wrap items-center gap-2">
        <button type="button" className="btn btn-sm" disabled={!!test} onClick={() => void actions.startLevelNoise(layout, list, null)}><Volume1 size={12} /> Noise on each in turn</button>
        <button type="button" className="btn btn-sm" disabled={!test} onClick={() => void actions.stopChannelTest()}><Square size={11} /> Stop</button>
        <button type="button" className="btn btn-sm" disabled={read < 2} title="Turns the louder speakers down to the quietest one, from the readings" onClick={() => { actions.setSpeakers(layout, matchLevels(list, names.map((_, i) => spl[i] ?? null))); setSpl([]); }}>Match levels</button>
        <button type="button" className="btn btn-sm btn-ghost" disabled={same(list, flatSpeakers(names.length))} onClick={() => actions.setSpeakers(layout, flatSpeakers(names.length))}><RotateCcw size={11} /> Flat</button>
      </div>

      <RoomPlan names={names} list={list} delay={delay} active={test?.channelIndex ?? null} />

      <div className="hair-t flex flex-wrap items-center gap-2 pt-3">
        <span className="label-b mr-1">Profiles</span>
        {profiles.map((p) => (
          <span key={p.name} className="flex">
            <button type="button" className={`btn btn-sm ${room.on && same(p.speakers, list) ? "btn-signal" : ""}`} aria-pressed={room.on && same(p.speakers, list)} onClick={() => actions.setSpeakers(layout, p.speakers)}>{p.name}</button>
            <button type="button" className="btn btn-sm btn-ghost !px-1.5" aria-label={`Delete profile ${p.name}`} title="Delete this profile" onClick={() => actions.deleteSpeakerProfile(p.name)}><Trash2 size={11} /></button>
          </span>
        ))}
        <form className="ml-auto flex items-center gap-2" onSubmit={(e) => { e.preventDefault(); if (name.trim()) { actions.saveSpeakerProfile(name.trim(), layout, list); setName(""); } }}>
          <input className="field !h-[26px] !w-[170px]" placeholder="Room or seat" aria-label="Name of the profile" maxLength={48} value={name} onChange={(e) => setName(e.target.value)} />
          <button type="submit" className="btn btn-sm" disabled={!name.trim()}><Save size={12} /> {setup.profiles.some((p) => p.name === name.trim()) ? "Replace" : "Save"}</button>
        </form>
      </div>
    </Panel>
  );
}
