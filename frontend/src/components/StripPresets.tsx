// Channel presets: a whole strip put on a channel, or kept from one, for any session.

import { ChevronDown, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { applyStrip, FACTORY_STRIPS, type StripPreset } from "../lib/stripPresets";
import { notify } from "../lib/store";
import type { StudioStrip } from "../lib/studio";
import { bridge } from "../services/audioBridge";
import { Pop } from "./Groups";

const why = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function StripPresets({ strip, onChange }: { strip: StudioStrip; onChange: (edit: (now: StudioStrip) => StudioStrip) => void }) {
  const [open, setOpen] = useState(false);
  const [mine, setMine] = useState<StripPreset[]>([]);
  const [name, setName] = useState("");
  const [taken, setTaken] = useState(false);
  const btn = useRef<HTMLButtonElement>(null);
  const load = () => bridge.listStripPresets().then(setMine).catch((e) => notify(why(e), "error"));
  useEffect(() => { if (open) { setName(""); setTaken(false); void load(); } }, [open]);
  const close = useCallback(() => setOpen(false), []);
  const use = (p: StripPreset) => { onChange((now) => applyStrip(now, p.strip)); setOpen(false); btn.current?.focus(); };
  const keep = async () => {
    const n = name.trim();
    if (!n) return;
    if (!taken && mine.some((p) => p.name.toLowerCase() === n.toLowerCase())) return setTaken(true);
    try {
      await bridge.saveStripPreset(n, strip, taken);
      setName(""); setTaken(false);
      await load();
      notify(`Kept as "${n}"`);
    } catch (e) { notify(why(e), "error"); }
  };
  const remove = (p: StripPreset) => bridge.deleteStripPreset(p.name).then(load).catch((e) => notify(why(e), "error"));
  return (
    <>
      <button ref={btn} type="button" className="btn btn-sm" aria-haspopup="dialog" aria-expanded={open} onClick={() => setOpen((v) => !v)}>Presets <ChevronDown size={11} aria-hidden /></button>
      {open && btn.current && (
        <Pop anchor={btn.current} label="Channel presets" onClose={close}>
          <div className="sends-head">Channel presets</div>
          <div className="grp-list">
            {mine.length > 0 && <div className="pre-head">Yours</div>}
            {mine.map((p) => (
              <div key={p.name} className="pre-row">
                <button type="button" className="pre-use" onClick={() => use(p)}><b className="truncate">{p.name}</b></button>
                <button type="button" className="tl-x !opacity-100" aria-label={`Delete preset ${p.name}`} title="Delete the preset" onClick={() => void remove(p)}><X size={11} /></button>
              </div>
            ))}
            {FACTORY_STRIPS.map((p, i) => (
              <div key={p.name}>
                {FACTORY_STRIPS[i - 1]?.group !== p.group && <div className="pre-head">{p.group}</div>}
                <div className="pre-row"><button type="button" className="pre-use" onClick={() => use(p)}><b>{p.name}</b><span>{p.hint}</span></button></div>
              </div>
            ))}
          </div>
          <form className="pre-keep" onSubmit={(e) => { e.preventDefault(); void keep(); }}>
            <input className="field !h-[26px] min-w-0 flex-1 !px-2 text-[12.5px]" value={name} maxLength={64} placeholder="Keep this strip as" aria-label="Name of the new preset" onChange={(e) => { setName(e.target.value); setTaken(false); }} />
            <button type="submit" className="btn btn-sm" disabled={!name.trim()}>{taken ? "Replace it" : "Keep"}</button>
          </form>
        </Pop>
      )}
    </>
  );
}
