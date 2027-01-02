import { useFxPanel } from "../lib/secondScreen";
import { Send, Waypoints, X } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useWin, winOf } from "../hooks/useWin";
import { createPortal } from "react-dom";
import { Fader, Knob } from "../controls";
import { steer, useAuto, useHasLane, useSendLevels } from "../lib/ride";
import { actions, useStore } from "../lib/store";
import { BUS_KINDS, busesFor, type StudioDoc, type StudioTrack } from "../lib/studio";
import { ChannelStrip, stripInUse } from "./ChannelStrip";
import { GroupTags, VcaStrip, vcasOf } from "./Groups";
import { useMeters, type Register } from "./meters";

/** A channel meter: the ladder is filled by the mixer's poll (it writes the level straight to the element, so nothing re-renders at 25 Hz). */
function Meter({ id, height, register }: { id: string; height: number; register: Register }) {
  return (
    <div className="mx-meter" style={{ height }} ref={(el) => register(id, el)} aria-hidden>
      <i /><b />
    </div>
  );
}

export const panText = (p: number) => (Math.abs(p) < 0.005 ? "C" : p < 0 ? `L${Math.round(-p * 100)}` : `R${Math.round(p * 100)}`);

/** A value that follows the control at once and reaches the session once the hand rests, so a drag is one edit in the history. */
export function useSettled<T>(value: T, commit: (v: T) => void, delay = 280): [T, (v: T) => void] {
  const [local, setLocal] = useState<T | null>(null);
  const timer = useRef(0);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  const set = (v: T) => {
    setLocal(v);
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => { commit(v); setLocal(null); }, delay);
  };
  return [local ?? value, set];
}

/** A control that automation may move: what it shows, and what a move of the hand does. `commit` gets the value when no lane is involved. */
export function useControl(t: StudioTrack, param: string, value: number, commit: (v: number) => void): [number, (v: number) => void] {
  const lane = useHasLane(t.id, param), auto = useAuto(t.id, param, value), held = useStore((s) => s.rides[`${t.id}|${param}`] !== undefined);
  const [local, set] = useSettled(value, (v) => { if (v !== value) commit(v); });
  return [lane || held ? auto : local, (v) => { if (!steer(t.id, param, v)) set(v); }];
}

/** The mute key, which its lane moves too. */
export function MuteKey({ t }: { t: StudioTrack }) {
  const [on, set] = [useAuto(t.id, "mute", t.mute ? 1 : 0) >= 0.5, () => { if (!steer(t.id, "mute", on ? 0 : 1)) void actions.studioOp({ op: "setTrack", id: t.id, mute: !t.mute }); }];
  return <button type="button" className="tl-ms" aria-pressed={on} data-on={on} aria-label={`Mute ${t.name}`} title="Mute track" onClick={set}>M</button>;
}

