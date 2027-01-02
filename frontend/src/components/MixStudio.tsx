import { useFxPanel } from "../lib/secondScreen";
import { KeyRound, X } from "lucide-react";
import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { Knob } from "../controls";
import { winOf } from "../hooks/useWin";
import { effectOf } from "../lib/effects";
import { actions, useStore } from "../lib/store";
import { busesFor, cleanStrip, defaultStrip, switchSection, type StudioDoc, type StudioTrack } from "../lib/studio";
import { ChannelStrip } from "./ChannelStrip";
import { GroupTags, VcaChannel, vcasOf } from "./Groups";
import { useMeters, type Register } from "./meters";
import { MasterFader, panText, MuteKey, SendsKey, TrackFader, useControl, useSettled } from "./Mixer";

const colourOf = (t: StudioTrack) => (t.kind === "master" ? "#ff5a36" : t.colour ?? "#f0b84a");
const tagOf = (t: StudioTrack, i: number) => (t.kind === "master" ? "M" : t.kind === "bus" ? `B${i + 1}` : String(i + 1).padStart(2, "0"));

type InsertId = "gate" | "eq" | "comp" | "delay" | "reverb" | "limiter";
const INSERTS: { id: InsertId; name: string; short: string; meter?: "gate" | "gr" }[] = [
  { id: "gate", name: "Gate", short: "G", meter: "gate" },
  { id: "eq", name: "EQ", short: "E" },
  { id: "comp", name: "Comp", short: "C", meter: "gr" },
  { id: "delay", name: "Delay", short: "D" },
  { id: "reverb", name: "Reverb", short: "R" },
  { id: "limiter", name: "Limit", short: "L" },
];
const LONG: Record<InsertId, string> = { gate: "Gate", eq: "EQ", comp: "Compressor", delay: "Delay", reverb: "Reverb", limiter: "Limiter" };

/** The processors of a strip: a switch each, and the name opens the whole strip. */
function Inserts({ t, roomy, register, onOpen }: { t: StudioTrack; roomy: boolean; register: Register; onOpen: () => void }) {
  const strip = t.strip ?? defaultStrip();
  const tracks = useStore((s) => s.studio?.tracks);
  /** The name of the channel a section answers to, when it is not its own. */
  const keyOf = (id: InsertId) => { const k = id === "gate" || id === "comp" ? strip[id].key : null; return k ? tracks?.find((x) => x.id === k)?.name : undefined; };
  const flip = (id: InsertId) => {
    const next = switchSection(strip, id, !strip[id].enabled, t.kind === "bus");
    void actions.studioOp({ op: "setStrip", id: t.id, strip: cleanStrip(next) });
  };
  const rack = strip.rack ?? [], sounding = rack.some((x) => x.enabled);
  const fx = rack.length ? rack.map((x) => effectOf(x.kind).name + (x.enabled ? "" : " (off)")).join(", ") : "No effects yet";
  /** All of the rack off, or all of it on. */
  const flipRack = () => { if (rack.length) void actions.studioOp({ op: "setStrip", id: t.id, strip: cleanStrip({ ...strip, rack: rack.map((x) => ({ ...x, enabled: !sounding })) }) }); else onOpen(); };
  return (
    <div className="ms-ins" data-roomy={roomy}>
      {INSERTS.filter((x) => roomy || (x.id !== "delay" && x.id !== "reverb")).map((x) => (
        <div key={x.id} className="ms-in">
          <button type="button" className="tl-ms" aria-pressed={strip[x.id].enabled} data-on={strip[x.id].enabled} aria-label={`${LONG[x.id]} of ${t.name}`} title={`${LONG[x.id]} on or off${keyOf(x.id) ? `, keyed by ${keyOf(x.id)}` : ""}`} onClick={() => flip(x.id)}>{x.short}{keyOf(x.id) && <KeyRound size={9} className="ms-keyed" aria-hidden />}</button>
          {roomy && <button type="button" className="ms-in-name" data-on={strip[x.id].enabled} title={keyOf(x.id) ? `Keyed by ${keyOf(x.id)}. Open the channel strip` : "Open the channel strip"} onClick={onOpen}>{x.name}<span className="sr-only"> of {t.name}{keyOf(x.id) ? `, keyed by ${keyOf(x.id)}` : ""}: open the channel strip</span><span className="num" ref={(el) => { if (x.meter) register(`ins|${t.id}:${x.meter}`, el); }} /></button>}
        </div>
      ))}
      {roomy && (
        <div className="ms-in">
          <button type="button" className="tl-ms" aria-pressed={sounding} data-on={sounding} aria-label={`Effects of ${t.name}`} title={rack.length ? `Effects on or off: ${fx}` : "Add effects"} onClick={flipRack}>F</button>
          <button type="button" className="ms-in-name" data-on={sounding} title={`${fx}. Open the channel strip`} onClick={onOpen}>Effects<span className="sr-only"> of {t.name}: open the channel strip</span><span className="num">{rack.length || ""}</span></button>
        </div>
      )}
      {!roomy && <button type="button" className="tl-ms" data-on={strip.delay.enabled || strip.reverb.enabled || sounding} aria-haspopup="dialog" aria-label={`Channel strip of ${t.name}`} title="Open the channel strip" onClick={onOpen}>···</button>}
    </div>
  );
}

