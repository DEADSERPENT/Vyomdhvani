import { ArrowLeftRight, AudioLines, Copy, Circle, Crosshair, FileOutput, FilePlus2, Flag, FolderOpen, Minus, Repeat, MousePointer2, Plus, Rows3, Save, Scissors, Snowflake, VolumeX, Waypoints, X } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { InspectorPage, InspectorToggle, useInspector } from "../components/Inspector";
import { Analyse } from "../components/Analyse";
import { ClipEditor, ClipEditorHeader, type EditorMode } from "../components/ClipEditor";
import { AddPart, PartEditor } from "../components/PartEditor";
import { SoundBrowser } from "../components/SoundBrowser";
import { GroupKey } from "../components/Groups";
import { AddBusKey, Mixer } from "../components/Mixer";
import { MixStudio } from "../components/MixStudio";
import { Room } from "../components/Room";
import { Routing } from "../components/Routing";
import { ScenesKey } from "../components/Scenes";
import { Takes } from "../components/Takes";
import { HEAD_W, MAX_PPS, MIN_PPS, OTHERS_H, RULER_H, Timeline, type Tool } from "../components/Timeline";
import { Panel, Segmented, Spec } from "../components/ui";
import { AUTO_MODES } from "../lib/ride";
import { actions, notify, store, useStore, remember, remembered } from "../lib/store";
import { bridge } from "../services/audioBridge";
import {
  channelChoices, findClip, fmtBars, fmtClock, fmtSpan, barFrames, GRIDS, mediaName, nextClip, RECORD_MODES, type GridKind, type StudioClip, type StudioDoc, type StudioTrack, silentTake,
} from "../lib/studio";

/** Where the playhead is, in bars and as a clock: the engine's position while it plays the timeline, else the placed cursor. */
function useFrame(doc: StudioDoc) {
  const status = useStore((s) => s.status);
  const cursor = useStore((s) => s.studioCursor);
  const live = useStore((s) => s.track?.path === "Timeline");
  return live && status ? Math.round(status.positionSecs * doc.sampleRate) : cursor;
}

function Readouts({ doc }: { doc: StudioDoc }) {
  const t = doc.tempo[0] ?? { bpm: 120, numerator: 4, denominator: 4 };
  const [bpm, setBpm] = useState(String(t.bpm));
  useEffect(() => setBpm(String(t.bpm)), [t.bpm]);
  const commitTempo = (b: number, n: number, d: number) => {
    if (b === t.bpm && n === t.numerator && d === t.denominator) return;
    void actions.studioOp({ op: "tempo", bpm: b, numerator: n, denominator: d });
  };
  const cell = (k: string, v: React.ReactNode, w = "") => (
    <div className={`flex min-w-0 items-center gap-2 border-l border-rule pl-3 first:border-l-0 first:pl-0 ${w}`}>
      <div className="label max-[1799px]:hidden">{k}</div>
      <div className="num text-[12.5px] leading-[1.2] text-bone">{v}</div>
    </div>
  );
  return (
    <div className="lcd flex shrink-0 items-center gap-x-3 px-2.5 py-[3px]" role="group" aria-label="Session readouts">
      {cell("Tempo", (
        <span className="flex items-baseline gap-1">
          <input
            className="field num !h-[20px] !w-[48px] !px-1 text-[12px]" inputMode="decimal" value={bpm} aria-label="Tempo in beats per minute"
            onChange={(e) => setBpm(e.target.value)}
            onBlur={() => { const v = Number(bpm); if (v >= 20 && v <= 400) commitTempo(v, t.numerator, t.denominator); else setBpm(String(t.bpm)); }}
            onKeyDown={(e) => { if (e.key === "Enter") (e.target as HTMLInputElement).blur(); }}
          />
          <span className="label max-[1799px]:hidden">bpm</span>
        </span>
      ))}
      {cell("Meter", (
        <span className="flex items-center gap-1">
          <select className="field num metre-pick" value={t.numerator} aria-label="Beats per bar" onChange={(e) => commitTempo(t.bpm, Number(e.target.value), t.denominator)}>
            {Array.from({ length: 16 }, (_, i) => i + 1).map((n) => <option key={n} value={n}>{n}</option>)}
          </select>
          <span className="text-bone-dim">/</span>
          <select className="field num metre-pick" value={t.denominator} aria-label="Note value of a beat" onChange={(e) => commitTempo(t.bpm, t.numerator, Number(e.target.value))}>
            {[2, 4, 8, 16].map((n) => <option key={n} value={n}>{n}</option>)}
          </select>
        </span>
      ))}
      <div className="ml-1 flex items-center gap-2 text-[11px] max-[1799px]:hidden" title={doc.path ?? "Not saved yet"}>
        <span className={`led ${doc.dirty ? "led-a" : "led-g"}`} aria-hidden />
        <span className="truncate text-bone-dim"><span className="text-bone">{doc.name}</span> · {doc.dirty ? "unsaved changes" : doc.path ? "saved" : "empty"}</span>
      </div>
    </div>
  );
}

