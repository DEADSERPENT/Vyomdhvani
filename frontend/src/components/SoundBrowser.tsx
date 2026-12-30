// The sounds of the library beside the timeline: find one by name or by its tags, look at it, listen to it, and drag it onto a track.

import { FilePlus2, FolderPlus, Play, Plus, Search, Square, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { fmtTime } from "../lib/format";
import { partFromFiles } from "../lib/instruments";
import { filterItems, folderOf, sortItems, type LibraryItem } from "../lib/library";
import { cleanTag, ensureMeasured, measuredOf, setTags, tagsInUse, useLibMeta, wordsOf } from "../lib/libraryMeta";
import { actions, useStore } from "../lib/store";
import type { StudioDoc, StudioTrack } from "../lib/studio";
import { bridge } from "../services/audioBridge";
import { SOUND_DROP, type SoundDrop } from "./Timeline";

const keyOf = (path: string) => `file ${path}`;

/** Where the sound being listened to is, 0 to 1, drawn without going through React. */
function useProgress(path: string | null, el: React.RefObject<HTMLElement | null>) {
  const now = useStore((s) => (path && s.auditioning?.key === keyOf(path) ? s.auditioning : null));
  useEffect(() => {
    const node = el.current;
    if (!node) return;
    node.style.opacity = now ? "1" : "0";
    if (!now) return;
    let raf = 0;
    const tick = () => { node.style.left = `${Math.min(100, ((performance.now() - now.since) / 1000 / now.secs) * 100)}%`; raf = requestAnimationFrame(tick); };
    tick();
    return () => cancelAnimationFrame(raf);
  }, [now, el]);
  return !!now;
}

function Shape({ peaks }: { peaks: number[] }) {
  const n = peaks.length / 2;
  const d = useMemo(() => {
    let up = "", down = "";
    for (let i = 0; i < n; i++) {
      up += `${i ? "L" : "M"}${i} ${(50 - Math.min(1, Math.max(0, peaks[i * 2 + 1])) * 49).toFixed(1)}`;
      down = `L${i} ${(50 + Math.min(1, Math.max(0, -peaks[i * 2])) * 49 + 0.5).toFixed(1)}${down}`;
    }
    return `${up}${down}Z`;
  }, [peaks, n]);
  return <svg viewBox={`0 0 ${Math.max(1, n - 1)} 100`} preserveAspectRatio="none" aria-hidden><path d={d} fill="currentColor" /></svg>;
}

function Row({ i, words, picked, onPick, onDrag }: { i: LibraryItem; words: string[]; picked: boolean; onPick: () => void; onDrag: (e: React.PointerEvent) => void }) {
  const ref = useRef<HTMLLIElement>(null);
  const m = measuredOf(useLibMeta().measured[i.path]);
  const on = useStore((s) => s.auditioning?.key === keyOf(i.path));
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    if (typeof IntersectionObserver === "undefined") { ensureMeasured(i.path); return; }
    const io = new IntersectionObserver((e) => { if (e.some((x) => x.isIntersecting)) { ensureMeasured(i.path); io.disconnect(); } });
    io.observe(el);
    return () => io.disconnect();
  }, [i.path]);
  return (
    <li ref={ref} className="sb-row" data-picked={picked}>
      <button type="button" className="sb-play" aria-pressed={on} aria-label={`${on ? "Stop" : "Listen to"} ${i.name}`} title={on ? "Stop" : "Listen"} onClick={() => { onPick(); void actions.audition(keyOf(i.path), { kind: "file", path: i.path }); }}>{on ? <Square size={9} fill="currentColor" /> : <Play size={10} fill="currentColor" />}</button>
      <button type="button" className="sb-main" aria-pressed={picked} title={`${i.path}\nDrag it onto a track`} onClick={onPick} onPointerDown={onDrag}>
        <span className="sb-thumb">{m && <Shape peaks={m.peaks} />}</span>
        <span className="sb-name">{i.name}</span>
        <span className="sb-words">{words.map((w) => <i key={w}>{w}</i>)}</span>
        <span className="num sb-len">{i.durationSecs === null ? "" : fmtTime(i.durationSecs, false)}</span>
      </button>
    </li>
  );
}