const SEND_MIN = -60;
/** One send as a bar to drag: at the bottom it is off. */
function SendBar({ t, bus }: { t: StudioTrack; bus: StudioTrack }) {
  const s = t.sends.find((x) => x.target === bus.id);
  const [level, setLevel] = useControl(t, `send.${bus.id}`, s ? Math.max(SEND_MIN, s.gainDb) : SEND_MIN, (v) => {
    if (v <= SEND_MIN) { if (s) void actions.studioOp({ op: "removeSend", id: t.id, target: bus.id }); }
    else if (v !== s?.gainDb) void actions.studioOp({ op: "setSend", id: t.id, target: bus.id, gainDb: v });
  });
  const text = level <= SEND_MIN ? "off" : `${level > 0 ? "+" : level < 0 ? "−" : ""}${Math.abs(level).toFixed(1)}`;
  return (
    <label className="ms-send" data-on={level > SEND_MIN} title={`Send to ${bus.name}${s?.preFader ? ", before the fader" : ""}`}>
      <input
        type="range" min={SEND_MIN} max={6} step={0.5} value={level} aria-label={`Send ${t.name} to ${bus.name}`} aria-valuetext={text === "off" ? "off" : `${text} dB`}
        style={{ ["--fill" as string]: `${((level - SEND_MIN) / (6 - SEND_MIN)) * 100}%` }} onChange={(e) => setLevel(Number(e.target.value))}
      />
      <span className="truncate">{bus.name}</span><span className="num">{text}</span>
    </label>
  );
}

function PanCell({ t, roomy }: { t: StudioTrack; roomy: boolean }) {
  const [pan, setPan] = useControl(t, "pan", t.pan, (v) => void actions.studioOp({ op: "setTrack", id: t.id, pan: v }));
  return <Knob label="Pan" value={pan} min={-1} max={1} step={0.01} defaultValue={0} bipolar size={roomy ? 38 : 26} inline={!roomy} format={panText} hint="Position in the stereo field. Constant power, unity at the centre." onChange={setPan} />;
}

function NameCell({ doc, t, index }: { doc: StudioDoc; t: StudioTrack; index: number }) {
  const [editing, setEditing] = useState(false);
  const [colour, setColour] = useSettled(colourOf(t), (c) => { if (c !== t.colour) void actions.studioOp({ op: "colour", id: t.id, colour: c }); }, 400);
  const master = t.kind === "master";
  return (
    <div className="ms-cell ms-name">
      <span className="ms-bar" style={{ background: colour }}>
        {!master && <input type="color" value={colour} aria-label={`Colour of ${t.name}`} title="Choose a colour" onChange={(e) => setColour(e.target.value)} />}
      </span>
      <span className="flex items-center justify-between">
        <span className="num text-[9.5px] text-mute">{tagOf(t, index)}</span>
        <GroupTags doc={doc} t={t} />
        {t.kind === "bus" && <button type="button" className="tl-x !opacity-100" aria-label={`Delete bus ${t.name}`} title="Delete the bus" onClick={() => void actions.studioOp({ op: "removeBus", id: t.id })}><X size={11} /></button>}
      </span>
      {editing ? (
        <input
          className="field !h-[20px] w-full !px-1 text-[12px]" defaultValue={t.name} autoFocus aria-label={`Name of ${t.name}`}
          onBlur={(e) => { setEditing(false); const v = e.target.value.trim(); if (v && v !== t.name) void actions.studioOp({ op: "setTrack", id: t.id, name: v }); }}
          onKeyDown={(e) => { const el = e.target as HTMLInputElement; if (e.key === "Enter") el.blur(); if (e.key === "Escape") { el.value = t.name; el.blur(); } }}
        />
      ) : master ? <span className="ms-title">Master</span> : (
        <button type="button" className="ms-title" title={`${t.name} (double-click to rename)`} onClick={() => { actions.selectClip(null); actions.selectTrack(t.id); }} onDoubleClick={() => setEditing(true)}>{t.name}</button>
      )}
    </div>
  );
}

