import { ArrowDown, ArrowUp, FilePlus2, FolderPlus, ListPlus, Play, Trash2, X } from "lucide-react";
import { useMemo, useState } from "react";
import { Empty, Panel } from "../components/ui";
import { fmtRate, fmtTime } from "../lib/format";
import { filterItems, fmtSize, folderOf, sortItems, totalSecs, type LibrarySortKey } from "../lib/library";
import { actions, useStore } from "../lib/store";

const baseName = (p: string) => p.split(/[\\/]/).pop() ?? p;

const COLUMNS: { key: LibrarySortKey; label: string; right?: boolean }[] = [
  { key: "name", label: "Name" },
  { key: "codec", label: "Format" },
  { key: "sampleRate", label: "Rate", right: true },
  { key: "durationSecs", label: "Length", right: true },
  { key: "sizeBytes", label: "Size", right: true },
];

function Queue() {
  const queue = useStore((s) => s.queue);
  const index = useStore((s) => s.queueIndex);
  return (
    <Panel
      title="Play queue" bodyClass="p-0"
      aside={<button type="button" className="btn btn-ghost h-[24px] px-3" disabled={queue.length === 0} onClick={actions.queueClear}>Clear</button>}
    >
      {queue.length === 0 ? (
        <Empty>Nothing queued. Use Queue on a file, or open a track.</Empty>
      ) : (
        <ol className="m-0 list-none p-0" aria-label="Play queue">
          {queue.map((p, i) => (
            <li key={p} className={`hair-b group flex items-center gap-2 px-3 py-[6px] last:border-0 ${i === index ? "bg-signal/10" : ""}`}>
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

export default function Library() {
  const items = useStore((s) => s.library);
  const busy = useStore((s) => s.libraryBusy);
  const current = useStore((s) => s.track?.path ?? null);
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<{ key: LibrarySortKey; dir: "asc" | "desc" }>({ key: "name", dir: "asc" });
  const shown = useMemo(() => sortItems(filterItems(items, query), sort.key, sort.dir), [items, query, sort]);
  const toggle = (key: LibrarySortKey) => setSort((s) => (s.key === key ? { key, dir: s.dir === "asc" ? "desc" : "asc" } : { key, dir: "asc" }));
  const mins = Math.round(totalSecs(items) / 60);

  return (
    <div className="grid h-full grid-cols-[minmax(0,1fr)_320px] gap-4 p-5">
      <Panel
        title="Library" bodyClass="flex min-h-0 flex-col p-0" className="min-h-0"
        aside={
          <>
            <span className="label hidden xl:inline">{items.length} file{items.length === 1 ? "" : "s"} · {mins >= 60 ? `${Math.floor(mins / 60)} h ${mins % 60} min` : `${mins} min`}</span>
            <button type="button" className="btn h-[24px] px-3" disabled={busy} onClick={() => void actions.libraryAddFolder()}><FolderPlus size={11} /> Add folder</button>
            <button type="button" className="btn h-[24px] px-3" disabled={busy} onClick={() => void actions.libraryAddFiles()}><FilePlus2 size={11} /> Add files</button>
            <button type="button" className="btn btn-ghost h-[24px] px-3" disabled={items.length === 0} onClick={actions.libraryClear}>Clear</button>
          </>
        }
      >
        <div className="hair-b flex items-center gap-3 px-4 py-2">
          <label className="label shrink-0" htmlFor="library-search">Search</label>
          <input id="library-search" type="search" className="field w-full" placeholder="name, format or folder" value={query} onChange={(e) => setQuery(e.target.value)} />
          {busy && <span className="label pulse shrink-0" role="status">scanning…</span>}
        </div>
        {items.length === 0 ? (
          <Empty>The library is empty. Add a folder to scan it for audio, or add files. Nothing is copied or uploaded; the library only remembers where files are.</Empty>
        ) : shown.length === 0 ? (
          <Empty>No file matches “{query}”.</Empty>
        ) : (
          <div className="min-h-0 flex-1 overflow-auto">
            <table className="tbl w-full" aria-label="Library files">
              <thead>
                <tr>
                  {COLUMNS.map((c) => (
                    <th key={c.key} className={c.right ? "text-right" : ""} aria-sort={sort.key === c.key ? (sort.dir === "asc" ? "ascending" : "descending") : "none"} scope="col">
                      <button type="button" className="inline-flex cursor-pointer items-center gap-1 border-0 bg-transparent p-0 font-[inherit] text-inherit uppercase tracking-[inherit] hover:text-bone" onClick={() => toggle(c.key)}>
                        {c.label}
                        {sort.key === c.key && (sort.dir === "asc" ? <ArrowUp size={10} aria-hidden /> : <ArrowDown size={10} aria-hidden />)}
                      </button>
                    </th>
                  ))}
                  <th scope="col" className="text-right"><span className="sr-only">Actions</span></th>
                </tr>
              </thead>
              <tbody>
                {shown.map((i) => (
                  <tr key={i.path} className={i.path === current ? "bg-signal/10" : ""}>
                    <td className="max-w-[260px]">
                      <span className="block truncate text-bone" title={i.path}>{i.name}</span>
                      <span className="label block truncate normal-case tracking-normal">{folderOf(i.path)}</span>
                    </td>
                    <td className="whitespace-nowrap">{i.codec}{i.bits ? ` · ${i.bits}-bit` : ""} · {i.channels === 2 ? "stereo" : i.channels === 1 ? "mono" : `${i.channels} ch`}</td>
                    <td className="text-right">{fmtRate(i.sampleRate)}</td>
                    <td className="text-right">{i.durationSecs === null ? "—" : fmtTime(i.durationSecs, false)}</td>
                    <td className="text-right">{fmtSize(i.sizeBytes)}</td>
                    <td className="whitespace-nowrap text-right">
                      <button type="button" aria-label={`Play ${i.name}`} title="Play" className="btn btn-ghost h-6 w-6 p-0" onClick={() => void actions.libraryPlay(i.path)}><Play size={12} /></button>
                      <button type="button" aria-label={`Add ${i.name} to the queue`} title="Add to the queue" className="btn btn-ghost h-6 w-6 p-0" onClick={() => actions.libraryEnqueue(i.path)}><ListPlus size={12} /></button>
                      <button type="button" aria-label={`Remove ${i.name} from the library`} title="Remove from the library (the file is not deleted)" className="btn btn-ghost h-6 w-6 p-0" onClick={() => actions.libraryRemove(i.path)}><Trash2 size={12} /></button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
      </Panel>
      <div className="flex min-h-0 flex-col gap-4 overflow-y-auto overflow-x-hidden"><Queue /></div>
    </div>
  );
}
