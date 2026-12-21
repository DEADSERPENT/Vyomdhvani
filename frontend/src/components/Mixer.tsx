import { Send, X } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Fader, Knob } from "../controls";
import { actions, useStore } from "../lib/store";
import { bridge } from "../services/audioBridge";
import type { StudioDoc, StudioTrack } from "../lib/studio";

/** Meter range, dB: the bottom of the ladder to just above full scale. */
const M_MIN = -60, M_MAX = 6;
const pct = (db: number) => Math.max(0, Math.min(100, ((db - M_MIN) / (M_MAX - M_MIN)) * 100));
const toDb = (lin: number) => (lin > 1e-6 ? 20 * Math.log10(lin) : -120);
type Register = (id: string, el: HTMLElement | null) => void;

/** A channel meter: the ladder is filled by the mixer's poll (it writes the level straight to the element, so nothing re-renders at 25 Hz). */
function Meter({ id, height, register }: { id: string; height: number; register: Register }) {
  return (
    <div className="mx-meter" style={{ height }} ref={(el) => register(id, el)} aria-hidden>
      <i /><b />
    </div>
  );
}

const panText = (p: number) => (Math.abs(p) < 0.005 ? "C" : p < 0 ? `L${Math.round(-p * 100)}` : `R${Math.round(p * 100)}`);

