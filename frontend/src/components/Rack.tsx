// The effects of a channel: added from a list, in any order, each with its own settings. The one picked shows them.

import { ChevronLeft, ChevronRight, FileAudio, Plus, Trash2 } from "lucide-react";
import { useCallback, useRef, useState } from "react";
import { BypassSwitch } from "../controls";
import { EFFECT_GROUPS, EFFECT_PRESETS, effectOf, layoutOf, MAX_INSERTS, newInsert, presetInUse, showSetting, stepOf, valueOf, withValue, type RackInsert } from "../lib/effects";
import { useStore } from "../lib/store";
import type { StudioTrack } from "../lib/studio";
import { AutoKnob } from "./AutoKnob";
import { Pop } from "./Groups";
import type { Register } from "./meters";

/** What a section listens to: the strip's own signal, or another channel (its sidechain). */
export function KeyPick({ of, value, sources, onPick }: { of: string; value: string | null; sources: StudioTrack[]; onPick: (key: string | null) => void }) {
  return (
    <label className="cs-key" data-on={value !== null} title="Sidechain: the channel this section listens to. It is heard before its fader, so a muted track still works as a key.">
      <span>Key</span>
      <select className="field" aria-label={`${of} key`} value={value ?? ""} onChange={(e) => onPick(e.target.value || null)}>
        <option value="">Own signal</option>
        {sources.map((x) => <option key={x.id} value={x.id}>{x.name}</option>)}
      </select>
    </label>
  );
}

function AddEffect({ full, onAdd }: { full: boolean; onAdd: (kind: string) => void }) {
  const [open, setOpen] = useState(false);
  const [find, setFind] = useState("");
  const btn = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => setOpen(false), []);
  const q = find.trim().toLowerCase();
  const groups = EFFECT_GROUPS.map((g) => ({ ...g, effects: g.effects.filter((e) => !q || `${e.name} ${g.name} ${e.about}`.toLowerCase().includes(q)) })).filter((g) => g.effects.length);
  // Enter takes the closest: a name that begins with what was typed, then one that has it, then a description
  const rank = (name: string) => (name.toLowerCase().startsWith(q) ? 0 : name.toLowerCase().includes(q) ? 1 : 2);
  const best = groups.flatMap((g) => g.effects).sort((a, b) => rank(a.name) - rank(b.name))[0];
  const add = (kind: string) => { onAdd(kind); setOpen(false); btn.current?.focus(); };
  return (
    <>
      <button ref={btn} type="button" className="btn btn-sm" aria-haspopup="dialog" aria-expanded={open} disabled={full} onClick={() => { setFind(""); setOpen((v) => !v); }}><Plus size={12} aria-hidden /> Add effect</button>
      {open && btn.current && (
        <Pop anchor={btn.current} label="Add an effect" onClose={close}>
          <form className="pre-keep fx-find" onSubmit={(e) => { e.preventDefault(); if (best) add(best.id); }}>
            <input className="field !h-[26px] min-w-0 flex-1 !px-2 text-[12.5px]" value={find} placeholder="Find an effect" aria-label="Find an effect" onChange={(e) => setFind(e.target.value)} />
          </form>
          <div className="grp-list">
            {groups.map((g) => (
              <div key={g.name} role="group" aria-label={g.name}>
                <div className="pre-head">{g.name}</div>
                {g.effects.map((e) => <div key={e.id} className="pre-row" data-on={!!q && e === best}><button type="button" className="pre-use" onClick={() => add(e.id)}><b>{e.name}</b><span>{e.about}</span></button></div>)}
              </div>
            ))}
            {groups.length === 0 && <p className="fx-none">Nothing by that name</p>}
          </div>
        </Pop>
      )}
    </>
  );
}