/** The clip being edited: where it is, how loud, how it fades, and the actions on it. */
function ClipInspector({ doc, clip, track }: { doc: StudioDoc; clip: StudioClip; track: StudioTrack }) {
  const media = doc.media.find((m) => m.id === clip.media);
  const rate = doc.sampleRate;
  const [gain, setGain] = useState<number | null>(null);
  const shown = gain ?? clip.gainDb;
  const missing = doc.missing.some((m) => m.media === clip.media);
  const next = nextClip(track, clip);
  const ms = (f: number) => Math.round((f / rate) * 1000);
  const fadeField = (label: string, frames: number, set: (f: number) => void) => (
    <label className="spec-row !items-center">
      <span className="label">{label}</span>
      <span className="flex items-center gap-1">
        <input
          key={`${clip.id}-${frames}`} className="field num !h-[24px] !w-[68px] !px-1.5 text-right text-[12px]" inputMode="numeric" defaultValue={ms(frames)} aria-label={`${label} in milliseconds`}
          onBlur={(e) => { const v = Math.max(0, Math.min(Math.round((Number(e.target.value) / 1000) * rate), clip.length)); if (Number.isFinite(v) && v !== frames) set(v); else e.target.value = String(ms(frames)); }}
          onKeyDown={(e) => { if (e.key === "Enter") (e.target as HTMLInputElement).blur(); }}
        />
        <span className="label">ms</span>
      </span>
    </label>
  );
  return (
    <Panel title={media?.recipe ? "Part" : "Clip"} aside={<span className="label num">{track.name}</span>} bodyClass="px-3.5 py-3">
      {track.frozen && <button type="button" className="btn btn-sm mb-3 w-full justify-center" onClick={() => void actions.studioFreeze(track.id, false)} title="A frozen track plays its worked-out sound. Unfreeze it to change its clips"><Snowflake size={11} /> Unfreeze {track.name}</button>}
      <div inert={!!track.frozen} className={track.frozen ? "opacity-60" : undefined}>
      <div className="display mb-2 truncate text-[24px] leading-none text-bone" title={media?.path || undefined}>{mediaName(media)}</div>
      <dl className="m-0">
        <Spec k="Starts at" v={<span className="num">{fmtBars(doc, clip.start)} · {fmtClock(clip.start, rate)}</span>} />
        <Spec k="Length" v={<span className="num">{fmtSpan(clip.length, rate)}</span>} />
        <Spec k={media?.recipe ? "From its start" : "From the file"} v={<span className="num">{fmtClock(clip.offset, rate)}</span>} />
      </dl>
      <div className="mt-3">
        <div className="label mb-1.5 flex justify-between"><span>Clip gain</span><span className="num text-bone">{shown > 0 ? "+" : shown < 0 ? "−" : ""}{Math.abs(shown).toFixed(1)} dB</span></div>
        <input
          type="range" min={-24} max={12} step={0.1} value={shown} className="tl-level w-full" aria-label="Clip gain in decibels" style={{ ["--fill" as string]: `${((shown + 24) / 36) * 100}%` }}
          onChange={(e) => setGain(Number(e.target.value))}
          onPointerUp={() => { if (gain !== null && gain !== clip.gainDb) void actions.studioOp({ op: "gain", clip: clip.id, db: gain }); setGain(null); }}
          onKeyUp={() => { if (gain !== null && gain !== clip.gainDb) void actions.studioOp({ op: "gain", clip: clip.id, db: gain }); setGain(null); }}
          onDoubleClick={() => void actions.studioOp({ op: "gain", clip: clip.id, db: 0 })}
        />
      </div>
      <dl className="m-0 mt-2">
        {fadeField("Fade in", clip.fadeIn, (f) => void actions.studioOp({ op: "fades", clip: clip.id, fadeIn: f, fadeOut: clip.fadeOut }))}
        {fadeField("Fade out", clip.fadeOut, (f) => void actions.studioOp({ op: "fades", clip: clip.id, fadeIn: clip.fadeIn, fadeOut: f }))}
      </dl>
      <div className="mt-3 flex flex-wrap gap-1.5">
        <button type="button" className="btn btn-sm" onClick={() => splitAtPlayhead()} title="Split at the playhead (S)"><Scissors size={11} /> Split</button>
        <button type="button" className="btn btn-sm" onClick={() => actions.studioRepeat(clip.id)} title="Duplicate after this clip (Ctrl+D)"><Copy size={11} /> Duplicate</button>
        <button type="button" className="btn btn-sm" aria-pressed={clip.mute} onClick={() => void actions.studioOp({ op: "mute", clip: clip.id, mute: !clip.mute })} title="Mute this clip (M)"><VolumeX size={11} /> Mute</button>
        <button type="button" className="btn btn-sm" aria-pressed={!!clip.reversed} onClick={() => void actions.studioOp({ op: "reverse", clip: clip.id })} title="Play this clip backwards (R)"><ArrowLeftRight size={11} /> Reverse</button>
        <button type="button" className="btn btn-sm" disabled={!next} onClick={() => next && crossfadeWithNext(doc, clip, next)} title="Crossfade into the next clip on this track (X)"><Waypoints size={11} /> Crossfade</button>
        <button type="button" className="btn btn-sm btn-danger" onClick={() => void actions.studioOp({ op: "delete", clip: clip.id })} title="Delete this clip (Delete)">Delete</button>
      </div>
      {missing && <div className="mt-3 rounded-[3px] border border-oxide-dim bg-oxide-tint px-2.5 py-2 text-[11.5px] leading-[1.45] text-amber">The audio file is not where the session says. This clip is silent until it is found again.</div>}
      </div>
    </Panel>
  );
}

function crossfadeWithNext(doc: StudioDoc, clip: StudioClip, next: StudioClip) {
  const end = clip.start + clip.length;
  // overlapping clips crossfade over their overlap; clips that touch get a quarter of a second
  const length = end > next.start ? 0 : Math.min(next.length, Math.round(doc.sampleRate * 0.25));
  void actions.studioOp({ op: "crossfade", first: clip.id, second: next.id, length });
}

