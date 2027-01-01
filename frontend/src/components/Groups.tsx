import { Link2, Ungroup, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useWin } from "../hooks/useWin";
import { createPortal } from "react-dom";
import { Fader } from "../controls";
import { actions } from "../lib/store";
import { GROUP_KINDS, groupsOf, type GroupLinks, type StudioDoc, type StudioGroup, type StudioTrack } from "../lib/studio";
import { useSettled } from "./Mixer";

const channelsOf = (doc: StudioDoc) => doc.tracks.filter((t) => t.kind !== "master");
const LINKS: { id: keyof GroupLinks; name: string }[] = [
  { id: "level", name: "Level" }, { id: "pan", name: "Pan" }, { id: "mute", name: "Mute" }, { id: "solo", name: "Solo" }, { id: "strip", name: "Strip" },
];

/** A panel over the mixer, beside what opened it. Escape or a press outside closes it. */
export function Pop({ anchor, label, onClose, children }: { anchor: HTMLElement; label: string; onClose: () => void; children: React.ReactNode }) {
  const win = useWin();
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const down = (e: PointerEvent) => { if (!ref.current?.contains(e.target as Node) && !anchor.contains(e.target as Node)) onClose(); };
    const key = (e: KeyboardEvent) => { if (e.key === "Escape") { e.preventDefault(); onClose(); anchor.focus(); } };
    win.addEventListener("pointerdown", down);
    // before the panel under it, which closes on the same key
    win.addEventListener("keydown", key, true);
    ref.current?.querySelector<HTMLElement>("button, input")?.focus();
    return () => { win.removeEventListener("pointerdown", down); win.removeEventListener("keydown", key, true); };
  }, [anchor, onClose, win]);
  const r = anchor.getBoundingClientRect(), W = 292;
  const left = Math.max(8, Math.min(win.innerWidth - W - 8, r.left + r.width / 2 - W / 2));
  const below = win.innerHeight - r.bottom >= r.top;
  const room = (below ? win.innerHeight - r.bottom : r.top) - 14;
  return createPortal(
    <div ref={ref} className="sends-pop grp-pop" role="dialog" aria-label={label} style={{ position: "fixed", left, width: W, maxHeight: Math.min(560, room), ...(below ? { top: r.bottom + 6 } : { bottom: win.innerHeight - r.top + 6 }) }}>{children}</div>,
    win.document.body,
  );
}

function Pick({ doc, picked, onPick }: { doc: StudioDoc; picked: string[]; onPick: (ids: string[]) => void }) {
  return (
    <div className="grp-list">
      {channelsOf(doc).map((t) => {
        const on = picked.includes(t.id);
        return (
          <button key={t.id} type="button" role="checkbox" aria-checked={on} className="grp-row" onClick={() => onPick(on ? picked.filter((x) => x !== t.id) : [...picked, t.id])}>
            <span className="check" data-on={on} aria-hidden>{on ? "✓" : ""}</span>
            <i style={{ background: t.colour ?? "#f0b84a" }} aria-hidden />
            <span className="truncate">{t.name}</span>
            <span className="num">{t.kind === "bus" ? "bus" : ""}</span>
          </button>
        );
      })}
    </div>
  );
}

/** Pick channels and put them together: through a bus, under a VCA, or linked. */
export function GroupKey({ doc }: { doc: StudioDoc }) {
  const [open, setOpen] = useState(false);
  const [picked, setPicked] = useState<string[]>([]);
  const btn = useRef<HTMLButtonElement>(null);
  const here = picked.filter((id) => doc.tracks.some((t) => t.id === id));
  return (
    <>
      <button ref={btn} type="button" className="btn btn-sm" aria-haspopup="dialog" aria-expanded={open} aria-label="Group channels" title="Group channels: a bus, a VCA or a link" disabled={channelsOf(doc).length === 0} onClick={() => { setPicked([]); setOpen((v) => !v); }}><Link2 size={12} /> <span className="max-[1799px]:hidden">Group</span></button>
      {open && btn.current && (
        <Pop anchor={btn.current} label="Group channels" onClose={() => setOpen(false)}>
          <div className="sends-head">Group channels</div>
          <Pick doc={doc} picked={here} onPick={setPicked} />
          <div className="grp-kinds">
            {GROUP_KINDS.map((k) => (
              <button key={k.kind} type="button" disabled={here.length < k.least} onClick={() => { setOpen(false); btn.current?.focus(); void actions.studioOp({ op: "groupNew", kind: k.kind, tracks: here }); }}><b>{k.name}</b><span>{k.hint}</span></button>
            ))}
          </div>
        </Pop>
      )}
    </>
  );
}