/** The two sides of a channel as ladders on one scale. */
function Sides({ id, place, register, height }: { id: string; place: string; register: Register; height?: number }) {
  return (
    <div className="ms-sides" style={{ height }} aria-hidden>
      {["l", "r"].map((k) => <div key={k} className="mx-meter" ref={(el) => register(`${place}|${id}:${k}`, el)}><i /><b /></div>)}
    </div>
  );
}

interface ChannelProps { doc: StudioDoc; t: StudioTrack; index: number; roomy: boolean; faderH: number; register: Register; clear: (id?: string) => void; onOpen: (id: string) => void; levelRef?: React.Ref<HTMLDivElement> }

function Channel({ doc, t, index, roomy, faderH, register, clear, onOpen, levelRef }: ChannelProps) {
  const selected = useStore((s) => s.studioTrack === t.id);
  const armed = useStore((s) => !!s.armed[t.id]);
  const recording = useStore((s) => !!s.recording);
  const master = t.kind === "master", audio = t.kind === "audio";
  // only the buses that do not already feed this channel: anything else would be a loop
  const open = master ? [] : busesFor(doc, t.id);
  const set = (patch: { solo?: boolean }) => void actions.studioOp({ op: "setTrack", id: t.id, ...patch });
  return (
    <section className="ms-ch" data-channel={t.id} data-kind={t.kind} data-selected={selected && !master} data-muted={t.mute} aria-label={t.name}>
      <NameCell doc={doc} t={t} index={index} />
      <div className="ms-cell">
        {master ? <span className="ms-none">Speakers</span> : (
          <select className="field mx-out w-full" aria-label={`Output of ${t.name}`} title="Where this signal goes" value={t.output ?? ""} onChange={(e) => void actions.studioOp({ op: "setRoute", id: t.id, output: e.target.value || null })}>
            <option value="">Master</option>
            {open.map((b) => <option key={b.id} value={b.id}>{b.name}</option>)}
          </select>
        )}
      </div>
      <div className="ms-cell"><Inserts t={t} roomy={roomy} register={register} onOpen={() => onOpen(t.id)} /></div>
      <div className="ms-cell ms-sends">
        {!audio && open.length === 0 ? <span className="ms-none">no sends</span> : roomy && open.length > 0 ? open.map((b) => <SendBar key={b.id} t={t} bus={b} />) : <SendsKey t={t} buses={open} />}
      </div>
      <div className="ms-cell ms-centre">{master ? <span className="ms-none">stereo</span> : t.place ? <span className="ms-none" title="It is heard from its place in the room (F7)">in the room</span> : <PanCell t={t} roomy={roomy} />}</div>
      <div className="ms-cell ms-centre ms-keys">
        <MuteKey t={t} />
        {audio && <button type="button" className="tl-ms" aria-pressed={t.solo} data-on={t.solo} data-tone="solo" aria-label={`Solo ${t.name}`} title="Solo" onClick={() => set({ solo: !t.solo })}>S</button>}
        {audio && <button type="button" className="tl-ms" aria-pressed={armed} data-on={armed} disabled={recording} aria-label={`Arm ${t.name} for recording`} title={armed ? "Armed: this track records" : "Arm for recording"} onClick={() => actions.toggleArm(t.id)}>R</button>}
      </div>
      <div className="ms-level" ref={levelRef}>
        <div className="ms-fader">
          {master ? <MasterFader t={t} height={faderH} /> : <TrackFader t={t} height={faderH} />}
          <Sides id={t.id} place="ch" register={register} height={faderH} />
        </div>
        <button type="button" className="ms-max num" title="Highest peak. Click to clear" onClick={() => clear(t.id)}><span className="sr-only">Clear the highest peak of {t.name}: </span><span ref={(el) => register(`ch|${t.id}:max`, el)}>−∞</span></button>
      </div>
    </section>
  );
}