/** What a move of a control does to its automation while the timeline plays. */
function AutoMode() {
  const mode = useStore((s) => s.autoMode), writing = useStore((s) => Object.keys(s.rides).length > 0);
  return (
    <select className="field auto-mode" data-mode={mode} data-writing={writing} aria-label="Automation mode" title={`Automation: ${AUTO_MODES.find((m) => m.id === mode)?.hint}`} value={mode} onChange={(e) => store.set({ autoMode: e.target.value as typeof mode })}>
      {AUTO_MODES.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
    </select>
  );
}

/** Split the selected clip (or the one under the playhead) where the playhead is. */
function markAtPlayhead() {
  const s = store.get();
  const doc = s.studio;
  if (!doc) return;
  const frame = actions.studioFrame();
  void actions.studioOp({ op: "addMarker", frame });
}

function splitAtPlayhead() {
  const s = store.get();
  const doc = s.studio;
  if (!doc) return;
  const frame = actions.studioFrame();
  const inside = doc.tracks.flatMap((t) => t.clips).filter((c) => frame > c.start && frame < c.start + c.length);
  const target = inside.find((c) => c.id === s.studioSel) ?? inside[0];
  if (!target) return notify("Move the playhead inside a clip to split it.", "error");
  void actions.studioOp({ op: "split", clip: target.id, at: frame }, (d) => d.tracks.flatMap((t) => t.clips).find((c) => c.start === frame && c.media === target.media && c.id !== target.id)?.id ?? target.id);
}

/** The markers of the work: named positions on the ruler. Select one to rename it, jump to it or take it away. */
function Markers({ doc }: { doc: StudioDoc }) {
  const sel = useStore((s) => s.studioMarker);
  const frame = useFrame(doc);
  const add = () => void actions.studioOp({ op: "addMarker", frame });
  const addRegion = () => { const [a, b] = doc.loopRange ?? [frame, Math.round(frame + barFrames(doc) * 4)]; void actions.studioOp({ op: "addMarker", frame: a, end: b }); };
  return (
    <Panel
      title="Markers" bodyClass="p-0"
      aside={<><button type="button" className="btn btn-sm" onClick={add} aria-label="Add a marker at the playhead"><Flag size={11} /> Marker</button><button type="button" className="btn btn-sm" onClick={addRegion} title="A named stretch: the range on the ruler, or four bars from the playhead" aria-label="Add a region"><Repeat size={11} /> Region</button></>}
    >
      {doc.markers.length === 0 ? (
        <p className="label m-0 px-3.5 py-3">No markers</p>
      ) : (
        <ul className="m-0 max-h-[168px] list-none overflow-y-auto p-0" aria-label="Markers">
          {doc.markers.map((m) => (
            <li key={m.id} className="flex items-center gap-1.5 border-b border-rule px-2.5 py-1 last:border-b-0" data-selected={sel === m.id} style={sel === m.id ? { background: "rgb(255 90 54 / 0.08)" } : undefined}>
              <input
                className="field !h-[22px] min-w-0 flex-1 !px-1.5 !text-[12.5px]" defaultValue={m.name} key={m.name} aria-label={`Name of ${m.name}`}
                onFocus={() => actions.selectMarker(m.id)}
                onBlur={(e) => { const v = e.target.value.trim(); if (v && v !== m.name) void actions.studioOp({ op: "renameMarker", id: m.id, name: v }); else e.target.value = m.name; }}
                onKeyDown={(e) => { if (e.key === "Enter") (e.target as HTMLInputElement).blur(); }}
              />
              <span className="num w-[58px] shrink-0 text-right text-[11px] text-bone-dim">{fmtClock(m.frame, doc.sampleRate).replace(/^0:/, "").slice(0, 8)}</span>
              {m.end != null && <button type="button" className="btn btn-ghost !h-[22px] !w-[22px] p-0" aria-label={`Loop ${m.name}`} title="Make it the range on the ruler" onClick={() => { actions.selectMarker(m.id); void actions.studioSetLoop([m.frame, m.end!]); }}><Repeat size={12} /></button>}
              <button type="button" className="btn btn-ghost !h-[22px] !w-[22px] p-0" aria-label={`Go to ${m.name}`} title="Move the playhead here" onClick={() => { actions.selectMarker(m.id); actions.studioSeek(m.frame, doc.sampleRate); }}><Crosshair size={12} /></button>
              <button type="button" className="btn btn-ghost !h-[22px] !w-[22px] p-0" aria-label={`Delete ${m.name}`} title="Delete the marker" onClick={() => void actions.studioOp({ op: "removeMarker", id: m.id })}><X size={12} /></button>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}

const SWATCHES = ["#f0b84a", "#6fcdbf", "#ff7a52", "#9cb4ff", "#d98fd0", "#b7d46a", "#e6c9a0", "#7fd1e8"];

/** The delay from the output into an input: what is remembered, and the key that measures it. */
function DelayRow({ input }: { input: string | null }) {
  const recording = useStore((s) => !!s.recording);
  const [ms, setMs] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let on = true;
    setMs(null);
    bridge.recordDelay(input).then((v) => { if (on) setMs(v); }, () => {});
    return () => { on = false; };
  }, [input]);
  const measure = async () => {
    setBusy(true);
    const v = await actions.measureRecordDelay(input);
    if (v != null) setMs(v);
    setBusy(false);
  };
  return (
    <div className="flex items-center justify-between gap-3">
      <span className="label">Delay</span>
      <span className="flex items-center gap-2">
        <span className="num text-[12px] text-bone-dim" data-delay>{ms == null ? "Not measured" : `${ms.toFixed(1)} ms`}</span>
        <button type="button" className="btn btn-sm" disabled={recording || busy} onClick={() => void measure()} title="Plays ten short chirps through the speakers and hears them with this input, so takes line up with the music">{busy ? "Listening" : "Measure"}</button>
      </span>
    </div>
  );
}

/** Where an armed track records from. */
function RecordFrom({ track }: { track: StudioTrack }) {
  const arm = useStore((s) => s.armed[track.id]);
  const inputs = useStore((s) => s.recordInputs);
  const heard = useStore((s) => s.ears);
  const recording = useStore((s) => !!s.recording);
  useEffect(() => { if (arm) void actions.loadRecordInputs(); }, [!arm]); // eslint-disable-line react-hooks/exhaustive-deps
  const input = inputs.find((i) => (arm?.input ? i.id === arm.input : i.isDefault));
  const choices = channelChoices(input?.channels ?? 2);
  return (
    <div className="flex flex-col gap-2">
      <button type="button" className="btn btn-sm justify-center" aria-pressed={!!arm} disabled={recording} onClick={() => actions.toggleArm(track.id)}>{arm ? "Armed for recording" : "Arm for recording"}</button>
      {arm && (
        <>
          <label className="flex items-center justify-between gap-3">
            <span className="label">Input</span>
            <select className="field !h-[24px] !w-[170px] !px-2 !text-[12.5px]" value={arm.input ?? ""} disabled={recording} aria-label={`Input of ${track.name}`} onChange={(e) => actions.setArm(track.id, { input: e.target.value || null, first: 0, channels: 0 })}>
              <option value="">Default input</option>
              {inputs.map((i) => <option key={i.id} value={i.id}>{i.name}</option>)}
            </select>
          </label>
          <label className="flex items-center justify-between gap-3">
            <span className="label">Channels</span>
            <select
              className="field !h-[24px] !w-[170px] !px-2 !text-[12.5px]" value={`${arm.first}:${arm.channels}`} disabled={recording} aria-label={`Channels of ${track.name}`}
              onChange={(e) => { const [first, channels] = e.target.value.split(":").map(Number); actions.setArm(track.id, { ...arm, first, channels }); }}
            >
              {choices.map((c) => <option key={c.label} value={`${c.first}:${c.channels}`}>{c.label}</option>)}
            </select>
          </label>
          <div className="flex items-center justify-between gap-3">
            <span className="label">Hear input</span>
            <span className="flex items-center gap-2">
              {arm.monitor && heard && <span className="num text-[12px] text-bone-dim" data-monitor>{heard.latencyMs.toFixed(0)} ms</span>}
              <button type="button" className="btn btn-sm" aria-pressed={!!arm.monitor} aria-label={`Hear the input of ${track.name}`} disabled={recording} onClick={() => actions.setArm(track.id, { ...arm, monitor: !arm.monitor })} title="Hear this input as you play or sing. Use headphones, so the microphone does not hear the speakers">{arm.monitor ? "On" : "Off"}</button>
            </span>
          </div>
          <DelayRow input={arm.input ?? null} />
        </>
      )}
    </div>
  );
}

/** Record on the armed tracks, or stop: shows the time recorded and says when audio was lost. */
function RecordKey() {
  const rec = useStore((s) => s.recording);
  const armed = useStore((s) => Object.keys(s.armed).length);
  const rate = useStore((s) => s.studio?.sampleRate ?? 48000);
  const lost = rec?.takes.some((t) => t.dropped > 0 || t.error) ?? false;
  const silent = rec ? silentTake(rec.takes) : undefined;
  const mode = useStore((s) => s.recordMode), shape = useStore((s) => s.recordShape);
  const round = rec && shape?.kind === "loop" ? Math.floor(rec.frames / (shape.end - shape.start)) + 1 : 0;
  return (<>
    <select className="field auto-mode" data-mode={mode === "free" ? "read" : mode} disabled={!!rec} aria-label="Record mode" title={`Record: ${RECORD_MODES.find((m) => m.id === mode)?.hint}`} value={mode} onChange={(e) => actions.setRecordMode(e.target.value as typeof mode)}>
      {RECORD_MODES.map((m) => <option key={m.id} value={m.id}>{m.name}</option>)}
    </select>
    <button
      type="button" className={`btn btn-sm ${rec ? "btn-signal" : "btn-danger"}`} aria-pressed={!!rec} disabled={!rec && armed === 0}
      onClick={() => void actions.toggleRecord()} aria-label={rec ? "Stop recording" : "Record"}
      title={rec ? (silent ? "Stop recording. An input is completely silent." : lost ? "Stop recording. Some audio has been lost; see the message after stopping." : "Stop recording") : armed ? `Record on the armed tracks: ${RECORD_MODES.find((m) => m.id === mode)?.hint}` : "Arm a track (R) to record"}
    >
      <Circle size={10} fill="currentColor" aria-hidden />
      {rec ? <><span className="num max-[1799px]:hidden">{fmtClock(rec.frames, rate).slice(0, -4)}</span>{round ? <span className="num">Take {round}</span> : null}{lost || silent ? " !" : ""}</> : <span className="max-[1799px]:hidden">Record</span>}
    </button>
  </>);
}

/** One track: its colour (its clips are drawn in it), its folder, and its versions (playlists). */
function TrackPanel({ doc, track }: { doc: StudioDoc; track: StudioTrack }) {
  const buses = doc.tracks.filter((t) => t.kind === "bus");
  const lists = doc.playlists.filter((p) => p.track === track.id);
  const active = lists.find((p) => p.active);
  const colour = (track.colour ?? "").toLowerCase();
  const busy = useStore((s) => !!s.busy);
  return (
    <Panel title="Track" aside={<span className="label num max-w-[130px] truncate">{track.name}</span>} bodyClass="flex flex-col gap-3 px-3.5 py-3">
      <RecordFrom track={track} />
      <div className="grid grid-cols-2 gap-1.5">
        <button type="button" className="btn btn-sm justify-center" aria-pressed={!!track.frozen} disabled={busy || (!track.frozen && !track.clips.length)} onClick={() => void actions.studioFreeze(track.id, !track.frozen)} title={track.frozen ? "Work it out live again, so that its clips and effects can be changed" : "Work out its clips and effects once and play the result. Its level, pan and sends stay free"}><Snowflake size={11} /> {track.frozen ? "Unfreeze" : "Freeze"}</button>
        <button type="button" className="btn btn-sm justify-center" disabled={busy || !track.clips.length} onClick={() => void actions.studioBounce(track.id)} title="Write it with its effects to a file, on a new track beside it. This one is kept, muted"><AudioLines size={11} /> Bounce</button>
      </div>
      <div>
        <span className="label mb-1.5 block">Colour</span>
        <div className="flex flex-wrap gap-1.5" role="group" aria-label={`Colour of ${track.name}`}>
          {SWATCHES.map((c) => (
            <button
              key={c} type="button" aria-label={`Colour ${c}`} aria-pressed={colour === c} onClick={() => void actions.studioOp({ op: "colour", id: track.id, colour: c })}
              className="h-[22px] w-[22px] cursor-pointer rounded-[4px] border-0 p-0" style={{ background: c, boxShadow: colour === c ? "0 0 0 2px var(--c-ink), 0 0 0 4px var(--color-bone)" : "inset 0 0 0 1px rgb(0 0 0 / .4)" }}
            />
          ))}
        </div>
      </div>
      <label className="flex items-center justify-between gap-3">
        <span className="label">Folder</span>
        <select className="field !h-[24px] !w-[140px] !px-2 !text-[12.5px]" value={track.folder ?? ""} aria-label={`Folder of ${track.name}`} onChange={(e) => void actions.studioOp({ op: "folder", id: track.id, folder: e.target.value || null })}>
          <option value="">No folder</option>
          {buses.map((b) => <option key={b.id} value={b.id}>{b.name}</option>)}
        </select>
      </label>
      <div className="flex items-center justify-between gap-2">
        <span className="label">Version</span>
        <select
          className="field !h-[24px] !w-[112px] !px-2 !text-[12.5px]" value={active?.id ?? ""} aria-label={`Version of ${track.name}`} disabled={lists.length === 0}
          onChange={(e) => void actions.studioOp({ op: "playlistSwitch", track: track.id, id: e.target.value })}
        >
          {lists.length === 0 ? <option value="">Original</option> : lists.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
        </select>
        <button type="button" className="btn btn-sm" onClick={() => void actions.studioOp({ op: "playlistNew", track: track.id })} title="A new version, starting as a copy of this one">New</button>
      </div>
      {lists.length > 1 && (
        <div className="flex items-center justify-end gap-2">
          <button type="button" className="btn btn-ghost btn-sm" onClick={() => active && void actions.studioOp({ op: "playlistSwitch", track: track.id, id: (lists.find((p) => p.id !== active.id) ?? active).id })}>Switch</button>
          <button type="button" className="btn btn-danger btn-sm" disabled={lists.every((p) => p.active)} onClick={() => { const off = lists.find((p) => !p.active); if (off) void actions.studioOp({ op: "playlistDelete", track: track.id, id: off.id }); }}>Delete other version</button>
        </div>
      )}
    </Panel>
  );
}

function Summary({ doc }: { doc: StudioDoc }) {
  const audio = doc.tracks.filter((t) => t.kind === "audio");
  const clips = audio.reduce((n, t) => n + t.clips.length, 0);
  return (
    <Panel title="Session" bodyClass="px-3.5 py-3">
      <dl className="m-0">
        <Spec k="Tracks" v={<span className="num">{audio.length}</span>} />
        <Spec k="Clips" v={<span className="num">{clips}</span>} />
        <Spec k="Length" v={<span className="num">{fmtClock(doc.end, doc.sampleRate)}</span>} />
        <Spec k="Rate" v={<span className="num">{doc.sampleRate / 1000} kHz</span>} />
      </dl>
      <textarea
        key={doc.notes} className="field mt-2 !h-[64px] resize-none !py-1.5 !leading-[1.4]" defaultValue={doc.notes} placeholder="Notes" aria-label="Session notes"
        onBlur={(e) => { if (e.target.value !== doc.notes) void actions.studioOp({ op: "notes", text: e.target.value }); }}
      />
      <button type="button" className="btn btn-sm mt-2 w-full justify-center" disabled={doc.media.length === 0} onClick={() => void actions.studioArchive()} title="Copy the session and its audio into one folder for storage">Archive project…</button>
    </Panel>
  );
}

function EmptyStudio() {
  const doc = useStore((s) => s.studio);
  return (
    <div className="grid h-full place-items-center p-6">
      <div className="max-w-[460px] text-center">
        <div className="mx-auto mb-4 grid h-12 w-12 place-items-center rounded-full border border-rule-strong text-signal"><Rows3 size={22} strokeWidth={1.4} aria-hidden /></div>
        <h3 className="display m-0 text-[40px] leading-none text-bone">Lay it out <em className="display-it text-signal">on a timeline.</em></h3>
        <div className="flex flex-wrap justify-center gap-2">
          <button type="button" className="btn btn-signal h-9 px-5" onClick={() => void actions.studioImport()}><FilePlus2 size={13} /> Import audio</button>
          <button type="button" className="btn h-9 px-4" onClick={() => void actions.studioOp({ op: "addTrack" })}><Plus size={13} /> Add an empty track</button>
          {doc && <AddPart doc={doc} track={null} />}
        </div>
      </div>
    </div>
  );
}

type Density = "compact" | "normal" | "tall";
const LANE: Record<Density, number> = { compact: 30, normal: 46, tall: 70 };

export default function Studio() {
  const doc = useStore((s) => s.studio);
  const sel = useStore((s) => s.studioSel);
  const pickedId = useStore((s) => s.studioTrack);
  const busy = useStore((s) => s.busy);
  const ctl = useInspector();
  const [tool, setTool] = useState<Tool>("select");
  // the workspace: how tall a lane is, whether the mixer is docked under the timeline, and how tall that dock is. Kept while the application runs.
  const [density, setDensity] = useState<Density>(() => remembered("studio.density", "compact") as Density);
  type Dock = "editor" | "mixer" | "takes" | "sounds" | "none";
  const [dock, setDock] = useState<Dock>(() => { const v = remembered("studio.dockMode", remembered("studio.dock", true) === false ? "none" : "mixer"); return v === "editor" || v === "takes" || v === "sounds" || v === "none" ? v : "mixer"; });
  // the workspaces of the Studio: the timeline, the full-size mixer, and the routing matrix
  type View = "arrange" | "mix" | "routing" | "room" | "analyse";
  const [view, setView] = useState<View>(() => { const v = remembered("studio.view", "arrange"); return v === "mix" || v === "routing" || v === "room" || v === "analyse" ? v : "arrange"; });
  useEffect(() => { remember("studio.view", view); }, [view]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => { if (e.key === "F3") { e.preventDefault(); setView((v) => (v === "mix" ? "arrange" : "mix")); } else if (e.key === "F4" && !e.altKey) { e.preventDefault(); setView((v) => (v === "routing" ? "arrange" : "routing")); } else if (e.key === "F6") { e.preventDefault(); setView((v) => (v === "analyse" ? "arrange" : "analyse")); } else if (e.key === "F7") { e.preventDefault(); setView((v) => (v === "room" ? "arrange" : "room")); } };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  const [edMode, setEdMode] = useState<EditorMode>("gain");
  // what the editor shows of a part: its pattern, its sounds, or the clip as audio
  const [partView, setPartView] = useState<"pattern" | "sound" | "clip">(() => { const v = remembered("studio.edMode", "pattern"); return v === "sound" || v === "clip" ? v : "pattern"; });
  useEffect(() => { remember("studio.edMode", partView); }, [partView]);
  // a part just made or picked is there to be edited
  const isPart = useStore((s) => { const f = s.studio && findClip(s.studio, s.studioSel); return f && s.studio?.media.find((m) => m.id === f.clip.media)?.recipe ? f.clip.id : null; });
  useEffect(() => { if (isPart) setDock((d) => (d === "sounds" || d === "takes" ? d : "editor")); }, [isPart]);
  const [dockH, setDockH] = useState<number>(() => Number(remembered("studio.dockH", 300)));
  useEffect(() => { remember("studio.density", density); }, [density]);
  useEffect(() => { remember("studio.dockMode", dock); }, [dock]);
  useEffect(() => { remember("studio.dockH", dockH); }, [dockH]);
  const areaRef = useRef<HTMLDivElement>(null);
  const [areaH, setAreaH] = useState(0);
  useLayoutEffect(() => {
    const el = areaRef.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setAreaH(el.clientHeight));
    ro.observe(el);
    setAreaH(el.clientHeight);
    return () => ro.disconnect();
  });
  const clampDock = (v: number) => Math.max(150, Math.min(Math.floor(window.innerHeight * 0.62), Math.round(v)));
  const dragDock = (e: React.PointerEvent) => {
    e.preventDefault();
    const y0 = e.clientY, h0 = dockH;
    const move = (ev: PointerEvent) => setDockH(clampDock(h0 - (ev.clientY - y0)));
    const up = () => { window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", up); };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };
  const [grid, setGrid] = useState<GridKind>("beat");
  const [snapOn, setSnapOn] = useState(true);
  const [pps, setPpsRaw] = useState(48);
  const setPps = useCallback((v: number) => setPpsRaw(Math.min(MAX_PPS, Math.max(MIN_PPS, v))), []);

  // the host holds the session: read it whenever the page opens
  useEffect(() => { void actions.studioLoad(); }, []);

  // when audio first arrives, show all of it
  const hasAudio = (doc?.end ?? 0) > 0;
  useEffect(() => {
    if (!hasAudio || !doc) return;
    setPps(Math.max(MIN_PPS, Math.min(MAX_PPS, (window.innerWidth - HEAD_W - 400) / (Math.max(doc.end / doc.sampleRate, 4) * 1.03 + 2))));
    const t = window.setTimeout(() => {
      const el = document.querySelector<HTMLElement>('[data-testid="timeline"]');
      if (el) setPps(Math.max(MIN_PPS, Math.min(MAX_PPS, ((el.clientWidth - HEAD_W) / (Math.max(doc.end / doc.sampleRate, 4) * 1.03 + 2)) * 0.99)));
    }, 120);
    return () => window.clearTimeout(t);
    // only when the work goes from empty to having audio
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [hasAudio]);

  // keyboard: the editing keys of the timeline, which act on clips and so only while the timeline is in view
  useEffect(() => {
    if (view !== "arrange") return;
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      const f = t?.closest?.("input, select, textarea, [contenteditable]") as HTMLInputElement | null;
      if (f && !(f.tagName === "INPUT" && f.type === "range" && !["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown"].includes(e.key))) return;
      const s = store.get();
      const d = s.studio;
      if (!d) return;
      const k = e.key.toLowerCase();
      const found = findClip(d, s.studioSel);
      const frame = Math.round(s.track?.path === "Timeline" && s.status ? s.status.positionSecs * d.sampleRate : s.studioCursor);
      if ((e.ctrlKey || e.metaKey) && k === "d" && found) { e.preventDefault(); actions.studioRepeat(found.clip.id); return; }
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      if (k === "s") { e.preventDefault(); splitAtPlayhead(); }
      else if ((k === "delete" || k === "backspace") && found) { e.preventDefault(); void actions.studioOp({ op: "delete", clip: found.clip.id }); }
      else if (k === "m" && found) void actions.studioOp({ op: "mute", clip: found.clip.id, mute: !found.clip.mute });
      else if (k === "r" && found) void actions.studioOp({ op: "reverse", clip: found.clip.id });
      else if (k === "x" && found) { const n = nextClip(found.track, found.clip); if (n) crossfadeWithNext(d, found.clip, n); }
      else if (k === "[" && found && frame > found.clip.start && frame < found.clip.start + found.clip.length) void actions.studioOp({ op: "trim", clip: found.clip.id, start: frame, end: found.clip.start + found.clip.length });
      else if (k === "]" && found && frame > found.clip.start && frame < found.clip.start + found.clip.length) void actions.studioOp({ op: "trim", clip: found.clip.id, start: found.clip.start, end: frame });
      else if (k === "=" || k === "+") setPps(pps * 1.25);
      else if (k === "-" || k === "_") setPps(pps / 1.25);
      else if (k === "home") actions.studioSeek(0, d.sampleRate);
      else if (k === "escape") actions.selectClip(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [pps, setPps, view]);

  if (!doc) return <div className="label grid h-full place-items-center">Loading the studio…</div>;
  const found = findClip(doc, sel);
  const part = (found && doc.media.find((m) => m.id === found.clip.media)?.recipe) || null;
  const pickedTrack = doc.tracks.find((t) => t.id === pickedId && t.kind === "audio") ?? null;
  const audio = doc.tracks.filter((t) => t.kind === "audio");
  const fit = () => {
    const view = (document.querySelector<HTMLElement>('[data-testid="timeline"]')?.clientWidth ?? window.innerWidth - 360) - HEAD_W;
    setPps(Math.max(MIN_PPS, Math.min(MAX_PPS, (view / (Math.max(doc.end / doc.sampleRate, 4) * 1.03 + 2)) * 0.99)));
  };

  return (
    <InspectorPage ctl={view !== "arrange" ? { ...ctl, mode: "collapsible", open: false } : ctl} aside={<>{found ? <ClipInspector doc={doc} clip={found.clip} track={found.track} /> : pickedTrack ? <TrackPanel doc={doc} track={pickedTrack} /> : <Summary doc={doc} />}<Markers doc={doc} /></>}>
      <div className="flex min-h-0 min-w-0 flex-col gap-[4px]">
        <div className="flex shrink-0 flex-wrap items-center gap-x-1.5 gap-y-1" role="toolbar" aria-label="Studio tools">
          <Segmented id="studio-view" value={view} onChange={setView} options={[{ value: "arrange", label: "Arrange", hint: "The timeline (F3)" }, { value: "mix", label: "Mix", hint: "The full-size mixer (F3)" }, { value: "routing", label: "Routing", hint: "What goes where: outputs, sends and sidechains (F4)" }, { value: "room", label: "Room", hint: "Put tracks around the listener and move them (F7)" }, { value: "analyse", label: "Analyse", hint: "Spectrum, suggestions, matching and masking (F6)" }]} />
          {view === "arrange" && <>
          <Segmented
            id="tool" value={tool} onChange={setTool}
            options={[{ value: "select", label: "Select", hint: "Select and drag clips, edges and fades" }, { value: "split", label: "Split", hint: "Click a clip to cut it there" }]}
          />
          <button type="button" className="btn btn-sm" aria-pressed={snapOn} onClick={() => setSnapOn(!snapOn)} title="Snap to the grid and to other clips"><MousePointer2 size={11} /> <span className="max-[1799px]:hidden">Snap</span></button>
          <select className="field !h-[22px] w-[76px] text-[11px]" value={grid} onChange={(e) => setGrid(e.target.value as GridKind)} aria-label="Grid size" disabled={!snapOn}>
            {GRIDS.map((g) => <option key={g.id} value={g.id}>{g.label}</option>)}
          </select>
          <div className="flex items-center gap-0.5" role="group" aria-label="Zoom">
            <button type="button" className="btn btn-ghost !h-[22px] !w-[22px] p-0" aria-label="Zoom out" onClick={() => setPps(pps / 1.25)}><Minus size={12} /></button>
            <button type="button" className="btn btn-ghost !h-[22px] !w-[22px] p-0" aria-label="Zoom in" onClick={() => setPps(pps * 1.25)}><Plus size={12} /></button>
            <button type="button" className="btn btn-sm" onClick={fit} disabled={doc.end === 0}>Fit</button>
          </div>
          <Segmented
            id="density" value={density} onChange={setDensity}
            options={[{ value: "compact", label: "S", hint: "Compact tracks" }, { value: "normal", label: "M", hint: "Medium tracks" }, { value: "tall", label: "L", hint: "Tall tracks" }]}
          />
          </>}
          <Readouts doc={doc} />
          <div className="ml-auto flex items-center gap-1">
            <AutoMode />
            <RecordKey />
            <button type="button" className="btn btn-sm" disabled={doc.end === 0} onClick={markAtPlayhead} title="Put a marker at the playhead"><Flag size={11} /> <span className="max-[1799px]:hidden">Marker</span></button>
            {view === "arrange" && <Segmented id="dock" value={dock} onChange={setDock} options={[{ value: "editor", label: "Editor", hint: "The selected clip, zoomed, under the timeline" }, { value: "mixer", label: "Mixer", hint: "The mixer under the timeline" }, { value: "takes", label: "Takes", hint: "The takes of a track: drag across the parts to use" }, { value: "sounds", label: "Sounds", hint: "Find sounds, listen to them and drag them onto a track" }, { value: "none", label: "Hide" }]} />}
            {view === "arrange" && <InspectorToggle ctl={ctl} />}
            <button type="button" className="btn btn-sm" onClick={() => void actions.studioOp({ op: "addTrack" })} aria-label="Add a track" title="Add an empty track"><Plus size={12} /></button>
            <AddPart doc={doc} track={found?.track ?? pickedTrack} />
            <AddBusKey />
            <GroupKey doc={doc} />
            <ScenesKey doc={doc} />
            <button type="button" className="btn btn-signal btn-sm" disabled={!!busy} onClick={() => void actions.studioImport()}><AudioLines size={11} /> Import</button>
            <span className="mx-0.5 h-4 w-px bg-rule" aria-hidden />
            <button type="button" className="btn btn-ghost !h-[22px] !w-[22px] p-0" onClick={() => void actions.studioNew()} aria-label="New project" title="New project"><FilePlus2 size={12} /></button>
            <button type="button" className="btn btn-ghost !h-[22px] !w-[22px] p-0" onClick={() => void actions.openProject()} aria-label="Open project" title="Open a project"><FolderOpen size={12} /></button>
            <button type="button" className="btn btn-ghost !h-[22px] !w-[22px] p-0" onClick={() => void actions.saveProject()} aria-label="Save project" title="Save the project (Ctrl+S)"><Save size={12} /></button>
            <button type="button" className="btn btn-ghost !h-[22px] !w-[22px] p-0" disabled={doc.end === 0} onClick={actions.exportStudioMix} aria-label="Export the mix" title="Export the mix as an audio file"><FileOutput size={12} /></button>
          </div>
        </div>
        {view === "routing" ? (
          <Panel className="min-h-0 flex-1" bodyClass="relative min-h-0 overflow-hidden p-0">{audio.length === 0 ? <EmptyStudio /> : <Routing doc={doc} />}</Panel>
        ) : view === "room" ? (
          <Panel className="min-h-0 flex-1" bodyClass="relative min-h-0 overflow-hidden p-0">{audio.length === 0 ? <EmptyStudio /> : <Room doc={doc} />}</Panel>
        ) : view === "analyse" ? (
          <Panel className="min-h-0 flex-1" bodyClass="relative min-h-0 overflow-hidden p-0">{doc.end === 0 ? <EmptyStudio /> : <Analyse doc={doc} />}</Panel>
        ) : view === "mix" ? (
          <Panel className="min-h-0 flex-1" bodyClass="relative min-h-0 overflow-hidden p-0">{audio.length === 0 ? <EmptyStudio /> : <MixStudio doc={doc} />}</Panel>
        ) : (
        <div ref={areaRef} className="flex min-h-0 flex-1 flex-col">
          <Panel className="min-h-0 flex-1" bodyClass="relative min-h-0 overflow-hidden p-0">
            {audio.length === 0 ? <EmptyStudio /> : <Timeline doc={doc} grid={grid} snapOn={snapOn} tool={tool} pps={pps} setPps={setPps} laneH={LANE[density]} />}
          </Panel>
          {dock !== "none" && audio.length > 0 && (
            <>
              <div
                role="separator" aria-orientation="horizontal" aria-label="Resize the mixer" tabIndex={0} className="mx-split"
                onPointerDown={dragDock}
                onKeyDown={(e) => { if (e.key === "ArrowUp") { e.preventDefault(); setDockH(clampDock(dockH + 20)); } else if (e.key === "ArrowDown") { e.preventDefault(); setDockH(clampDock(dockH - 20)); } }}
              />
              <Panel
                className="shrink-0" style={{ height: areaH ? Math.max(120, Math.min(dockH, areaH - (audio.length * LANE[density] + RULER_H + OTHERS_H + 24))) : dockH }} bodyClass="relative min-h-0 flex-1 overflow-hidden p-0"
                title={dock === "editor" ? (part ? "Part" : "Clip editor") : dock === "takes" ? "Takes" : undefined}
                aside={dock === "editor" ? (
                  <>
                    {(!part || partView === "clip") && <ClipEditorHeader doc={doc} clip={found?.clip ?? null} mode={edMode} onMode={setEdMode} />}
                    {part && <Segmented id="part-view" value={partView} onChange={setPartView} options={[{ value: "pattern", label: "Pattern" }, { value: "sound", label: "Sound" }, { value: "clip", label: "Clip", hint: "Its gain and fades" }]} />}
                  </>
                ) : undefined}
              >
                {dock === "mixer"
                  ? <Mixer doc={doc} selectedTrack={found?.track.id ?? null} compact />
                  : dock === "takes" ? <Takes doc={doc} track={found?.track ?? pickedTrack} grid={grid} snapOn={snapOn} />
                  : dock === "sounds" ? <SoundBrowser doc={doc} track={found?.track ?? pickedTrack} />
                  : part && found && partView !== "clip" ? <PartEditor key={found.clip.id} doc={doc} clip={found.clip} track={found.track} recipe={part} view={partView} />
                  : <ClipEditor clip={found?.clip ?? null} colour={found?.track.colour ?? "#f0b84a"} mode={edMode} />}
              </Panel>
            </>
          )}
        </div>
        )}
      </div>
    </InspectorPage>
  );
}