/** Everything about one VCA or link: its name, who is in it, and for a link what they share. */
function GroupEditor({ doc, g, anchor, onClose }: { doc: StudioDoc; g: StudioGroup; anchor: HTMLElement; onClose: () => void }) {
  const least = g.kind === "link" ? 2 : 1;
  return (
    <Pop anchor={anchor} label={`${g.kind === "vca" ? "VCA" : "Link"} ${g.name}`} onClose={onClose}>
      <div className="sends-head flex items-center gap-2">
        <input
          key={g.name} className="field !h-[24px] min-w-0 flex-1 !px-2 text-[12.5px]" defaultValue={g.name} aria-label="Name of the group" maxLength={64}
          onBlur={(e) => { const v = e.target.value.trim(); if (v && v !== g.name) void actions.studioOp({ op: "groupSet", id: g.id, name: v }); }}
          onKeyDown={(e) => { if (e.key === "Enter") e.currentTarget.blur(); }}
        />
        <button type="button" className="btn btn-sm" title="Take the group away. The sound stays as it is" onClick={() => { onClose(); void actions.studioOp({ op: "groupRemove", id: g.id }); }}><Ungroup size={12} /> Ungroup</button>
      </div>
      {g.kind === "link" && (
        <div className="grp-links" role="group" aria-label="What the channels share">
          {LINKS.map((l) => <button key={l.id} type="button" className="tl-ms" aria-pressed={g.links[l.id]} data-on={g.links[l.id]} onClick={() => void actions.studioOp({ op: "groupSet", id: g.id, links: { ...g.links, [l.id]: !g.links[l.id] } })}>{l.name}</button>)}
        </div>
      )}
      <Pick doc={doc} picked={g.members} onPick={(members) => { if (members.length >= least) void actions.studioOp({ op: "groupSet", id: g.id, members }); }} />
    </Pop>
  );
}

function GroupButton({ doc, g, className, label, children, style }: { doc: StudioDoc; g: StudioGroup; className: string; label: string; children: React.ReactNode; style?: React.CSSProperties }) {
  const [open, setOpen] = useState(false);
  const btn = useRef<HTMLButtonElement>(null);
  return (
    <>
      <button ref={btn} type="button" className={className} style={style} aria-haspopup="dialog" aria-expanded={open} aria-label={label} title={label} onClick={() => setOpen((v) => !v)}>{children}</button>
      {open && btn.current && <GroupEditor doc={doc} g={g} anchor={btn.current} onClose={() => setOpen(false)} />}
    </>
  );
}

/** The groups a channel is in, as small marks in their colours; each opens its group. */
export function GroupTags({ doc, t }: { doc: StudioDoc; t: StudioTrack }) {
  const mine = groupsOf(doc, t.id);
  if (!mine.length) return null;
  return (
    <span className="grp-tags">
      {mine.map(({ g, tag }) => <GroupButton key={g.id} doc={doc} g={g} className="grp-tag num" label={`${tag}: ${t.name} is in ${g.kind === "vca" ? "VCA" : "link"} ${g.name}`} style={{ ["--track" as string]: g.colour ?? "#f0b84a" }}>{tag}</GroupButton>)}
    </span>
  );
}

export const vcasOf = (doc: StudioDoc) => (doc.groups ?? []).filter((g) => g.kind === "vca");