function Settings({ track, x, set }: { track: string; x: RackInsert; set: (x: RackInsert, now?: boolean) => void }) {
  const e = effectOf(x.kind);
  return (
    <div className="fx-set">
      {layoutOf(e, x).map((b, i) => (
        <div key={i} className="fx-block" role={b.name ? "group" : undefined} aria-label={b.name ?? undefined}>
          {b.name && <span className="cs-band-name">{b.name}</span>}
          <div className="cs-knobs">
            {b.items.map(({ s, label }) => {
              const v = valueOf(x, s);
              if (s.choices) return (
                <div key={s.id} className="fx-pick" role="group" aria-label={s.name}>
                  <span className="cs-band-name">{label}</span>
                  <div>{s.choices.map((c, k) => <button key={c} type="button" className="tl-ms cs-cut" aria-pressed={v === k} data-on={v === k} onClick={() => set(withValue(x, s, k), true)}>{c}</button>)}</div>
                </div>
              );
              return <AutoKnob key={s.id} track={track} param={s.moves ? `rack.${x.id}.${s.id}` : null} log={s.log} label={label} value={v} min={s.min} max={s.max} step={stepOf(s)} taper={s.log ? "log" : "linear"} defaultValue={s.default} bipolar={s.min < 0 && s.max > 0 && s.default === 0} size={38} format={(n) => showSetting(s, n)} onChange={(n) => set(withValue(x, s, n))} />;
            })}
          </div>
        </div>
      ))}
    </div>
  );
}

interface Props {
  t: StudioTrack;
  rack: RackInsert[];
  sources: StudioTrack[];
  register: Register;
  onChange: (edit: (now: RackInsert[]) => RackInsert[], now?: boolean) => void;
  /** Ask for a file and give it to an effect. */
  onLoad: (insert: string) => void;
}

