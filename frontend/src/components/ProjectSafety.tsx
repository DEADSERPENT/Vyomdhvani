import { useEffect, useState } from "react";
import { Copy, DatabaseBackup, FolderSearch, PackageOpen, Trash2 } from "lucide-react";
import { Empty, Panel } from "./ui";
import { actions, useStore } from "../lib/store";

const when = (secs: number) => new Date(secs * 1000).toLocaleString();
const kb = (n: number) => (n < 1024 ? `${n} B` : `${(n / 1024).toFixed(n < 10240 ? 1 : 0)} kB`);

/** Versions of the work: one is kept each time a save replaces a project file, and "Back up now" keeps one on request. */
export function BackupsPanel() {
  const backups = useStore((s) => s.backups);
  useEffect(() => {
    void actions.refreshBackups();
  }, []);
  return (
    <Panel
      title="Project backups" className="shrink-0" bodyClass="flex flex-col gap-3 p-4"
      aside={<button type="button" className="btn btn-sm" onClick={() => void actions.backupNow()}><DatabaseBackup size={12} /> Back up now</button>}
    >
      {backups.length === 0 ? (
        <Empty>No backups yet</Empty>
      ) : (
        <ul className="m-0 max-h-[220px] list-none overflow-y-auto p-0" aria-label="Backup versions">
          {backups.map((b) => (
            <li key={b.path} className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-3 border-b border-[#201e1a] py-2 last:border-0">
              <span className="min-w-0">
                <span className="block truncate text-[14px] text-bone">{b.name || "Project"} <span className="num text-[10px] text-mute">v{b.version}</span></span>
                <span className="num block text-[10px] text-mute">{when(b.created)} · {kb(b.bytes)}</span>
              </span>
              <span className="flex items-center gap-1.5">
                <button type="button" className="btn btn-sm" aria-label={`Restore ${b.name || "project"} version ${b.version}`} onClick={() => void actions.restoreBackup(b.path)}>Restore</button>
                <button type="button" className="btn btn-sm btn-ghost" aria-label={`Delete ${b.name || "project"} version ${b.version}`} title="Delete this backup" onClick={() => void actions.deleteBackup(b.path)}><Trash2 size={12} /></button>
              </span>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}

/** Saved starting points: the mode, processing, speaker array and HRTF choice, without the queue. */
export function TemplatesPanel() {
  const templates = useStore((s) => s.templates);
  const [name, setName] = useState("");
  const exists = templates.some((t) => t.name === name.trim());
  useEffect(() => {
    void actions.refreshTemplates();
  }, []);
  return (
    <Panel title="Templates" className="min-h-fit flex-1 shrink-0" bodyClass="flex flex-col gap-3 p-4">
      <div className="flex items-center gap-2">
        <label className="sr-only" htmlFor="template-name">Template name</label>
        <input id="template-name" className="field" placeholder="Template name" maxLength={64} value={name} onChange={(e) => setName(e.target.value)} />
        <button
          type="button" className="btn shrink-0" disabled={!name.trim()}
          onClick={() => void actions.saveTemplate(name.trim(), exists).then(() => setName(""))}
        >
          <Copy size={12} /> {exists ? "Replace" : "Save as template"}
        </button>
      </div>
      {templates.length === 0 ? (
        <Empty>No templates yet</Empty>
      ) : (
        <ul className="m-0 max-h-[200px] list-none overflow-y-auto p-0" aria-label="Templates">
          {templates.map((t) => (
            <li key={t.name} className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-3 border-b border-[#201e1a] py-2 last:border-0">
              <span className="min-w-0">
                <span className="block truncate text-[14px] text-bone">{t.name}</span>
                <span className="num block text-[10px] text-mute">{when(t.modified)}</span>
              </span>
              <span className="flex items-center gap-1.5">
                <button type="button" className="btn btn-sm" aria-label={`New project from ${t.name}`} onClick={() => void actions.newFromTemplate(t.name)}>New project</button>
                <button type="button" className="btn btn-sm btn-ghost" aria-label={`Delete template ${t.name}`} title="Delete this template" onClick={() => void actions.deleteTemplate(t.name)}><Trash2 size={12} /></button>
              </span>
            </li>
          ))}
        </ul>
      )}
    </Panel>
  );
}

/** The files the work uses: which are missing, finding them again, and collecting them so the work can move to another machine. */
export function SessionMediaPanel() {
  const queue = useStore((s) => s.queue);
  const missing = useStore((s) => s.queueMissing);
  const busy = useStore((s) => s.busy);
  useEffect(() => {
    void actions.refreshMissing();
  }, [queue]);
  return (
    <Panel title="Project media" className="shrink-0" bodyClass="flex flex-col gap-3 p-4">
      <dl className="m-0">
        <div className="spec-row"><dt className="label">Files in the queue</dt><dd className="num m-0 text-[12px] text-bone">{queue.length}</dd></div>
        <div className="spec-row"><dt className="label">Not on disk</dt><dd className={`num m-0 text-[12px] ${missing.length ? "text-signal" : "text-oxide"}`}>{missing.length}</dd></div>
      </dl>
      {missing.length > 0 && (
        <ul className="m-0 max-h-[96px] list-none overflow-y-auto p-0" aria-label="Missing files">
          {missing.map((p) => <li key={p} className="num truncate py-0.5 text-[10px] text-mute" title={p}>{p}</li>)}
        </ul>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <button type="button" className="btn" disabled={missing.length === 0 || !!busy} onClick={() => void actions.locateMissing()}><FolderSearch size={12} /> Locate missing files</button>
        <button type="button" className="btn" disabled={queue.length === 0 || !!busy} onClick={() => void actions.collectSession()}><PackageOpen size={12} /> Collect into a folder</button>
      </div>
    </Panel>
  );
}