/** A value that follows the control at once and reaches the session once the hand rests, so a drag is one edit in the history. */
function useSettled<T>(value: T, commit: (v: T) => void, delay = 280): [T, (v: T) => void] {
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

/** The sends of one track: a level for each bus, before or after the fader. It opens over the mixer, not inside it, so no strip is ever pushed taller. */
function SendsPopover({ t, buses, anchor, onClose }: { t: StudioTrack; buses: StudioTrack[]; anchor: HTMLElement; onClose: () => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [levels, setLevels] = useState<Record<string, number>>({});
  useEffect(() => {
    const down = (e: PointerEvent) => { if (!ref.current?.contains(e.target as Node) && !anchor.contains(e.target as Node)) onClose(); };
    const key = (e: KeyboardEvent) => { if (e.key === "Escape") onClose(); };
    window.addEventListener("pointerdown", down);
    window.addEventListener("keydown", key);
    return () => { window.removeEventListener("pointerdown", down); window.removeEventListener("keydown", key); };
  }, [anchor, onClose]);
  const r = anchor.getBoundingClientRect();
  const W = 264;
  const left = Math.max(8, Math.min(window.innerWidth - W - 8, r.left + r.width / 2 - W / 2));
  const rowsH = 30 * Math.max(1, buses.length) + 70;
  const above = r.top > rowsH + 16;
  const style: React.CSSProperties = { position: "fixed", left, width: W, ...(above ? { bottom: window.innerHeight - r.top + 6 } : { top: r.bottom + 6 }) };
  return createPortal(
    <div ref={ref} className="sends-pop" style={style} role="dialog" aria-label={`Sends of ${t.name}`}>
      <div className="sends-head">Sends · {t.name}</div>
      {buses.length === 0 ? (
        <div className="px-3 py-2">
          <p className="label m-0 mb-2">There is no bus to send to yet.</p>
          <button type="button" className="btn btn-sm" onClick={() => void actions.studioOp({ op: "addBus" })}>Add a bus</button>
        </div>
      ) : buses.map((b) => {
        const s = t.sends.find((x) => x.target === b.id);
        const shown = levels[b.id] ?? s?.gainDb ?? -6;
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
              onChange={(e) => setLevels((l) => ({ ...l, [b.id]: Number(e.target.value) }))} onPointerUp={commit} onKeyUp={commit}
              onDoubleClick={() => s && void actions.studioOp({ op: "setSend", id: t.id, target: b.id, gainDb: -6 })}
            />
            <span className="num w-[40px] shrink-0 text-right text-[11px] text-bone-dim">{s ? (shown <= -60 ? "−∞" : `${shown > 0 ? "+" : ""}${shown.toFixed(1)}`) : "off"}</span>
            <button type="button" className="tl-ms !w-[28px]" disabled={!s} aria-pressed={s?.preFader ?? false} data-on={s?.preFader ?? false} title="Before the fader" onClick={() => void actions.studioOp({ op: "setSend", id: t.id, target: b.id, preFader: !s?.preFader })}>Pre</button>
          </div>
        );
      })}
    </div>,
    document.body,
  );
}

/** Where a track or bus goes, and what it sends. */
function Routing({ t, buses }: { t: StudioTrack; buses: StudioTrack[] }) {
  const options = buses.filter((b) => b.id !== t.id);
  return (
    <div className="mx-route">
      <select
        className="field mx-out" aria-label={`Output of ${t.name}`} value={t.output ?? ""} title="Where this signal goes"
        onChange={(e) => void actions.studioOp({ op: "setRoute", id: t.id, output: e.target.value || null })}
      >
        <option value="">Master</option>
        {options.map((b) => <option key={b.id} value={b.id}>{b.name}</option>)}
      </select>
    </div>
  );
}

/** The sends key of a track strip, with its popover. */
function SendsKey({ t, buses }: { t: StudioTrack; buses: StudioTrack[] }) {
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

function Strip({ t, index, faderH, selected, register, compact, buses }: { t: StudioTrack; index: number; faderH: number; selected: boolean; register: Register; compact: boolean; buses: StudioTrack[] }) {
  const isBus = t.kind === "bus";
  const [gain, setGain] = useSettled(t.gainDb, (v) => { if (v !== t.gainDb) void actions.studioOp({ op: "setTrack", id: t.id, gainDb: v }); });
  const [pan, setPan] = useSettled(t.pan, (v) => { if (v !== t.pan) void actions.studioOp({ op: "setTrack", id: t.id, pan: v }); });
  return (
    <div className="mx-strip" data-selected={selected} style={{ ["--track" as string]: t.colour ?? "#f0b84a" }}>
      <span className="mx-bar" aria-hidden />
      <div className="mx-name">
        <span className="num text-[9px] text-faint">{isBus ? "BUS" : String(index + 1).padStart(2, "0")}</span>
        <span className="truncate text-[12.5px] text-bone" title={t.name}>{t.name}</span>
        {isBus && <button type="button" className="tl-x !opacity-100" aria-label={`Delete bus ${t.name}`} title="Delete the bus" onClick={() => void actions.studioOp({ op: "removeBus", id: t.id })}><X size={11} /></button>}
      </div>
      <Routing t={t} buses={buses} />
      <div className="mx-pan">
        <Knob
          label="Pan" value={pan} min={-1} max={1} step={0.01} defaultValue={0} bipolar size={compact ? 26 : 42} inline={compact}
          format={panText} hint="Position in the stereo field. Constant power: 3 dB down at the centre." onChange={setPan}
        />
      </div>
      <div className="mx-ms">
        <button type="button" className="tl-ms" aria-pressed={t.mute} data-on={t.mute} title="Mute track" onClick={() => void actions.studioOp({ op: "setTrack", id: t.id, mute: !t.mute })}>M</button>
        {!isBus && <SendsKey t={t} buses={buses} />}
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

function MasterFader({ t, height }: { t: StudioTrack; height: number }) {
  const [gain, setGain] = useSettled(t.gainDb, (v) => { if (v !== t.gainDb) void actions.studioOp({ op: "setTrack", id: t.id, gainDb: v }); });
  return <Fader label="Master" value={gain} onChange={setGain} height={height} />;
}

/** The mixer: one channel strip per audio track, as wide as the window allows and as tall. Each control is the track's real pan or level. */
export function Mixer({ doc, selectedTrack, compact = false }: { doc: StudioDoc; selectedTrack: string | null; compact?: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const [h, setH] = useState(520);
  const els = useRef(new Map<string, HTMLElement>());
  const register: Register = (id, el) => { if (el) els.current.set(id, el); else els.current.delete(id); };
  const playing = useStore((s) => s.status?.state === "playing");
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setH(el.clientHeight));
    ro.observe(el);
    setH(el.clientHeight);
    return () => ro.disconnect();
  }, []);

  // the poll: the engine's peak per track since the last look, with a fast attack, a steady fall and a held peak
  useEffect(() => {
    const st = new Map<string, { lvl: number; pk: number; at: number }>();
    let alive = true;
    let busy = false;
    const tick = async () => {
      if (busy || !alive) return;
      busy = true;
      const lin = playing ? await bridge.studioLevels().catch(() => ({} as Record<string, number>)) : {};
      busy = false;
      const now = performance.now();
      for (const [id, el] of els.current) {
        if (id.endsWith(":txt")) continue;
        const s = st.get(id) ?? { lvl: M_MIN, pk: M_MIN, at: 0 };
        const db = toDb(lin[id] ?? 0);
        s.lvl = db > s.lvl ? db : Math.max(M_MIN, s.lvl - 1.6);
        if (db >= s.pk || now - s.at > 1400) { if (db >= s.pk) { s.pk = db; s.at = now; } else s.pk = Math.max(M_MIN, s.pk - 0.8); }
        st.set(id, s);
        el.style.setProperty("--lvl", `${pct(s.lvl)}%`);
        el.style.setProperty("--pk", `${pct(s.pk)}%`);
        el.dataset.clip = s.pk > 0 ? "true" : "false";
        const txt = els.current.get(`${id}:txt`);
        if (txt) txt.textContent = s.pk <= M_MIN ? "−∞" : `${s.pk > 0 ? "+" : "−"}${Math.abs(s.pk).toFixed(1)}`;
      }
    };
    const timer = window.setInterval(() => void tick(), 40);
    return () => { alive = false; window.clearInterval(timer); };
  }, [playing]);

  const tracks = doc.tracks.filter((t) => t.kind === "audio");
  const buses = doc.tracks.filter((t) => t.kind === "bus");
  const master = doc.tracks.find((t) => t.kind === "master");
  // name, routing, pan, mute/solo, the fader's own readout and label, the peak text and the padding take about 340; the fader gets the rest
  const faderH = compact ? Math.max(36, Math.min(380, h - 236)) : Math.max(110, Math.min(380, h - 372));
  return (
    <div ref={box} className="mx-scroll" data-testid="mixer" data-compact={compact}>
      <div className="mx-row">
        {tracks.map((t, i) => <Strip key={t.id} t={t} index={i} faderH={faderH} selected={t.id === selectedTrack} register={register} compact={compact} buses={buses} />)}
        {buses.map((t, i) => <Strip key={t.id} t={t} index={i} faderH={faderH} selected={false} register={register} compact={compact} buses={buses} />)}
        <div className="mx-strip mx-master" style={{ ["--track" as string]: "#ff5a36" }}>
          <span className="mx-bar" aria-hidden />
          <div className="mx-name"><span className="label-b text-[10px]">Master</span></div>
          <div className="mx-fader">
            {master && <MasterFader t={master} height={faderH} />}
            <Meter id="master" height={faderH} register={register} />
          </div>
          <span className="num mx-peak" ref={(el) => register("master:txt", el)}>−∞</span>
        </div>
      </div>
    </div>
  );
}