/** The sends of one track: a level for each bus, before or after the fader. It opens over the mixer, not inside it, so no strip is ever pushed taller. */
function SendsPopover({ t, buses, anchor, onClose }: { t: StudioTrack; buses: StudioTrack[]; anchor: HTMLElement; onClose: () => void }) {
  const win = useWin();
  const ref = useRef<HTMLDivElement>(null);
  const [levels, setLevels] = useState<Record<string, number>>({});
  const auto = useSendLevels(t.id);
  useEffect(() => {
    const down = (e: PointerEvent) => { if (!ref.current?.contains(e.target as Node) && !anchor.contains(e.target as Node)) onClose(); };
    const key = (e: KeyboardEvent) => { if (e.key === "Escape") onClose(); };
    win.addEventListener("pointerdown", down);
    win.addEventListener("keydown", key);
    return () => { win.removeEventListener("pointerdown", down); win.removeEventListener("keydown", key); };
  }, [anchor, onClose, win]);
  const r = anchor.getBoundingClientRect();
  const W = 264;
  const left = Math.max(8, Math.min(win.innerWidth - W - 8, r.left + r.width / 2 - W / 2));
  const rowsH = 30 * Math.max(1, buses.length) + 70;
  const above = r.top > rowsH + 16;
  const style: React.CSSProperties = { position: "fixed", left, width: W, ...(above ? { bottom: win.innerHeight - r.top + 6 } : { top: r.bottom + 6 }) };
  return createPortal(
    <div ref={ref} className="sends-pop" style={style} role="dialog" aria-label={`Sends of ${t.name}`}>
      <div className="sends-head">Sends · {t.name}</div>
      {buses.length === 0 ? (
        <div className="px-3 py-2">
          <p className="label m-0 mb-2">There is no bus to send to yet.</p>
          <div className="flex flex-wrap gap-1.5">{BUS_KINDS.map((k) => <button key={k.name} type="button" className="btn btn-sm" title={k.hint} onClick={() => void actions.studioOp({ op: "addBus", fx: k.fx })}>{k.name}</button>)}</div>
        </div>
      ) : buses.map((b) => {
        const s = t.sends.find((x) => x.target === b.id);
        const shown = levels[b.id] ?? auto[b.id] ?? s?.gainDb ?? -6;
        const commit = () => { const v = levels[b.id]; if (s && v !== undefined && v !== s.gainDb) void actions.studioOp({ op: "setSend", id: t.id, target: b.id, gainDb: v }); setLevels((l) => { const n = { ...l }; delete n[b.id]; return n; }); };
        return (
          <div key={b.id} className="sends-row">
            <button
              type="button" role="checkbox" aria-checked={!!s} aria-label={`Send ${t.name} to ${b.name}`} className="check !h-[22px] !w-[22px]" data-on={!!s}
              onClick={() => void actions.studioOp(s ? { op: "removeSend", id: t.id, target: b.id } : { op: "setSend", id: t.id, target: b.id })}
            >{s ? "✓" : ""}</button>
            <span className="min-w-0 flex-1 truncate text-[12.5px] text-bone" title={b.name}>{b.name}</span>
            <input
              type="range" min={-60} max={6} step={0.5} disabled={!s} value={Math.max(-60, shown)} aria-label={`Send level to ${b.name}`} className="!w-[78px]"
              style={{ ["--fill" as string]: `${((Math.max(-60, shown) + 60) / 66) * 100}%` }}
              onChange={(e) => { const v = Number(e.target.value); if (!steer(t.id, `send.${b.id}`, v)) setLevels((l) => ({ ...l, [b.id]: v })); }} onPointerUp={commit} onKeyUp={commit}
              onDoubleClick={() => s && void actions.studioOp({ op: "setSend", id: t.id, target: b.id, gainDb: -6 })}
            />
            <span className="num w-[40px] shrink-0 text-right text-[11px] text-bone-dim">{s ? (shown <= -60 ? "−∞" : `${shown > 0 ? "+" : ""}${shown.toFixed(1)}`) : "off"}</span>
            <button type="button" className="tl-ms !w-[28px]" disabled={!s} aria-pressed={s?.preFader ?? false} data-on={s?.preFader ?? false} title="Before the fader" onClick={() => void actions.studioOp({ op: "setSend", id: t.id, target: b.id, preFader: !s?.preFader })}>Pre</button>
          </div>
        );
      })}
    </div>,
    win.document.body,
  );
}

/** Where a track or bus goes, and what it sends. */
function Routing({ t, options, onStrip }: { t: StudioTrack; options: StudioTrack[]; onStrip: () => void }) {
  return (
    <div className="mx-route">
      <select
        className="field mx-out" aria-label={`Output of ${t.name}`} value={t.output ?? ""} title="Where this signal goes"
        onChange={(e) => void actions.studioOp({ op: "setRoute", id: t.id, output: e.target.value || null })}
      >
        <option value="">Master</option>
        {options.map((b) => <option key={b.id} value={b.id}>{b.name}</option>)}
      </select>
      <StripKey t={t} onOpen={onStrip} />
    </div>
  );
}

/** Opens the channel strip; lit while the strip is doing something. */
function StripKey({ t, onOpen }: { t: StudioTrack; onOpen: () => void }) {
  return <button type="button" className="tl-ms mx-fx" data-on={stripInUse(t)} aria-haspopup="dialog" aria-label={`Channel strip of ${t.name}`} title="Channel strip: input, gate, EQ, compressor, delay, reverb, limiter" onClick={onOpen}>FX</button>;
}

