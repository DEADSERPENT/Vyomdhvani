import { AnimatePresence, motion } from "motion/react";
import { Activity, AlertTriangle, AudioLines, BookOpen, FolderOpen, Gauge, Headphones, Info, Library as LibraryIcon, Orbit, Redo2, Settings2, SlidersVertical, Undo2, Upload, X, type LucideIcon } from "lucide-react";
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "./services/audioBridge";
import { Transport } from "./components/Transport";
import { channelNames, fmtRate, fmtTime } from "./lib/format";
import { describeSignalPath } from "./lib/signalPath";
import { actions, useStore, type PageId } from "./lib/store";
import Bench from "./pages/Bench";
import Devices from "./pages/Devices";
import Dsp from "./pages/Dsp";
import Equalizer from "./pages/Equalizer";
import Export from "./pages/Export";
import Guide from "./pages/Guide";
import Library from "./pages/Library";
import Mastering from "./pages/Mastering";
import Settings from "./pages/Settings";
import { loadHead } from "./lib/headCache";

const SpatialLab = lazy(() => import("./pages/SpatialLab"));

const VERSION = "0.1.0";

const PAGES: { id: PageId; no: string; label: string; icon: LucideIcon }[] = [
  { id: "bench", no: "01", label: "Bench", icon: Activity },
  { id: "library", no: "02", label: "Library", icon: LibraryIcon },
  { id: "spatial", no: "03", label: "Spatial", icon: Orbit },
  { id: "eq", no: "04", label: "EQ", icon: SlidersVertical },
  { id: "dsp", no: "05", label: "DSP", icon: AudioLines },
  { id: "mastering", no: "06", label: "Mastering", icon: Gauge },
  { id: "devices", no: "07", label: "Devices", icon: Headphones },
  { id: "export", no: "08", label: "Export", icon: Upload },
  { id: "guide", no: "09", label: "Guide", icon: BookOpen },
  { id: "settings", no: "10", label: "Settings", icon: Settings2 },
];

function Glyph({ size = 30 }: { size?: number }) {
  return (
    <svg width={size} height={size} viewBox="0 0 32 32" aria-hidden>
      <circle cx="16" cy="16" r="11" fill="none" stroke="currentColor" strokeWidth="1.2" />
      <circle cx="16" cy="16" r="1.6" fill="currentColor" />
      <motion.circle cx="16" cy="5" r="3" fill="#ff5a36" style={{ originX: "16px", originY: "16px" }} animate={{ rotate: 360 }} transition={{ duration: 14, repeat: Infinity, ease: "linear" }} />
    </svg>
  );
}

function Rail({ onAbout }: { onAbout: () => void }) {
  const page = useStore((s) => s.page);
  return (
    <nav className="rail-chassis flex w-[128px] shrink-0 flex-col items-center justify-between py-3" aria-label="Sections">
      <div className="flex flex-col items-center gap-5">
        <button type="button" onClick={onAbout} aria-label="About Vyomdhvani" className="cursor-pointer border-0 bg-transparent p-0 text-bone transition-colors hover:text-signal">
          <Glyph />
        </button>
        <ul className="m-0 mt-1 flex list-none flex-col gap-0.5 p-0">
          {PAGES.map((p) => {
            const on = p.id === page;
            return (
              <li key={p.id}>
                <button
                  type="button" onClick={() => actions.setPage(p.id)} aria-current={on ? "page" : undefined} title={`${p.label}`}
                  className="rail-key" data-on={on}
                >
                  <span className="hw-led" data-on={on} style={{ width: 6, height: 6 }} />
                  <p.icon size={16} strokeWidth={1.6} aria-hidden />
                  <span className="rail-legend"><span className="num">{p.no}</span>{p.label}</span>
                </button>
              </li>
            );
          })}
        </ul>
      </div>
      <div className="flex flex-col items-center gap-3">
        <span className="label hidden normal-case [writing-mode:vertical-rl] rotate-180 tracking-[0.2em] [@media(min-height:1000px)]:block">Deadserpent Studios</span>
        <span className="label num">v{VERSION}</span>
      </div>
    </nav>
  );
}

