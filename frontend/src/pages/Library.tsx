import { winOf } from "../hooks/useWin";
import { InspectorPage, InspectorToggle, useInspector } from "../components/Inspector";
import { ArrowDown, ArrowUp, FilePlus2, FolderPlus, ListPlus, Play, Search, Star, Trash2, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { Empty, Panel, Segmented, Spec } from "../components/ui";
import { channelNames, fmtRate, fmtTime } from "../lib/format";
import { filterItems, fmtSize, folderOf, sortItems, totalSecs, type LibraryItem, type LibrarySortKey } from "../lib/library";
import { actions, useStore } from "../lib/store";
import { bridge } from "../services/audioBridge";
import { ensureMeasured, forgetMeasured, measuredOf, passes, setRating, setTag, TAGS, useLibMeta, type Filter, type Measured, type Tag } from "../lib/libraryMeta";

const baseName = (p: string) => p.split(/[\\/]/).pop() ?? p;

type SortKey = LibrarySortKey | "lufs" | "truePeak" | "rating";

/** Columns: `wide` ones leave when the window is narrower than 1600 px, so the rest always fit. */
const COLUMNS: { key: SortKey; label: string; right?: boolean; wide?: boolean }[] = [
  { key: "name", label: "Name" },
  { key: "codec", label: "Format" },
  { key: "sampleRate", label: "Rate", right: true },
  { key: "durationSecs", label: "Length", right: true },
  { key: "sizeBytes", label: "Size", right: true, wide: true },
  { key: "lufs", label: "Loudness LUFS", right: true },
  { key: "truePeak", label: "True peak", right: true },
  { key: "rating", label: "Rating" },
];

const FILTERS: { value: Filter; label: string }[] = [
  { value: "all", label: "All" },
  ...TAGS.map((t) => ({ value: t as Filter, label: t })),
  { value: "rated", label: "3 stars and up" },
];

const chLabel = (n: number) => (n === 1 ? "MONO" : n === 2 ? "STEREO" : n === 6 ? "5.1" : n === 8 ? "7.1" : `${n} CH`);
const fmtLen = (secs: number) => {
  const m = Math.round(secs / 60);
  return m >= 60 ? `${Math.floor(m / 60)} h ${m % 60} min` : `${m} min`;
};

/** Pool statistics in a recessed readout, like a media pool's summary line. */
function PoolStats({ shown }: { shown: number }) {
  const items = useStore((s) => s.library);
  const bytes = items.reduce((a, i) => a + (i.sizeBytes ?? 0), 0);
  const formats = new Set(items.map((i) => i.codec)).size;
  const meta = useLibMeta();
  const loudest = items.reduce<number | null>((m, i) => { const l = measuredOf(meta.measured[i.path])?.lufs; return l != null && (m === null || l > m) ? l : m; }, null);
  const cell = (k: string, v: string) => (
    <div className="min-w-0 border-l border-rule pl-3 first:border-l-0 first:pl-0">
      <div className="label">{k}</div>
      <div className="num truncate text-[15px] leading-[1.3] text-bone">{v}</div>
    </div>
  );
  return (
    <div className="lcd mx-3 mt-3 grid grid-cols-6 gap-3 px-3 py-2" role="group" aria-label="Library summary">
      {cell("Files", String(items.length))}
      {cell("Showing", String(shown))}
      {cell("Total length", fmtLen(totalSecs(items)))}
      {cell("On disk", fmtSize(bytes))}
      {cell("Formats", String(formats))}
      {cell("Loudest file", loudest === null ? "—" : `${loudest.toFixed(1)} LUFS`)}
    </div>
  );
}

/** The loaded track, as the engine reports it. */
function Inspector() {
  const track = useStore((s) => s.track);
  return (
    <Panel title="Loaded track" className="shrink-0" bodyClass="px-3.5 py-2">
      {!track ? (
        <Empty>No track loaded</Empty>
      ) : (
        <>
          <div className="hair-b pb-1.5"><div className="truncate text-[13.5px] text-bone" title={track.path}>{track.name}</div></div>
          <dl className="m-0">
          <Spec k="Format" v={track.codec} />
          <Spec k="Sample rate" v={fmtRate(track.sampleRate)} />
          <Spec k="Channels" v={channelNames(track.layout ?? "stereo").length === track.channels ? (track.layout ?? "stereo") : `${track.channels} ch`} />
          <Spec k="Bit depth" v={track.bits ? `${track.bits}-bit` : "n/a"} />
          <Spec k="Length" v={track.durationSecs ? fmtTime(track.durationSecs, false) : "--:--"} />
          <Spec k="Rendered" v={`${fmtRate(track.outputRate)} · ${track.outputLayout}`} tone="oxide" />
          </dl>
        </>
      )}
    </Panel>
  );
}

function Queue() {
  const queue = useStore((s) => s.queue);
  const index = useStore((s) => s.queueIndex);
  const library = useStore((s) => s.library);
  const known = new Map(library.map((i) => [i.path, i.durationSecs ?? 0]));
  const total = queue.reduce((a, p) => a + (known.get(p) ?? 0), 0);
  return (
    <Panel
      title="Play queue" bodyClass="overflow-auto p-0" className="min-h-0 flex-1"
      aside={<>{queue.length > 0 && <span className="label num">{queue.length} · {fmtTime(total, false)}</span>}<button type="button" className="btn btn-ghost h-[24px] px-3" disabled={queue.length === 0} onClick={actions.queueClear}>Clear</button></>}
    >
      {queue.length === 0 ? (
        <Empty>Nothing queued. Use Queue on a file, or open a track.</Empty>
      ) : (
        <ol className="m-0 list-none p-0" aria-label="Play queue">
          {queue.map((p, i) => (
            <li key={p} className={`hair-b group relative flex items-center gap-2 px-3 py-[5px] last:border-0 ${i === index ? "bg-signal/10" : ""}`}>
              {i === index && <span aria-hidden className="absolute inset-y-0 left-0 w-[3px] bg-signal" />}
              <span className="num w-6 shrink-0 text-[11px] text-mute" aria-hidden>{String(i + 1).padStart(2, "0")}</span>
              <button type="button" className="min-w-0 flex-1 cursor-pointer truncate border-0 bg-transparent p-0 text-left font-[inherit] text-[13px] text-bone hover:text-signal" aria-current={i === index ? "true" : undefined} onClick={() => void actions.queuePlay(i)} title={p}>
                {baseName(p)}
              </button>
              <button type="button" aria-label={`Remove ${baseName(p)} from the queue`} className="btn btn-ghost h-6 w-6 shrink-0 p-0 opacity-60 group-hover:opacity-100" onClick={() => void actions.queueRemove(i)}><X size={12} /></button>
            </li>
          ))}
        </ol>
      )}
    </Panel>
  );
}

/** A waveform thumbnail from min/max pairs. */
function Thumb({ peaks, w, h, className = "" }: { peaks: number[]; w: number; h: number; className?: string }) {
  const n = peaks.length / 2;
  const mid = h / 2;
  const d = useMemo(() => {
    let up = "", down = "";
    for (let i = 0; i < n; i++) {
      const x = ((i + 0.5) / n) * w;
      up += `${i === 0 ? "M" : "L"}${x.toFixed(1)} ${(mid - Math.min(1, Math.abs(peaks[i * 2 + 1])) * (mid - 1)).toFixed(1)}`;
      down = `L${x.toFixed(1)} ${(mid + Math.min(1, Math.abs(peaks[i * 2])) * (mid - 1)).toFixed(1)}` + down;
    }
    return `${up}${down}Z`;
  }, [peaks, n, w, mid]);
  return <svg className={className} width={w} height={h} viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none" aria-hidden><path d={d} fill="currentColor" /></svg>;
}

function Stars({ value, onChange, label }: { value: number; onChange: (n: number) => void; label: string }) {
  return (
    <span className="inline-flex items-center" role="group" aria-label={`Rating of ${label}`}>
      {[1, 2, 3, 4, 5].map((n) => (
        <button key={n} type="button" className="grid h-[24px] w-[24px] cursor-pointer place-items-center border-0 bg-transparent p-0" aria-label={`${n} star${n === 1 ? "" : "s"}`} aria-pressed={value >= n} onClick={() => onChange(n)}>
          <Star size={11} className={value >= n ? "fill-amber text-amber" : "text-faint"} />
        </button>
      ))}
    </span>
  );
}

const fmtL = (v: number | null | undefined) => (v == null ? "—" : v.toFixed(1));

/** The selected file, large: its waveform and what was measured, with the actions that load it. */
function Preview({ path }: { path: string | null }) {
  const items = useStore((s) => s.library);
  const meta = useLibMeta();
  const item = items.find((i) => i.path === path) ?? null;
  const m = item ? measuredOf(meta.measured[item.path]) : null;
  const [peaks, setPeaks] = useState<{ path: string; data: number[] } | null>(null);
  const itemPath = item?.path;
  useEffect(() => {
    if (!itemPath) return;
    let live = true;
    bridge.waveform(itemPath, 300).then((d) => { if (live) setPeaks({ path: itemPath, data: d }); }).catch(() => {});
    return () => { live = false; };
  }, [itemPath]);
  const data = item && peaks?.path === item.path ? peaks.data : null;
  return (
    <Panel
      title="Preview" className="shrink-0" bodyClass="p-0"
      aside={item && (
        <>
          <span className="label mr-2 max-w-[260px] truncate normal-case">{item.name}</span>
          <button type="button" className="btn btn-sm" onClick={() => void actions.libraryPlay(item.path)}><Play size={11} /> Preview</button>
          <button type="button" className="btn btn-signal btn-sm" onClick={() => void actions.openTrack(item.path, false).then(() => actions.setPage("bench"))}>Load on the Bench</button>
        </>
      )}
    >
      {!item ? (
        <Empty>Select a file</Empty>
      ) : (
        <div className="grid grid-cols-[minmax(0,1fr)_240px] gap-4 p-3">
          <div className="well flex h-[88px] items-center justify-center overflow-hidden text-signal/80">
            {data ? <Thumb peaks={data} w={600} h={88} className="h-full w-full" /> : <span className="label">…</span>}
          </div>
          <dl className="m-0 self-center">
            <Spec k="Integrated" v={<span className="num">{fmtL(m?.lufs)} <span className="text-mute">LUFS</span></span>} />
            <Spec k="True peak" v={<span className={`num ${m && m.truePeak > -1 ? "text-amber" : ""}`}>{fmtL(m?.truePeak)} <span className="text-mute">dBTP</span></span>} />
            <Spec k="Loudness range" v={<span className="num">{fmtL(m?.lra)} <span className="text-mute">LU</span></span>} />
          </dl>
        </div>
      )}
    </Panel>
  );
}

/** One row. It asks for its file to be measured when it first comes into view. */
function Row({ i, n, current, selected, onSelect }: { i: LibraryItem; n: number; current: boolean; selected: boolean; onSelect: () => void }) {
  const ref = useRef<HTMLTableRowElement>(null);
  const meta = useLibMeta();
  const m: Measured | null = measuredOf(meta.measured[i.path]);
  const user = meta.user[i.path] ?? { rating: 0, tag: null };
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    if (typeof IntersectionObserver === "undefined") { ensureMeasured(i.path); return; }
    const io = new (winOf(el).IntersectionObserver)((e) => { if (e.some((x) => x.isIntersecting)) { ensureMeasured(i.path); io.disconnect(); } });
    io.observe(el);
    return () => io.disconnect();
  }, [i.path]);
  const pending = meta.measured[i.path] === "pending";
  return (
    <tr ref={ref} className={`${current ? "is-current" : ""} ${selected ? "is-picked" : ""}`} aria-current={current ? "true" : undefined} aria-selected={selected} onClick={onSelect}>
      <td className="num w-9 text-right text-[11px] text-mute">{current ? <Play size={10} className="ml-auto fill-signal text-signal" aria-label="Loaded" /> : String(n + 1).padStart(2, "0")}</td>
      <td className="w-[84px] max-[1599px]:hidden"><span className="well inline-flex h-[24px] w-[72px] items-center justify-center overflow-hidden text-bone-dim">{m ? <Thumb peaks={m.peaks} w={72} h={24} className="h-full w-full" /> : null}</span></td>
      <td className="max-w-[240px]">
        <span className="block truncate text-bone" title={i.path}>{i.name}</span>
        <span className="label block truncate normal-case tracking-normal">{folderOf(i.path)}</span>
      </td>
      <td className="whitespace-nowrap">{i.codec}{i.bits ? ` · ${i.bits}-bit` : ""} <span className="chip ml-1 !h-[18px] !px-1.5 !text-[10.5px]">{chLabel(i.channels)}</span></td>
      <td className="num text-right">{fmtRate(i.sampleRate)}</td>
      <td className="num text-right">{i.durationSecs === null ? "—" : fmtTime(i.durationSecs, false)}</td>
      <td className="num text-right max-[1599px]:hidden">{fmtSize(i.sizeBytes)}</td>
      <td className="num text-right">{pending ? <span className="text-faint">…</span> : fmtL(m?.lufs)}</td>
      <td className={`num text-right ${m && m.truePeak > -1 ? "text-amber" : ""}`}>{pending ? <span className="text-faint">…</span> : fmtL(m?.truePeak)}</td>
      <td onClick={(e) => e.stopPropagation()}><Stars value={user.rating} label={i.name} onChange={(r) => setRating(i.path, r)} /></td>
      <td onClick={(e) => e.stopPropagation()}>
        <select className="field !h-[22px] !w-[98px] !px-1.5 !text-[12px]" aria-label={`Tag of ${i.name}`} value={user.tag ?? ""} onChange={(e) => setTag(i.path, (e.target.value || null) as Tag | null)}>
          <option value="">No tag</option>
          {TAGS.map((t) => <option key={t} value={t}>{t}</option>)}
        </select>
      </td>
      <td className="whitespace-nowrap text-right" onClick={(e) => e.stopPropagation()}>
        <button type="button" aria-label={`Play ${i.name}`} title="Play" className="btn btn-ghost h-6 w-6 p-0" onClick={() => void actions.libraryPlay(i.path)}><Play size={12} /></button>
        <button type="button" aria-label={`Add ${i.name} to the queue`} title="Add to the queue" className="btn btn-ghost h-6 w-6 p-0" onClick={() => actions.libraryEnqueue(i.path)}><ListPlus size={12} /></button>
        <button type="button" aria-label={`Remove ${i.name} from the library`} title="Remove from the library (the file is not deleted)" className="btn btn-ghost h-6 w-6 p-0" onClick={() => actions.libraryRemove(i.path)}><X size={12} /></button>
      </td>
    </tr>
  );
}