function useVca(g: StudioGroup) {
  const set = (patch: { gainDb?: number; mute?: boolean; solo?: boolean }) => void actions.studioOp({ op: "groupSet", id: g.id, ...patch });
  const [gain, setGain] = useSettled(g.gainDb, (v) => { if (v !== g.gainDb) set({ gainDb: v }); });
  const remove = <button type="button" className="tl-x !opacity-100" aria-label={`Remove VCA ${g.name}`} title="Remove the VCA. The sound stays as it is" onClick={() => void actions.studioOp({ op: "groupRemove", id: g.id })}><X size={11} /></button>;
  const keys = (
    <>
      <button type="button" className="tl-ms" aria-pressed={g.mute} data-on={g.mute} aria-label={`Mute ${g.name}`} title="Mute everything in it" onClick={() => set({ mute: !g.mute })}>M</button>
      <button type="button" className="tl-ms" aria-pressed={g.solo} data-on={g.solo} data-tone="solo" aria-label={`Solo ${g.name}`} title="Solo everything in it" onClick={() => set({ solo: !g.solo })}>S</button>
    </>
  );
  return { gain, setGain, remove, keys };
}

const count = (n: number) => `${n} channel${n === 1 ? "" : "s"}`;
const HINT = "Moves every channel in it by this much.";

/** A VCA in the full mixer: on the rows of the channels, with who it holds where they have their inserts. */
export function VcaChannel({ doc, g, index, faderH }: { doc: StudioDoc; g: StudioGroup; index: number; faderH: number }) {
  const { gain, setGain, remove, keys } = useVca(g);
  const names = g.members.map((m) => doc.tracks.find((t) => t.id === m)?.name ?? "");
  return (
    <section className="ms-ch" data-kind="vca" data-group={g.id} data-muted={g.mute} aria-label={g.name}>
      <div className="ms-cell ms-name">
        <span className="ms-bar" style={{ background: g.colour ?? "#f0b84a" }} />
        <span className="flex items-center justify-between"><span className="num text-[9.5px] text-mute">V{index + 1}</span>{remove}</span>
        <span className="ms-title" title={g.name}>{g.name}</span>
      </div>
      <div className="ms-cell"><GroupButton doc={doc} g={g} className="btn btn-sm grp-open" label={`${count(names.length)} in ${g.name}`}>{count(names.length)}</GroupButton></div>
      <div className="ms-cell grp-names" tabIndex={0} role="group" aria-label={`What ${g.name} holds`}>{names.map((n, i) => <span key={g.members[i]} className="truncate">{n}</span>)}</div>
      <div className="ms-cell" />
      <div className="ms-cell" />
      <div className="ms-cell ms-centre ms-keys">{keys}</div>
      <div className="ms-level"><Fader label="VCA" value={gain} onChange={setGain} height={faderH} hint={HINT} /></div>
    </section>
  );
}

/** A VCA in the docked mixer. */
export function VcaStrip({ doc, g, index, faderH }: { doc: StudioDoc; g: StudioGroup; index: number; faderH: number }) {
  const { gain, setGain, remove, keys } = useVca(g);
  return (
    <div className="mx-strip" data-group={g.id} style={{ ["--track" as string]: g.colour ?? "#f0b84a" }}>
      <span className="mx-bar" aria-hidden />
      <div className="mx-name"><span className="num text-[9px] text-faint">V{index + 1}</span><span className="mx-title" title={g.name}>{g.name}</span>{remove}</div>
      <GroupButton doc={doc} g={g} className="btn btn-sm grp-open" label={`${count(g.members.length)} in ${g.name}`}>{count(g.members.length)}</GroupButton>
      <div className="mx-ms mt-auto">{keys}</div>
      <div className="mx-fader !mt-0"><Fader label={g.name} value={gain} onChange={setGain} height={faderH} hint={HINT} /></div>
      <span className="num mx-peak" aria-hidden>&nbsp;</span>
    </div>
  );
}
