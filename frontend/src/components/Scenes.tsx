// Mixer scenes: the whole mixer kept under a name and brought back in one step.

import { Clapperboard, Pencil, Save, X } from "lucide-react";
import { useCallback, useRef, useState } from "react";
import { actions } from "../lib/store";
import type { StudioDoc, StudioScene } from "../lib/studio";
import { Pop } from "./Groups";

function Row({ x }: { x: StudioScene }) {
  const [naming, setNaming] = useState(false);
  const rename = (v: string) => { setNaming(false); if (v.trim() && v.trim() !== x.name) void actions.studioOp({ op: "sceneRename", id: x.id, name: v.trim() }); };
  return (
    <div className="pre-row" data-on={x.current}>
      {naming ? (
        <input
          autoFocus className="field mx-2 !h-[24px] min-w-0 flex-1 !px-2 text-[12.5px]" defaultValue={x.name} maxLength={64} aria-label={`New name for ${x.name}`}
          onBlur={(e) => rename(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") e.currentTarget.blur(); }}
        />
      ) : (
        <button type="button" className="pre-use" title={x.current ? "The mixer stands this way" : "Bring this scene back"} onClick={() => void actions.studioOp({ op: "sceneRecall", id: x.id })}>
          <b className="truncate">{x.name}</b>{x.current && <span>Now</span>}
        </button>
      )}
      <button type="button" className="tl-x !opacity-100" disabled={x.current} aria-label={`Keep the mixer in ${x.name}`} title="Keep the mixer as it is now in this scene" onClick={() => void actions.studioOp({ op: "sceneSave", id: x.id })}><Save size={11} /></button>
      <button type="button" className="tl-x !opacity-100" aria-label={`Rename ${x.name}`} title="Rename" onClick={() => setNaming(true)}><Pencil size={11} /></button>
      <button type="button" className="tl-x !opacity-100" aria-label={`Delete scene ${x.name}`} title="Delete the scene" onClick={() => void actions.studioOp({ op: "sceneRemove", id: x.id })}><X size={11} /></button>
    </div>
  );
}

export function ScenesKey({ doc }: { doc: StudioDoc }) {
  const [open, setOpen] = useState(false);
  const [name, setName] = useState("");
  const btn = useRef<HTMLButtonElement>(null);
  const close = useCallback(() => setOpen(false), []);
  const scenes = doc.scenes ?? [];
  return (
    <>
      <button ref={btn} type="button" className="btn btn-sm" aria-haspopup="dialog" aria-expanded={open} aria-label="Mixer scenes" title="Mixer scenes: keep the whole mixer and bring it back" disabled={doc.tracks.length < 2} onClick={() => { setName(""); setOpen((v) => !v); }}><Clapperboard size={12} /></button>
      {open && btn.current && (
        <Pop anchor={btn.current} label="Mixer scenes" onClose={close}>
          <div className="sends-head">Mixer scenes</div>
          <div className="grp-list">
            {scenes.length === 0 && <p className="pre-none">A scene holds every fader, pan, mute, strip, send and group.</p>}
            {scenes.map((x) => <Row key={x.id} x={x} />)}
          </div>
          <form className="pre-keep" onSubmit={(e) => { e.preventDefault(); void actions.studioOp({ op: "sceneSave", name: name.trim() || null }); setName(""); }}>
            <input className="field !h-[26px] min-w-0 flex-1 !px-2 text-[12.5px]" value={name} maxLength={64} placeholder="Name" aria-label="Name of the new scene" onChange={(e) => setName(e.target.value)} />
            <button type="submit" className="btn btn-sm">Keep scene</button>
          </form>
        </Pop>
      )}
    </>
  );
}