export default function Library() {
  const items = useStore((s) => s.library);
  const busy = useStore((s) => s.libraryBusy);
  const current = useStore((s) => s.track?.path ?? null);
  const meta = useLibMeta();
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const [sort, setSort] = useState<{ key: SortKey; dir: "asc" | "desc" }>({ key: "name", dir: "asc" });
  const [picked, setPicked] = useState<string | null>(null);
  useEffect(() => { forgetMeasured(new Set(items.map((i) => i.path))); }, [items]);
  const shown = useMemo(() => {
    const base = filterItems(items, query).filter((i) => passes(filter, meta.user[i.path]));
    if (sort.key !== "lufs" && sort.key !== "truePeak" && sort.key !== "rating") return sortItems(base, sort.key, sort.dir);
    const sign = sort.dir === "asc" ? 1 : -1;
    const val = (i: LibraryItem) => (sort.key === "rating" ? meta.user[i.path]?.rating ?? 0 : (sort.key === "lufs" ? measuredOf(meta.measured[i.path])?.lufs : measuredOf(meta.measured[i.path])?.truePeak) ?? -999);
    return [...base].sort((a, b) => (val(a) - val(b)) * sign || a.name.localeCompare(b.name, undefined, { numeric: true }));
  }, [items, query, filter, sort, meta]);
  const toggle = (key: SortKey) => setSort((s) => (s.key === key ? { key, dir: s.dir === "asc" ? "desc" : "asc" } : { key, dir: "asc" }));
  const selected = picked && items.some((i) => i.path === picked) ? picked : current && items.some((i) => i.path === current) ? current : shown[0]?.path ?? null;

  const ctl = useInspector();
  return (
    <InspectorPage ctl={ctl} aside={<><Inspector /><Queue /></>}>
      <div className="flex min-h-0 min-w-0 flex-col gap-[8px]">
        <Panel
          title="Library" bodyClass="flex min-h-0 flex-col p-0" className="min-h-0 flex-1"
          aside={
            <>
              <InspectorToggle ctl={ctl} />
              <button type="button" className="btn btn-sm" disabled={busy} onClick={() => void actions.libraryAddFolder()}><FolderPlus size={11} /> Add folder</button>
              <button type="button" className="btn btn-sm" disabled={busy} onClick={() => void actions.libraryAddFiles()}><FilePlus2 size={11} /> Add files</button>
              <button type="button" className="btn btn-ghost btn-sm" disabled={items.length === 0} onClick={actions.libraryClear}><Trash2 size={11} /> Clear list</button>
            </>
          }
        >
          <PoolStats shown={shown.length} />
          <div className="flex items-center gap-3 px-3 py-2.5">
            <div className="relative min-w-[160px] flex-1">
              <Search size={13} className="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-mute" aria-hidden />
              <input id="library-search" type="search" aria-label="Search the library" className="field !pl-8" placeholder="Search by name, format or folder" value={query} onChange={(e) => setQuery(e.target.value)} />
            </div>
            <Segmented id="library-filter" value={filter} onChange={setFilter} options={FILTERS} />
            {busy && <span className="label pulse shrink-0" role="status">scanning…</span>}
          </div>
          {items.length === 0 ? (
            <Empty>Add a folder or files. Nothing is copied or uploaded.</Empty>
          ) : shown.length === 0 ? (
            <Empty>No file matches.</Empty>
          ) : (
            <div className="min-h-0 flex-1 overflow-auto">
              <table className="tbl lib-tbl w-full" aria-label="Library files">
                <thead>
                  <tr>
                    <th scope="col" className="w-9 text-right"><span className="sr-only">Number</span>#</th>
                    <th scope="col" className="max-[1599px]:hidden">Waveform</th>
                    {COLUMNS.map((c) => (
                      <th key={c.key} className={`${c.right ? "text-right" : ""} ${c.wide ? "max-[1599px]:hidden" : ""}`} aria-sort={sort.key === c.key ? (sort.dir === "asc" ? "ascending" : "descending") : "none"} scope="col">
                        <button type="button" className={`inline-flex cursor-pointer items-center gap-1 border-0 bg-transparent p-0 font-[inherit] text-inherit hover:text-bone ${c.right ? "ml-auto" : ""}`} onClick={() => toggle(c.key)}>
                          {c.label}
                          {sort.key === c.key && (sort.dir === "asc" ? <ArrowUp size={10} aria-hidden /> : <ArrowDown size={10} aria-hidden />)}
                        </button>
                      </th>
                    ))}
                    <th scope="col">Tag</th>
                    <th scope="col" className="text-right"><span className="sr-only">Actions</span></th>
                  </tr>
                </thead>
                <tbody>
                  {shown.map((i, n) => <Row key={i.path} i={i} n={n} current={i.path === current} selected={i.path === selected} onSelect={() => setPicked(i.path)} />)}
                </tbody>
              </table>
            </div>
          )}
        </Panel>
        <Preview path={selected} />
      </div>
    </InspectorPage>
  );
}