/** Where the audio comes from, what happens to it, where it goes and what is rendered. All from the engine. */
function SignalStrip() {
  const track = useStore((s) => s.track);
  const status = useStore((s) => s.status);
  const mode = useStore((s) => s.mode);
  const devices = useStore((s) => s.devices);
  const deviceId = useStore((s) => s.deviceId);
  const lowLatency = useStore((s) => s.lowLatency);
  const p = describeSignalPath({ track, status, mode, devices, deviceId });
  const cell = (k: string, v: string, title?: string) => (
    <div className="min-w-0 border-l border-rule pl-3" title={title ?? v}>
      <div className="label">{k}</div>
      <div className="num num-wrap line-clamp-2 text-[12.5px] leading-[1.25] text-bone [@media(max-height:700px)]:line-clamp-1">{v}</div>
    </div>
  );
  const live = p.engine === "playing";
  return (
    <div className="lcd flex flex-col items-end gap-1 px-3 py-1.5" aria-label="Signal path">
      <div className="grid grid-cols-[auto_minmax(0,190px)_minmax(0,250px)] items-start gap-x-4 min-[1180px]:grid-cols-[auto_minmax(0,190px)_minmax(0,250px)_minmax(0,120px)] min-[1500px]:grid-cols-[auto_minmax(0,120px)_minmax(0,190px)_minmax(0,250px)_minmax(0,150px)]">
        <div className="pr-1" title={`Engine ${p.engine}`}>
          <div className="label">Engine</div>
          <div className={`flex items-center gap-2 text-[13px] ${p.engine === "stalled" ? "text-signal" : live ? "text-signal" : "text-bone-dim"}`}>
            <span className={`inline-block h-[7px] w-[7px] rounded-full ${live ? "pulse bg-signal" : p.engine === "stalled" ? "bg-signal" : "bg-mute"}`} />
            <span className="uppercase tracking-[0.1em]">{p.engine}</span>
          </div>
        </div>
        <div className="hidden min-[1500px]:block">{cell("Input", p.input)}</div>
        {cell("Processing", p.processing)}
        <div className="min-w-0 border-l border-rule pl-3" title={`${p.device} · WASAPI shared mode${lowLatency ? ", low-latency period" : ""}`}>
          <div className="label flex flex-wrap items-center gap-x-1.5">
            <span>Output device</span>
            {p.deviceDefault && <span className="chip [@media(max-height:700px)]:hidden">Default</span>}
            <span className="chip chip-on">{lowLatency ? "Shared · low latency" : "Shared"}</span>
          </div>
          <div className="num num-wrap line-clamp-2 text-[12.5px] leading-[1.25] text-bone [@media(max-height:700px)]:line-clamp-1">{p.deviceName}</div>
        </div>
        <div className="hidden min-[1180px]:block">{cell("Rendered", p.output)}</div>
      </div>
      {p.warning && (
        <p className="m-0 flex items-center gap-1.5 text-[12px] text-amber" role="status"><AlertTriangle size={12} />{p.warning}</p>
      )}
    </div>
  );
}

function UndoRedo() {
  const undo = useStore((s) => s.undoDepth);
  const redo = useStore((s) => s.redoDepth);
  return (
    <div className="flex shrink-0 items-center" role="group" aria-label="Edit history">
      <button type="button" className="btn btn-ghost h-[34px] w-[34px] p-0" disabled={!undo} onClick={() => actions.undo()} aria-label="Undo" title={undo ? `Undo (Ctrl+Z), ${undo} step${undo === 1 ? "" : "s"}` : "Nothing to undo"}><Undo2 size={14} /></button>
      <button type="button" className="btn btn-ghost h-[34px] w-[34px] p-0" disabled={!redo} onClick={() => actions.redo()} aria-label="Redo" title={redo ? `Redo (Ctrl+Y), ${redo} step${redo === 1 ? "" : "s"}` : "Nothing to redo"}><Redo2 size={14} /></button>
    </div>
  );
}