function Detail({ doc, item, words, own, track }: { doc: StudioDoc; item: LibraryItem; words: string[]; own: string[]; track: StudioTrack | null }) {
  const [peaks, setPeaks] = useState<{ path: string; data: number[] } | null>(null);
  const [tag, setTag] = useState("");
  const now = useRef<HTMLElement>(null);
  const on = useProgress(item.path, now);
  useEffect(() => {
    let live = true;
    bridge.waveform(item.path, 600).then((data) => { if (live) setPeaks({ path: item.path, data }); }).catch(() => {});
    return () => { live = false; };
  }, [item.path]);
  const onto = track && track.kind === "audio" && !track.frozen ? track : null;
  const part = (kind: "sampler" | "grains") => void actions.studioPart({ recipe: { ...partFromFiles([item.path], kind), bpm: doc.tempo[0]?.bpm ?? 120 }, at: actions.studioFrame(), track: onto?.id });
  return (
    <div className="sb-detail">
      <div className="flex min-w-0 items-baseline gap-2"><b className="truncate" title={item.path}>{item.name}</b><span className="label min-w-0 flex-1 truncate normal-case">{folderOf(item.path)}</span></div>
      <button type="button" className="sb-wave" aria-pressed={on} aria-label={`${on ? "Stop" : "Listen to"} ${item.name}`} onClick={() => void actions.audition(keyOf(item.path), { kind: "file", path: item.path })}>
        {peaks?.path === item.path && <Shape peaks={peaks.data} />}<i ref={now as React.RefObject<HTMLElement>} aria-hidden />
      </button>
      <div className="flex flex-wrap items-center gap-1.5">
        {words.map((w) => (own.includes(w)
          ? <button key={w} type="button" className="sb-tag" aria-label={`Remove the tag ${w}`} title="Remove the tag" onClick={() => setTags(item.path, own.filter((x) => x !== w))}>{w} <X size={9} aria-hidden /></button>
          : <span key={w} className="sb-tag" title="Its category, from the Library">{w}</span>))}
        <form onSubmit={(e) => { e.preventDefault(); if (cleanTag(tag)) setTags(item.path, [...own, ...tag.split(",")]); setTag(""); }}>
          <input className="field sb-add" value={tag} placeholder="Add a tag" aria-label={`Add a tag to ${item.name}`} onChange={(e) => setTag(e.target.value)} />
        </form>
      </div>
      <div className="mt-auto flex flex-wrap items-center gap-1.5">
        <button type="button" className="btn btn-signal btn-sm" title={onto ? `On ${onto.name}, at the playhead` : "On a new track, at the playhead"} onClick={() => void actions.studioImport([item.path], actions.studioFrame(), onto?.id)}><Plus size={11} aria-hidden /> Add to {onto ? onto.name : "a new track"}</button>
        <button type="button" className="btn btn-sm" title="Play it from a pattern, at any pitch" onClick={() => part("sampler")}>Sampler</button>
        <button type="button" className="btn btn-sm" title="Make a held sound out of small pieces of it" onClick={() => part("grains")}>Grains</button>
      </div>
    </div>
  );
}