/** Every channel's level at a glance, whatever the strips below are scrolled to. A click brings the channel into view. */
function Bridge({ tracks, buses, master, register, clear, onPick }: { tracks: StudioTrack[]; buses: StudioTrack[]; master?: StudioTrack; register: Register; clear: () => void; onPick: (id: string) => void }) {
  const cell = (t: StudioTrack, i: number) => (
    <button key={t.id} type="button" className="ms-bcell" data-kind={t.kind} style={{ ["--track" as string]: colourOf(t) }} title={t.name} aria-label={`Go to ${tagOf(t, i)} ${t.name}`} onClick={() => onPick(t.id)}>
      <span className="ms-lamp" ref={(el) => register(`lamp|${t.id}:over`, el)} aria-hidden />
      <Sides id={t.id} place="br" register={register} />
      <span className="ms-btag num">{tagOf(t, i)}</span>
    </button>
  );
  return (
    <div className="ms-bridge" role="group" aria-label="Meter bridge">
      <div className="ms-bscale num" aria-hidden>{[0, -12, -24, -48].map((d) => <span key={d} style={{ bottom: `${((d + 60) / 66) * 100}%` }}>{d === 0 ? "0" : `−${-d}`}</span>)}</div>
      <div className="ms-bcells">
        {tracks.map(cell)}
        {buses.length > 0 && <span className="ms-bgap" aria-hidden />}
        {buses.map(cell)}
      </div>
      {master && cell(master, 0)}
      <button type="button" className="btn btn-sm ms-bclear" title="Clear every held peak and lamp" onClick={clear}>Clear peaks</button>
    </div>
  );
}

const ROWS = ["Track", "Output", "Inserts", "Sends", "Pan", "Mute · Solo", "Level"];

/** The mixer as a workspace of its own: the meter bridge over full channel strips, tracks first, then buses, with the master always in sight. */
export function MixStudio({ doc }: { doc: StudioDoc }) {
  const { register, clear } = useMeters();
  const [open, setOpen] = useFxPanel();
  const close = useCallback(() => setOpen(null), [setOpen]);
  const box = useRef<HTMLDivElement>(null);
  const level = useRef<HTMLDivElement>(null);
  const strips = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ h: 800, w: 1600, level: 300 });
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const read = () => setSize({ h: el.clientHeight, w: el.clientWidth, level: level.current?.clientHeight ?? 300 });
    const ro = new (winOf(el).ResizeObserver)(read);
    ro.observe(el);
    if (level.current) ro.observe(level.current);
    read();
    return () => ro.disconnect();
  }, []);
  const roomy = size.h >= 740;
  // the fader's frame, its read-out and the peak below it take 62, and the strips' scroll bar 12
  const faderH = Math.max(84, Math.min(560, size.level - 74));

  const tracks = doc.tracks.filter((t) => t.kind === "audio");
  const buses = doc.tracks.filter((t) => t.kind === "bus");
  const master = doc.tracks.find((t) => t.kind === "master");
  const shown = doc.tracks.find((t) => t.id === open);
  const pick = (id: string) => {
    if (id !== master?.id) { actions.selectClip(null); actions.selectTrack(id); }
    // only the strips move: scrollIntoView would push the whole view aside
    const lane = strips.current, el = lane?.querySelector(`[data-channel="${CSS.escape(id)}"]`);
    if (lane && el) { const a = lane.getBoundingClientRect(), b = el.getBoundingClientRect(); lane.scrollLeft += b.left + b.width / 2 - (a.left + a.width / 2); }
  };
  const vcas = vcasOf(doc);
  const shared = { doc, roomy, faderH, register, clear, onOpen: setOpen };
  return (
    <div ref={box} className="ms" data-roomy={roomy} data-testid="mix-studio">
      <Bridge tracks={tracks} buses={buses} master={master} register={register} clear={() => clear()} onPick={pick} />
      <div className="ms-body">
        {size.w >= 1100 && <div className="ms-rows" aria-hidden>{ROWS.map((r) => <span key={r}>{r}</span>)}</div>}
        <div ref={strips} className="ms-scroll">
          {tracks.map((t, i) => <Channel key={t.id} t={t} index={i} {...shared} />)}
          {buses.length > 0 && <span className="ms-gap" aria-hidden />}
          {buses.map((t, i) => <Channel key={t.id} t={t} index={i} {...shared} />)}
          {vcas.length > 0 && <span className="ms-gap" aria-hidden />}
          {vcas.map((g, i) => <VcaChannel key={g.id} doc={doc} g={g} index={i} faderH={faderH} />)}
        </div>
        {master && <Channel t={master} index={0} {...shared} levelRef={level} />}
      </div>
      {shown && <ChannelStrip key={shown.id} t={shown} register={register} onClose={close} />}
    </div>
  );
}
