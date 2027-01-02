import { AnimatePresence, motion } from "motion/react";
import { Info, X } from "lucide-react";
import { useCallback, lazy, Suspense, useEffect, useRef, useState } from "react";
import { SecondScreen } from "./components/SecondScreen";
import { createPortal } from "react-dom";
import { invoke } from "@tauri-apps/api/core";
import { isTauri, raiseMain } from "./services/audioBridge";
import { ControlBar, PAGES, ViewBar } from "./components/Frame";
import { actions, store, useStore } from "./lib/store";
import Bench from "./pages/Bench";
import Devices from "./pages/Devices";
import Dsp from "./pages/Dsp";
import Equalizer from "./pages/Equalizer";
import Export from "./pages/Export";
import Guide from "./pages/Guide";
import Library from "./pages/Library";
import Mastering from "./pages/Mastering";
import Settings from "./pages/Settings";
import Studio from "./pages/Studio";
import { loadHead } from "./lib/headCache";

const SpatialLab = lazy(() => import("./pages/SpatialLab"));

const VERSION = "0.1.0";

/** The keys a focused slider keeps for itself. */
const SLIDER_KEYS = new Set(["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown", "Home", "End", "PageUp", "PageDown"]);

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
      className="fixed inset-0 z-[300] grid place-items-center bg-ink/80 backdrop-blur-sm"
      initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} onClick={onClose} role="dialog" aria-modal aria-label="About Vyomdhvani" onKeyDown={trap}
    >
      <motion.div
        ref={box} className="plate w-[560px] p-8" initial={{ y: 16, opacity: 0 }} animate={{ y: 0, opacity: 1 }} exit={{ y: 8, opacity: 0 }}
        transition={{ type: "spring", stiffness: 420, damping: 34 }} onClick={(e) => e.stopPropagation()}
      >
        <button type="button" aria-label="Close" onClick={onClose} className="btn btn-ghost absolute top-3 right-3 !h-7 !w-7 p-0"><X size={14} /></button>
        <img src="/brand/symbol-640.webp" srcSet="/brand/symbol-640.webp 1x, /brand/symbol-1280.webp 2x" width={220} alt="" draggable={false} className="mb-2 -ml-2 block" />
        <h2 className="display m-0 text-[64px] text-bone">Vyom<em className="display-it text-signal">dhvani</em></h2>
        <p className="m-0 mt-2 text-[22px] leading-none text-bone display-it">Sound Beyond Boundaries.</p>
        <p className="label mt-3 mb-5">Spatial audio workstation</p>
        <p className="m-0 mb-6 text-[14px] leading-[1.6] text-bone-dim">
          A spatial audio workstation for sound designers and engineers: precision binaural rendering, spatial processing, mastering and multichannel speaker-array work, all in one measured signal path.
        </p>
        <dl className="m-0 mb-1 flex flex-col gap-3">
          <div><dt className="label">Developed by</dt><dd className="m-0 mt-0.5 text-[14px] text-bone">Deadserpent Studios</dd></div>
          <div><dt className="label">Version</dt><dd className="num m-0 mt-0.5 text-[13px] text-bone">{VERSION}</dd></div>
        </dl>
        <div className="mt-6 flex items-center justify-between gap-4 border-t border-rule pt-3">
          <p className="cap m-0 !text-[11px]">© 2026 Deadserpent Studios. All rights reserved.</p>
          <span className="flex shrink-0 items-center gap-2">
            <button type="button" className="btn" onClick={() => { onClose(); actions.setPage("settings"); }}>System information</button>
            <button type="button" className="btn" onClick={() => { onClose(); actions.openGuide("licences"); }}>Licences</button>
          </span>
        </div>
      </motion.div>
    </motion.div>
  );
}

// Layers: pop-ups and the channel strip reach 200, notices are at 210, questions at 300. One question shows at a time, the one about
// leaving first, then the page work, then the studio.

/** Offered at start-up when the last run did not close cleanly and left an autosave behind. */
function RecoveryPrompt() {
  const r = useStore((s) => (s.leaving ? null : s.recovery));
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!r) return;
    const before = document.activeElement as HTMLElement | null;
    box.current?.querySelector<HTMLElement>("button.btn-signal")?.focus(); // the safe choice is the default
    return () => before?.focus?.();
  }, [r]);
  if (!r) return null;
  const when = new Date(r.savedAt * 1000).toLocaleString();
  const tracks = r.session.queue.length;
  return (
    <div className="fixed inset-0 z-[300] grid place-items-center bg-ink/80 backdrop-blur-sm" role="alertdialog" aria-modal aria-labelledby="recovery-title" aria-describedby="recovery-body">
      <div ref={box} className="plate max-h-[calc(100vh-32px)] w-[480px] max-w-[calc(100vw-32px)] overflow-y-auto p-6 [overflow-wrap:anywhere]">
        <div className="fig mb-2">Recovery</div>
        <h2 id="recovery-title" className="display m-0 text-[30px] text-bone">Restore your unsaved work?</h2>
        <p id="recovery-body" className="mt-2 mb-5 text-[14px] leading-[1.55] text-bone-dim">
          Vyomdhvani did not close normally last time. The work was autosaved on {when}
          {r.session.name ? ` as “${r.session.name}”` : ""}, with {tracks} track{tracks === 1 ? "" : "s"} in the queue and its processing settings.
        </p>
        <div className="flex justify-end gap-2">
          <button type="button" className="btn" onClick={() => void actions.discardRecovery()}>Discard</button>
          <button type="button" className="btn btn-signal" onClick={() => void actions.restoreRecovery()}>Restore</button>
        </div>
      </div>
    </div>
  );
}