function Header() {
  const track = useStore((s) => s.track);
  const page = useStore((s) => s.page);
  const title = PAGES.find((p) => p.id === page)!;

  return (
    <header className="chassis-top flex h-[78px] shrink-0 items-center justify-between gap-4 px-5 max-[1279px]:px-4 [@media(max-height:700px)]:h-[68px]">
      <div className="min-w-0">
        <div className="label mb-0.5 flex items-center gap-2 text-[10.5px]">
          <span className="fig">{title.no}</span><span>{title.label === "EQ" ? "Equaliser" : title.label === "Spatial" ? "Spatial lab" : title.label === "Mastering" ? "Mastering lab" : title.label}</span>
        </div>
        {track ? (
          <>
            <h1 className="display-i m-0 truncate text-[26px] text-bone max-[1279px]:text-[24px] [@media(max-height:700px)]:text-[22px]" title={track.path}>{track.name.replace(/\.[^.]+$/, "")}</h1>
            <p className="label num m-0 mt-0.5 normal-case tracking-[0.04em]">
              {track.codec} · {fmtRate(track.sampleRate)} · {channelNames(track.layout ?? "stereo").length === track.channels ? track.layout : `${track.channels} ch`}
              {track.bits ? ` · ${track.bits}-bit` : ""}{track.durationSecs ? ` · ${fmtTime(track.durationSecs, false)}` : ""}
            </p>
          </>
        ) : (
          <h1 className="display-i m-0 text-[26px] text-mute max-[1279px]:text-[24px]">No track loaded</h1>
        )}
      </div>
      <div className="flex min-w-0 shrink items-center gap-5 max-[1279px]:gap-3">
        <SignalStrip />
        <UndoRedo />
        <button type="button" className="btn btn-signal shrink-0" onClick={() => void actions.openTrack()}><FolderOpen size={13} /> Open</button>
      </div>
    </header>
  );
}

function About({ onClose }: { onClose: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  // Focus moves into the dialog when it opens, stays inside while it is open, and returns to where it was.
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    box.current?.querySelector<HTMLElement>("button")?.focus();
    return () => before?.focus?.();
  }, []);
  const trap = (e: React.KeyboardEvent) => {
    if (e.key !== "Tab") return;
    const f = [...(box.current?.querySelectorAll<HTMLElement>("button, a[href], input, select, textarea, [tabindex]:not([tabindex='-1'])") ?? [])].filter((x) => !x.hasAttribute("disabled"));
    if (!f.length) return;
    const [first, last] = [f[0], f[f.length - 1]];
    if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
  };
  return (
    <motion.div
      className="fixed inset-0 z-50 grid place-items-center bg-ink/80 backdrop-blur-sm"
      initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} onClick={onClose} role="dialog" aria-modal aria-label="About Vyomdhvani" onKeyDown={trap}
    >
      <motion.div
        ref={box} className="panel w-[560px] p-8" initial={{ y: 16, opacity: 0 }} animate={{ y: 0, opacity: 1 }} exit={{ y: 8, opacity: 0 }}
        transition={{ type: "spring", stiffness: 420, damping: 34 }} onClick={(e) => e.stopPropagation()}
      >
        <button type="button" aria-label="Close" onClick={onClose} className="btn btn-ghost absolute top-3 right-3 h-7 w-7 p-0"><X size={14} /></button>
        <div className="mb-4 text-bone"><Glyph size={40} /></div>
        <h2 className="display m-0 text-[60px] text-bone">Vyom<em className="display-i text-signal">dhvani</em></h2>
        <p className="label mt-1 mb-5">Professional spatial audio workstation</p>
        <p className="m-0 mb-6 text-[13.5px] leading-[1.7] text-bone-dim">
          A professional audio production environment for precision binaural rendering, spatial audio processing, and multichannel speaker-array workflows.
        </p>
        <dl className="m-0 mb-1 flex flex-col gap-3">
          <div><dt className="label">Developed by</dt><dd className="m-0 mt-0.5 text-[15px] text-bone">Deadserpent Studios</dd></div>
          <div><dt className="label">Version</dt><dd className="num m-0 mt-0.5 text-[15px] text-bone">{VERSION}</dd></div>
        </dl>
        <div className="mt-6 flex items-center justify-between gap-4 border-t border-rule pt-3">
          <p className="label m-0 normal-case tracking-[0.02em]">© 2026 Deadserpent Studios. All rights reserved.</p>
          <span className="flex shrink-0 items-center gap-2">
            <button type="button" className="btn" onClick={() => { onClose(); actions.setPage("settings"); }}>System information</button>
            <button type="button" className="btn" onClick={() => { onClose(); actions.openGuide("licences"); }}>Licences</button>
          </span>
        </div>
      </motion.div>
    </motion.div>
  );
}