export function SoundBrowser({ doc, track }: { doc: StudioDoc; track: StudioTrack | null }) {
  const items = useStore((s) => s.library), busy = useStore((s) => s.libraryBusy);
  const { user } = useLibMeta();
  const [query, setQuery] = useState("");
  const [tags, setPicks] = useState<string[]>([]);
  const [picked, setPicked] = useState<string | null>(null);
  const [drag, setDrag] = useState<{ x: number; y: number; name: string } | null>(null);
  const all = useMemo(() => tagsInUse(items.map((i) => i.path), user), [items, user]);
  const live = tags.filter((t) => all.some((x) => x.tag === t));
  const shown = useMemo(() => {
    const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
    // every word typed is in the name, the folder or a tag
    const found = words.length ? items.filter((i) => words.every((w) => wordsOf(user[i.path]).some((t) => t.includes(w)) || filterItems([i], w).length > 0)) : items;
    return sortItems(found.filter((i) => live.every((t) => wordsOf(user[i.path]).includes(t))), "name", "asc");
  }, [items, user, query, live.join("|")]); // eslint-disable-line react-hooks/exhaustive-deps
  const item = shown.find((i) => i.path === picked) ?? shown[0] ?? null;
  useEffect(() => () => void actions.stopAudition(), []);

  const start = (i: LibraryItem) => (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    const x0 = e.clientX, y0 = e.clientY;
    let on = false;
    const move = (ev: PointerEvent) => { if (!on && Math.hypot(ev.clientX - x0, ev.clientY - y0) < 6) return; on = true; setPicked(i.path); setDrag({ x: ev.clientX, y: ev.clientY, name: i.name }); };
    const end = (ev: PointerEvent) => {
      window.removeEventListener("pointermove", move); window.removeEventListener("pointerup", end); window.removeEventListener("pointercancel", end);
      setDrag(null);
      if (on && ev.type === "pointerup") window.dispatchEvent(new CustomEvent<SoundDrop>(SOUND_DROP, { detail: { x: ev.clientX, y: ev.clientY, paths: [i.path] } }));
    };
    window.addEventListener("pointermove", move); window.addEventListener("pointerup", end); window.addEventListener("pointercancel", end);
  };
  return (
    <div className="sb" data-testid="sound-browser">
      <div className="sb-list">
        <div className="sb-tools">
          <div className="relative min-w-[120px] flex-1">
            <Search size={12} className="pointer-events-none absolute top-1/2 left-2 -translate-y-1/2 text-mute" aria-hidden />
            <input type="search" className="field !h-[24px] !pl-7 text-[12.5px]" value={query} placeholder="Name, folder or tag" aria-label="Search the sounds" onChange={(e) => setQuery(e.target.value)} />
          </div>
          <span className="label num shrink-0" role="status">{busy ? "scanning…" : `${shown.length} of ${items.length}`}</span>
          <button type="button" className="btn btn-sm" disabled={busy} onClick={() => void actions.libraryAddFolder()}><FolderPlus size={11} aria-hidden /> Folder</button>
          <button type="button" className="btn btn-sm" disabled={busy} onClick={() => void actions.libraryAddFiles()}><FilePlus2 size={11} aria-hidden /> Files</button>
        </div>
        {all.length > 0 && (
          <div className="sb-tags" role="group" aria-label="Tags">
            {all.map(({ tag, n }) => { const on = live.includes(tag); return <button key={tag} type="button" className="sb-tag" aria-pressed={on} data-on={on} onClick={() => setPicks(on ? live.filter((t) => t !== tag) : [...live, tag])}>{tag} <span className="num">{n}</span></button>; })}
          </div>
        )}
        {shown.length === 0
          ? <p className="label m-0 grid flex-1 place-items-center normal-case">{items.length ? "No sound matches" : "Add a folder of sounds"}</p>
          : <ul className="sb-rows" aria-label="Sounds">{shown.map((i) => <Row key={i.path} i={i} words={wordsOf(user[i.path])} picked={i === item} onPick={() => setPicked(i.path)} onDrag={start(i)} />)}</ul>}
      </div>
      {item && <Detail doc={doc} item={item} words={wordsOf(user[item.path])} own={user[item.path]?.tags ?? []} track={track} />}
      {drag && <div className="sb-ghost" style={{ left: drag.x + 10, top: drag.y + 8 }} aria-hidden>{drag.name}</div>}
    </div>
  );
}