export function Rack({ t, rack, sources, register, onChange, onLoad }: Props) {
  const [picked, setPicked] = useState<string | null>(null);
  const held = useRef<string | null>(null);
  const media = useStore((s) => s.studio?.media);
  const missing = useStore((s) => s.studio?.missing);
  const x = rack.find((r) => r.id === picked) ?? rack[0];
  const e = x && effectOf(x.kind);
  const at = x ? rack.indexOf(x) : -1;
  const put = (n: RackInsert, now = false) => onChange((r) => r.map((o) => (o.id === n.id ? n : o)), now);
  const move = (id: string, to: number) => onChange((r) => {
    const from = r.findIndex((o) => o.id === id);
    if (from < 0 || to < 0 || to >= r.length || from === to) return r;
    const next = [...r];
    next.splice(to, 0, ...next.splice(from, 1));
    return next;
  }, true);
  const add = (kind: string) => {
    const n = newInsert(kind, t.kind === "bus" && effectOf(kind).group === "Reverb and delay" ? { mix: 1 } : {});
    onChange((r) => [...r, n], true);
    setPicked(n.id);
  };
  const using = x ? presetInUse(x) : null;
  const file = x?.media ? media?.find((m) => m.id === x.media)?.path.split(/[\\/]/).pop() : undefined;
  const lost = !!x?.media && !!missing?.some((m) => m.media === x.media);

  return (
    <section className="cs-sec fx-rack" aria-label="Effects">
      <header className="cs-head">
        <span className="label-b text-[10.5px]">Effects</span>
        <AddEffect full={rack.length >= MAX_INSERTS} onAdd={add} />
      </header>
      {rack.length > 0 && (
        <ol className="fx-chain" onPointerUp={() => { held.current = null; }} onPointerLeave={() => { held.current = null; }}>
          {rack.map((r, i) => {
            const name = effectOf(r.kind).name;
            return (
              <li key={r.id} className="fx-chip" data-on={r.enabled} data-picked={r === x} onPointerEnter={(ev) => { if (held.current && held.current !== r.id && ev.buttons & 1) move(held.current, i); }}>
                <button type="button" role="switch" aria-checked={r.enabled} aria-label={`${name}, effect ${i + 1}`} title={r.enabled ? "On. Click to switch off; its settings are kept" : "Off. Click to switch on"} className="fx-lamp" onClick={() => put({ ...r, enabled: !r.enabled }, true)}><span className={`led ${r.enabled ? "led-r" : ""}`} /></button>
                <button
                  type="button" className="fx-name" aria-pressed={r === x} title="Show its settings. Drag it, or press Alt and an arrow, to change the order"
                  onPointerDown={() => { held.current = r.id; setPicked(r.id); }} onClick={() => setPicked(r.id)}
                  onKeyDown={(ev) => { const by = ev.key === "ArrowLeft" ? -1 : ev.key === "ArrowRight" ? 1 : 0; if (ev.altKey && by) { ev.preventDefault(); move(r.id, i + by); } }}
                >{name}</button>
                <span className="num cs-gr" ref={(el) => register(`${t.id}:rack.${r.id}`, el)} />
              </li>
            );
          })}
        </ol>
      )}
      {x && e && (
        <div className="fx-body" data-off={!x.enabled} role="group" aria-label={`${e.name} settings`}>
          <div className="fx-bar">
            <b>{e.name}</b>
            <span className="fx-about">{e.about}</span>
            {e.file && <button type="button" className="btn btn-sm" data-lost={lost} title={x.media ? "Load another impulse response" : "Load an impulse response: a recording of how a place or device answers a click"} onClick={() => onLoad(x.id)}><FileAudio size={12} aria-hidden /> <span className="truncate max-w-[220px]">{lost ? `${file ?? "File"} is missing` : file ?? "Load impulse response"}</span></button>}
            {e.keyed && <KeyPick of={e.name} value={x.key ?? null} sources={sources} onPick={(key) => put({ ...x, key: key ?? undefined }, true)} />}
            {EFFECT_PRESETS[e.id] && (
              <select className="field fx-pre" data-on={!!using} aria-label={`${e.name} presets`} title={using ? `Preset: ${using.name}${using.changed ? ", changed since" : ""}` : "Presets"} value={using ? (using.changed ? "changed" : EFFECT_PRESETS[e.id].findIndex((p) => p.name === using.name)) : ""} onChange={(ev) => { const p = EFFECT_PRESETS[e.id][Number(ev.target.value)]; if (p) put({ ...x, preset: p.name, values: { ...p.values, ...(t.kind === "bus" && e.group === "Reverb and delay" ? { mix: 1 } : {}) } }, true); }}>
                <option value="" disabled>Presets</option>
                {using?.changed && <option value="changed" disabled>{using.name} · changed</option>}
                {EFFECT_PRESETS[e.id].map((p, i) => <option key={p.name} value={i}>{p.name}</option>)}
              </select>
            )}
            <button type="button" className="btn btn-sm" disabled={!Object.keys(x.values ?? {}).length} onClick={() => put({ ...x, preset: undefined, values: {} }, true)}>Reset</button>
            <button type="button" className="tl-x !opacity-100" aria-label={`Move ${e.name} earlier`} title="Earlier" disabled={at === 0} onClick={() => move(x.id, at - 1)}><ChevronLeft size={13} /></button>
            <button type="button" className="tl-x !opacity-100" aria-label={`Move ${e.name} later`} title="Later" disabled={at === rack.length - 1} onClick={() => move(x.id, at + 1)}><ChevronRight size={13} /></button>
            <button type="button" className="tl-x !opacity-100" aria-label={`Remove ${e.name}`} title="Remove the effect" onClick={() => { setPicked(rack[at + 1]?.id ?? rack[at - 1]?.id ?? null); onChange((r) => r.filter((o) => o.id !== x.id), true); }}><Trash2 size={12} /></button>
            <BypassSwitch stage={e.name} active={x.enabled} label={x.enabled ? "On" : "Off"} onChange={(enabled) => put({ ...x, enabled }, true)} size="sm" />
          </div>
          <Settings track={t.id} x={x} set={put} />
        </div>
      )}
    </section>
  );
}
