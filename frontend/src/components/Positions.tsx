// Kept positions of the room: places to listen from, and ways the whole room can stand. A click goes there, at once or over time.

import { Boxes, Headphones, Pencil, Save, X } from "lucide-react";
import { useState } from "react";
import { playheadOf } from "../lib/ride";
import type { Standing } from "../lib/space";
import { actions, store } from "../lib/store";
import type { StudioDoc } from "../lib/studio";

const now = () => playheadOf(store.get());
const TIMES = [0, 0.5, 1, 2, 4, 8, 16];

function Row({ x, glide }: { x: Standing; glide: number }) {
  const [naming, setNaming] = useState(false);
  const all = !!x.places && Object.keys(x.places).length > 0, Icon = all ? Boxes : Headphones;
  const rename = (v: string) => { setNaming(false); if (v.trim() && v.trim() !== x.name) void actions.studioOp({ op: "standingRename", id: x.id, name: v.trim() }); };
  return (
    <div className="pre-row">
      {naming ? (
        <input
          autoFocus className="field mx-2 !h-[24px] min-w-0 flex-1 !px-2 text-[12.5px]" defaultValue={x.name} maxLength={64} aria-label={`New name for ${x.name}`}
          onBlur={(e) => rename(e.target.value)} onKeyDown={(e) => { if (e.key === "Enter") e.currentTarget.blur(); }}
        />
      ) : (
        <button type="button" className="pre-use rm-go" title={`${all ? "Everything goes to where it was" : "Listen from here"}${glide ? ", from the playhead on" : ""}`} onClick={() => void actions.studioOp({ op: "standingGo", id: x.id, frame: now(), glide })}>
          <Icon size={12} aria-hidden /><b className="truncate">{x.name}</b>
        </button>
      )}
      <button type="button" className="tl-x !opacity-100" aria-label={`Keep what is now in ${x.name}`} title="Keep what is now in this position" onClick={() => void actions.studioOp({ op: "standingSave", id: x.id, all, frame: now() })}><Save size={11} /></button>
      <button type="button" className="tl-x !opacity-100" aria-label={`Rename ${x.name}`} title="Rename" onClick={() => setNaming(true)}><Pencil size={11} /></button>
      <button type="button" className="tl-x !opacity-100" aria-label={`Delete ${x.name}`} title="Delete this position" onClick={() => void actions.studioOp({ op: "standingRemove", id: x.id })}><X size={11} /></button>
    </div>
  );
}

export function Positions({ doc }: { doc: StudioDoc }) {
  const [secs, setSecs] = useState(0);
  const list = doc.standings ?? [], placed = doc.tracks.some((t) => t.place);
  const keep = (all: boolean) => void actions.studioOp({ op: "standingSave", all, frame: now() });
  return (
    <section className="rm-kept" aria-label="Positions">
      <h3>Positions</h3>
      {list.map((x) => <Row key={x.id} x={x} glide={Math.round(secs * doc.sampleRate)} />)}
      <div className="rm-keys">
        <button type="button" className="btn btn-sm" title="Keep where the listener is and which way they look" onClick={() => keep(false)}><Headphones size={12} aria-hidden /> Keep listener</button>
        <button type="button" className="btn btn-sm" disabled={!placed} title="Keep where the listener and every channel is" onClick={() => keep(true)}><Boxes size={12} aria-hidden /> Keep room</button>
      </div>
      {list.length > 0 && (
        <label className="rm-time">Go there
          <select className="field" value={secs} onChange={(e) => setSecs(Number(e.target.value))} title="Over time, the move is written into the automation from the playhead on">
            {TIMES.map((t) => <option key={t} value={t}>{t ? `in ${t} s` : "at once"}</option>)}
          </select>
        </label>
      )}
    </section>
  );
}