/** Offered at start-up when the studio's last run ended with unsaved work: restore it or let it go. */
function StudioRecoveryPrompt() {
  const r = useStore((s) => (s.leaving || s.recovery ? null : s.studioRecovery));
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!r) return;
    const before = document.activeElement as HTMLElement | null;
    box.current?.querySelector<HTMLElement>("button.btn-signal")?.focus(); // the safe choice is the default
    return () => before?.focus?.();
  }, [r]);
  if (!r) return null;
  const when = new Date(r.savedAt * 1000).toLocaleString();
  return (
    <div className="fixed inset-0 z-[300] grid place-items-center bg-ink/80 backdrop-blur-sm" role="alertdialog" aria-modal aria-labelledby="studio-recovery-title" aria-describedby="studio-recovery-body">
      <div ref={box} className="plate max-h-[calc(100vh-32px)] w-[480px] max-w-[calc(100vw-32px)] overflow-y-auto p-6 [overflow-wrap:anywhere]">
        <div className="fig mb-2">Studio recovery</div>
        <h2 id="studio-recovery-title" className="display m-0 text-[30px] text-bone">Restore your studio session?</h2>
        <p id="studio-recovery-body" className="mt-2 mb-5 text-[14px] leading-[1.55] text-bone-dim">
          The studio did not close normally. “{r.name}” was kept on {when}, with {r.tracks} track{r.tracks === 1 ? "" : "s"} and {r.clips} clip{r.clips === 1 ? "" : "s"}.
          {r.path ? " The saved session file stays as it is until you save." : ""}
          {r.missing ? ` ${r.missing} audio file${r.missing === 1 ? " is" : "s are"} no longer where the session says.` : ""}
        </p>
        <div className="flex justify-end gap-2">
          <button type="button" className="btn" onClick={() => void actions.resolveStudioRecovery(false)}>Discard</button>
          <button type="button" className="btn btn-signal" onClick={() => void actions.resolveStudioRecovery(true)}>Restore</button>
        </div>
      </div>
    </div>
  );
}

const LEAVE_TEXT = {
  close: "It has changes that are not in a file yet.",
  new: "It has changes that are not in a file yet. A new project starts every page afresh.",
  open: "It has changes that are not in a file yet. Opening another project starts every page afresh.",
};

/** Before unsaved work is left: save it, discard it, or stay. */
function LeavePrompt() {
  const l = useStore((s) => s.leaving);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!l) return;
    const before = document.activeElement as HTMLElement | null;
    box.current?.querySelector<HTMLElement>("button.btn-signal")?.focus(); // the safe choice is the default
    return () => before?.focus?.();
  }, [l]);
  if (!l) return null;
  // keys stay in the question: Tab goes round its three buttons, and none reaches the page behind
  const onKeyDown = (e: React.KeyboardEvent) => {
    e.stopPropagation();
    e.nativeEvent.stopImmediatePropagation();
    if (e.key === "Escape") return actions.leave("cancel");
    if (e.key !== "Tab") return;
    const all = [...box.current!.querySelectorAll("button")], i = all.indexOf(document.activeElement as HTMLButtonElement);
    e.preventDefault();
    all[(i + (e.shiftKey ? all.length - 1 : 1)) % all.length].focus();
  };
  return (
    <div className="fixed inset-0 z-[300] grid place-items-center bg-ink/80 backdrop-blur-sm" role="alertdialog" aria-modal aria-labelledby="leave-title" aria-describedby="leave-body" onKeyDown={onKeyDown}>
      <div ref={box} className="plate max-h-[calc(100vh-32px)] w-[480px] max-w-[calc(100vw-32px)] overflow-y-auto p-6 [overflow-wrap:anywhere]">
        <h2 id="leave-title" className="display m-0 text-[30px] text-bone">Save “{l.name}”?</h2>
        <p id="leave-body" className="mt-2 mb-5 text-[14px] leading-[1.55] text-bone-dim">{LEAVE_TEXT[l.why]}</p>
        <div className="flex justify-end gap-2">
          <button type="button" className="btn" onClick={() => actions.leave("cancel")}>Cancel</button>
          <button type="button" className="btn" onClick={() => actions.leave("discard")}>Discard</button>
          <button type="button" className="btn btn-signal" onClick={() => actions.leave("save")}>Save</button>
        </div>
      </div>
    </div>
  );
}