/** Add a bus: an empty one, or one with an effect ready to be sent to. */
export function AddBusKey() {
  const [open, setOpen] = useState(false);
  const win = useWin();
  const box = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (!open) return;
    box.current?.querySelector<HTMLButtonElement>("[role=menuitem]")?.focus();
    const down = (e: PointerEvent) => { if (!box.current?.contains(e.target as Node)) setOpen(false); };
    win.addEventListener("pointerdown", down);
    return () => win.removeEventListener("pointerdown", down);
  }, [open]);
  const shut = () => { setOpen(false); box.current?.querySelector("button")?.focus(); };
  const key = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") { e.stopPropagation(); shut(); return; }
    const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (!step) return;
    e.preventDefault();
    const all = [...e.currentTarget.querySelectorAll<HTMLButtonElement>("[role=menuitem]")];
    all[(all.indexOf(win.document.activeElement as HTMLButtonElement) + step + all.length) % all.length]?.focus();
  };
  return (
    <span ref={box} className="relative">
      <button type="button" className="btn btn-sm" aria-haspopup="menu" aria-expanded={open} aria-label="Add a bus" title="Add a bus or an effect return" onClick={() => setOpen((v) => !v)}><Waypoints size={12} /> <span className="max-[1799px]:hidden">Bus</span></button>
      {open && (
        <div className="bus-menu" role="menu" aria-label="Add a bus" onKeyDown={key}>
          {BUS_KINDS.map((k) => (
            <button key={k.name} type="button" role="menuitem" onClick={() => { shut(); void actions.studioOp({ op: "addBus", fx: k.fx }); }}><b>{k.name}</b><span>{k.hint}</span></button>
          ))}
        </div>
      )}
    </span>
  );
}

/** The sends key of a track strip, with its popover. */
export function SendsKey({ t, buses }: { t: StudioTrack; buses: StudioTrack[] }) {
  const [open, setOpen] = useState(false);
  const btn = useRef<HTMLButtonElement>(null);
  return (
    <>
      <button ref={btn} type="button" className="tl-ms" aria-expanded={open} data-on={t.sends.length > 0} aria-label={`Sends of ${t.name}`} title={t.sends.length ? `${t.sends.length} send${t.sends.length === 1 ? "" : "s"}` : "Sends"} onClick={() => setOpen((v) => !v)}>
        <Send size={10} />
      </button>
      {open && btn.current && <SendsPopover t={t} buses={buses} anchor={btn.current} onClose={() => setOpen(false)} />}
    </>
  );
}

function Strip({ doc, t, index, faderH, selected, register, compact, onStrip }: { doc: StudioDoc; t: StudioTrack; index: number; faderH: number; selected: boolean; register: Register; compact: boolean; onStrip: () => void }) {
  const isBus = t.kind === "bus";
  // only the buses that do not already feed this channel: anything else would be a loop
  const open = busesFor(doc, t.id);
  const [gain, setGain] = useControl(t, "gain", t.gainDb, (v) => void actions.studioOp({ op: "setTrack", id: t.id, gainDb: v }));
  const [pan, setPan] = useControl(t, "pan", t.pan, (v) => void actions.studioOp({ op: "setTrack", id: t.id, pan: v }));
  return (
    <div className="mx-strip" data-selected={selected} style={{ ["--track" as string]: t.colour ?? "#f0b84a" }}>
      <span className="mx-bar" aria-hidden />
      <div className="mx-name">
        <span className="num text-[9px] text-faint">{isBus ? "BUS" : String(index + 1).padStart(2, "0")}</span>
        <span className="mx-title" title={t.name}>{t.name}</span>
        <GroupTags doc={doc} t={t} />
        {isBus && <button type="button" className="tl-x !opacity-100" aria-label={`Delete bus ${t.name}`} title="Delete the bus" onClick={() => void actions.studioOp({ op: "removeBus", id: t.id })}><X size={11} /></button>}
      </div>
      <Routing t={t} options={open} onStrip={onStrip} />
      <div className="mx-pan">
        {t.place ? <span className="ms-none" title="It is heard from its place in the room (F7)">in the room</span> : <Knob
          label="Pan" value={pan} min={-1} max={1} step={0.01} defaultValue={0} bipolar size={compact ? 26 : 42} inline={compact}
          format={panText} hint="Position in the stereo field. Constant power: 3 dB down at the centre." onChange={setPan}
        />}
      </div>
      <div className="mx-ms">
        <MuteKey t={t} />
        {(!isBus || open.length > 0) && <SendsKey t={t} buses={open} />}
        {!isBus && <button type="button" className="tl-ms" aria-pressed={t.solo} data-on={t.solo} data-tone="solo" title="Solo track" onClick={() => void actions.studioOp({ op: "setTrack", id: t.id, solo: !t.solo })}>S</button>}
      </div>
      <div className="mx-fader">
        <Fader label={isBus ? t.name : `Track ${index + 1}`} value={gain} onChange={setGain} height={faderH} />
        <Meter id={t.id} height={faderH} register={register} />
      </div>
      <span className="num mx-peak" ref={(el) => register(`${t.id}:txt`, el)}>−∞</span>
    </div>
  );
}