function Overlays() {
  const notice = useStore((s) => s.notice);
  const busy = useStore((s) => s.busy);
  const drag = useStore((s) => s.dragOver);
  return (
    <>
      {busy && (
        <div className="pointer-events-none fixed inset-x-0 top-0 z-40">
          <div className="relative h-[2px] overflow-hidden bg-rule"><div className="busy-bar absolute inset-0" /></div>
          <span className="label absolute top-3 right-6 bg-ink px-2 py-1 text-signal">{busy}…</span>
        </div>
      )}
      <AnimatePresence>
        {notice && (
          <motion.div
            key={notice.text} role={notice.tone === "error" ? "alert" : "status"}
            initial={{ opacity: 0, y: -12 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -8 }}
            className={`panel fixed top-[52px] right-6 z-40 max-w-[460px] px-4 py-3 text-[12.5px] leading-[1.6] ${notice.tone === "error" ? "!border-signal text-bone" : ""}`}
          >
            {notice.tone === "error" && <span className="fig mr-2">Error</span>}{notice.text}
          </motion.div>
        )}
      </AnimatePresence>
      <AnimatePresence>
        {drag && (
          <motion.div className="pointer-events-none fixed inset-4 z-50 grid place-items-center border border-dashed border-signal bg-ink/80" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }}>
            <span className="display-i text-[56px] text-signal">Release to load</span>
          </motion.div>
        )}
      </AnimatePresence>
    </>
  );
}

export default function App() {
  const page = useStore((s) => s.page);
  const [about, setAbout] = useState(false);

  // The interface has rendered: let the shell swap the splash for this window.
  useEffect(() => {
    if (isTauri) void invoke("show_main").catch(() => {});
  }, []);

  // Warm up the Spatial page in the background: its 3D code and the listener's head scan, so opening it is instant.
  useEffect(() => {
    const t = window.setTimeout(() => {
      void loadHead().catch(() => {});
      void import("./pages/SpatialLab");
    }, 300);
    return () => window.clearTimeout(t);
  }, []);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      if (t?.closest?.("input, select, textarea") && e.key !== "Escape") return;
      if ((e.ctrlKey || e.metaKey) && !e.altKey) {
        const k = e.key.toLowerCase();
        if (!e.shiftKey && k === "s") { e.preventDefault(); void actions.saveSession(); }
        else if (!e.shiftKey && k === "o") { e.preventDefault(); void actions.openSession(); }
        else if (k === "z" && !e.shiftKey) { e.preventDefault(); actions.undoAny(); }
        else if (k === "y" || (k === "z" && e.shiftKey)) { e.preventDefault(); actions.redoAny(); }
        return;
      }
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.key === " " || e.key.toLowerCase() === "k") { e.preventDefault(); void actions.togglePlay(); }
      else if (e.key === "ArrowRight" || e.key.toLowerCase() === "l") actions.nudge(5);
      else if (e.key === "ArrowLeft" || e.key.toLowerCase() === "j") actions.nudge(-5);
      else if (e.key === "Escape") setAbout(false);
      else if (/^[1-9]$/.test(e.key)) actions.setPage(PAGES[Number(e.key) - 1].id);
      else if (e.key === "0") actions.setPage(PAGES[9].id);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <div className="flex h-full">
      <Rail onAbout={() => setAbout(true)} />
      <div className="flex min-w-0 flex-1 flex-col">
        <Header />
        <main className="relative min-h-0 flex-1 overflow-hidden">
          <AnimatePresence mode="wait">
            <motion.div
              key={page} className="absolute inset-0"
              initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -6 }}
              transition={{ duration: 0.22, ease: [0.2, 0.7, 0.2, 1] }}
            >
              <Suspense fallback={<div className="label grid h-full place-items-center">Loading…</div>}>
                {page === "bench" && <Bench />}
                {page === "library" && <Library />}
                {page === "spatial" && <SpatialLab />}
                {page === "eq" && <Equalizer />}
                {page === "dsp" && <Dsp />}
                {page === "mastering" && <Mastering />}
                {page === "devices" && <Devices />}
                {page === "export" && <Export />}
                {page === "guide" && <Guide />}
                {page === "settings" && <Settings />}
              </Suspense>
            </motion.div>
          </AnimatePresence>
        </main>
        <Transport />
      </div>
      <button type="button" aria-label="About" onClick={() => setAbout(true)} className="sr-only"><Info /></button>
      <AnimatePresence>{about && <About onClose={() => setAbout(false)} />}</AnimatePresence>
      <Overlays />
    </div>
  );
}