function Overlays() {
  const notice = useStore((s) => s.notice);
  const busy = useStore((s) => s.busy);
  const drag = useStore((s) => s.dragOver);
  return (
    <>
      {busy && (
        <div className="pointer-events-none fixed inset-x-0 top-0 z-[210]">
          <div className="relative h-[2px] overflow-hidden bg-rule"><div className="busy-bar absolute inset-0" /></div>
          <span className="label absolute top-3 right-6 bg-bg px-2 py-1 text-signal">{busy}…</span>
        </div>
      )}
      <AnimatePresence>
        {notice && (
          <motion.div
            key={notice.text} role={notice.tone === "error" ? "alert" : "status"}
            initial={{ opacity: 0, y: -12 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -8 }}
            className={`plate fixed top-[72px] right-6 z-[210] max-w-[460px] px-4 py-3 text-[13px] leading-[1.5] ${notice.tone === "error" ? "!border-signal text-bone" : ""}`}
          >
            {notice.tone === "error" && <span className="fig mr-2">Error</span>}{notice.text}
          </motion.div>
        )}
      </AnimatePresence>
      <AnimatePresence>
        {drag && (
          <motion.div className="pointer-events-none fixed inset-4 z-[290] grid place-items-center border border-dashed border-signal bg-ink/80" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }}>
            <span className="display-i text-[56px] text-signal">Release to load</span>
          </motion.div>
        )}
      </AnimatePresence>
    </>
  );
}

export default function App() {
  const page = useStore((s) => s.page);
  const workspace = useStore((s) => s.workspace);
  const [about, setAbout] = useState(false);
  const asking = useStore((s) => !!(s.leaving || s.recovery || s.studioRecovery));

  // a question is asked in the main window: bring it up when the work is going on in the second one
  useEffect(() => { if (asking && store.get().second) void raiseMain(); }, [asking]);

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

  const onKey = useCallback((e: KeyboardEvent, history?: string) => {
      const t = e.target as HTMLElement | null;
      const field = t?.closest?.("input, select, textarea") as HTMLInputElement | null;
      // typing in a field keeps its keys. A slider only uses the keys that move it, so Space, undo and the rest still work after one is dragged
      const slider = field?.tagName === "INPUT" && field.type === "range";
      if (field && e.key !== "Escape" && !(slider && !SLIDER_KEYS.has(e.key))) return;
      if ((e.ctrlKey || e.metaKey) && !e.altKey) {
        const k = e.key.toLowerCase();
        if (!e.shiftKey && k === "s") { e.preventDefault(); void actions.saveProject(); }
        else if (e.shiftKey && k === "s") { e.preventDefault(); void actions.saveProject(true); }
        else if (!e.shiftKey && k === "o") { e.preventDefault(); void actions.openProject(); }
        else if (k === "z" && !e.shiftKey) { e.preventDefault(); actions.undoAny(history); }
        else if (k === "y" || (k === "z" && e.shiftKey)) { e.preventDefault(); actions.redoAny(history); }
        return;
      }
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.key === " " || e.key.toLowerCase() === "k") { e.preventDefault(); void actions.togglePlay(history === "studio"); }
      else if (e.key === "ArrowRight" || e.key.toLowerCase() === "l") actions.nudge(5);
      else if (e.key === "ArrowLeft" || e.key.toLowerCase() === "j") actions.nudge(-5);
      else if (e.key === "Escape") setAbout(false);
      else if (/^[1-9]$/.test(e.key)) actions.setPage(PAGES[Number(e.key) - 1].id);
      else if (e.key === "0") actions.setPage(PAGES[PAGES.length - 1].id);
  }, []);
  useEffect(() => {
    const on = (e: KeyboardEvent) => onKey(e);
    window.addEventListener("keydown", on);
    return () => window.removeEventListener("keydown", on);
  }, [onKey]);

  return (
    <div className="flex h-full flex-col overflow-hidden">
      <ViewBar onAbout={() => setAbout(true)} />
      <ControlBar />
      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
        <main className="relative min-h-0 flex-1 overflow-hidden">
          <AnimatePresence mode="wait">
            <motion.div
              key={`${page}-${workspace}`} className="absolute inset-0"
              initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: -6 }}
              transition={{ duration: 0.22, ease: [0.2, 0.7, 0.2, 1] }}
            >
              <Suspense fallback={<div className="label grid h-full place-items-center">Loading…</div>}>
                {page === "bench" && <Bench />}
                {page === "library" && <Library />}
                {page === "studio" && <Studio />}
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
      </div>
      <button type="button" aria-label="About" onClick={() => setAbout(true)} className="sr-only"><Info /></button>
      {/* beside the page, not in it: the page is a layer of its own, under every pop-up */}
      <SecondScreen onKey={onKey} />
      {createPortal(<>
      <AnimatePresence>{about && !asking && <About onClose={() => setAbout(false)} />}</AnimatePresence>
      <Overlays />
      <RecoveryPrompt />
      <StudioRecoveryPrompt />
      <LeavePrompt />
      </>, document.body)}
    </div>
  );
}