export function TrackFader({ t, height }: { t: StudioTrack; height: number }) {
  const [gain, setGain] = useControl(t, "gain", t.gainDb, (v) => void actions.studioOp({ op: "setTrack", id: t.id, gainDb: v }));
  return <Fader label={t.name} value={gain} onChange={setGain} height={height} />;
}

export function MasterFader({ t, height }: { t: StudioTrack; height: number }) {
  const [gain, setGain] = useControl(t, "gain", t.gainDb, (v) => void actions.studioOp({ op: "setTrack", id: t.id, gainDb: v }));
  return <Fader label="Master" value={gain} onChange={setGain} height={height} />;
}

/** The mixer: one channel strip per audio track, as wide as the window allows and as tall. Each control is the track's real pan or level. */
export function Mixer({ doc, selectedTrack, compact = false }: { doc: StudioDoc; selectedTrack: string | null; compact?: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const [h, setH] = useState(520);
  const [open, setOpen] = useFxPanel();
  const close = useCallback(() => setOpen(null), [setOpen]);
  const { register } = useMeters();
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new (winOf(el).ResizeObserver)(() => setH(el.clientHeight));
    ro.observe(el);
    setH(el.clientHeight);
    return () => ro.disconnect();
  }, []);

  const tracks = doc.tracks.filter((t) => t.kind === "audio");
  const buses = doc.tracks.filter((t) => t.kind === "bus");
  const master = doc.tracks.find((t) => t.kind === "master");
  const shown = doc.tracks.find((t) => t.id === open);
  // name, routing, pan, mute/solo, the fader's own readout and label, the peak text and the padding take about 340; the fader gets the rest
  const faderH = compact ? Math.max(30, Math.min(380, h - 194)) : Math.max(110, Math.min(380, h - 372));
  return (
    <div ref={box} className="mx-scroll" data-testid="mixer" data-compact={compact}>
      <div className="mx-row">
        {tracks.map((t, i) => <Strip key={t.id} doc={doc} t={t} index={i} faderH={faderH} selected={t.id === selectedTrack} register={register} compact={compact} onStrip={() => setOpen(t.id)} />)}
        {buses.map((t, i) => <Strip key={t.id} doc={doc} t={t} index={i} faderH={faderH} selected={false} register={register} compact={compact} onStrip={() => setOpen(t.id)} />)}
        {vcasOf(doc).map((g, i) => <VcaStrip key={g.id} doc={doc} g={g} index={i} faderH={faderH} />)}
        <div className="mx-strip mx-master" style={{ ["--track" as string]: "#ff5a36" }}>
          <span className="mx-bar" aria-hidden />
          <div className="mx-name"><span className="mx-title">Master</span></div>
          {master && <StripKey t={master} onOpen={() => setOpen(master.id)} />}
          <div className="mx-fader">
            {master && <MasterFader t={master} height={faderH} />}
            <Meter id="master" height={faderH} register={register} />
          </div>
          <span className="num mx-peak" ref={(el) => register("master:txt", el)}>−∞</span>
        </div>
      </div>
      {shown && <ChannelStrip key={shown.id} t={shown} register={register} onClose={close} />}
    </div>
  );
}
