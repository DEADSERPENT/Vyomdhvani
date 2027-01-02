// The second screen: a window of its own for another display, showing one workspace while the main window goes on with its own.
// It is drawn by the same running interface as the main window, not by a copy of it, so both always show the same work.
import { AudioLines, Blocks, Box, Gauge, Headphones, Library as LibraryIcon, Orbit, Redo2, Route, SlidersHorizontal, SlidersVertical, Undo2, Waves, type LucideIcon } from "lucide-react";
import { LayoutGroup } from "motion/react";
import { lazy, Suspense, useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { applyControlTokens } from "../controls/tokens";
import { WinContext } from "../hooks/useWin";
import { ride } from "../lib/ride";
import { closeSecond, secondWindow } from "../lib/secondScreen";
import { actions, useStore, type SecondView } from "../lib/store";
import { Analyse } from "./Analyse";
import { ChannelFx } from "./ChannelFx";
import { ControlBar } from "./Frame";
import { MixStudio } from "./MixStudio";
import { Room } from "./Room";
import { Routing } from "./Routing";

const Spatial = lazy(() => import("../pages/SpatialLab"));
const Equalizer = lazy(() => import("../pages/Equalizer"));
const Dsp = lazy(() => import("../pages/Dsp"));
const Mastering = lazy(() => import("../pages/Mastering"));
const Library = lazy(() => import("../pages/Library"));
const Devices = lazy(() => import("../pages/Devices"));

const VIEWS: { id: SecondView; label: string; icon: LucideIcon }[] = [
  { id: "mixer", label: "Mixer", icon: SlidersVertical },
  { id: "fx", label: "Channel FX", icon: Blocks },
  { id: "routing", label: "Routing", icon: Route },
  { id: "room", label: "Room", icon: Box },
  { id: "analyse", label: "Analysis", icon: Waves },
  { id: "spatial", label: "Spatial", icon: Orbit },
  { id: "eq", label: "EQ", icon: SlidersHorizontal },
  { id: "dsp", label: "DSP", icon: AudioLines },
  { id: "mastering", label: "Mastering", icon: Gauge },
  { id: "library", label: "Library", icon: LibraryIcon },
  { id: "devices", label: "Devices", icon: Headphones },
];
const OF_STUDIO: SecondView[] = ["mixer", "fx", "routing", "room", "analyse"];
/** Whose history undo steps through on this view. */
const historyOf = (v: SecondView) => (OF_STUDIO.includes(v) ? "studio" : v === "spatial" ? "spatial" : "eq");

function StudioView({ view }: { view: SecondView }) {
  const doc = useStore((s) => s.studio);
  useEffect(() => { if (!doc) void actions.studioLoad(); }, [doc]);
  const empty = !doc || (view === "analyse" ? doc.end === 0 : !doc.tracks.some((t) => t.kind === "audio"));
  if (empty) {
    return (
      <div className="grid h-full place-items-center">
        <div className="flex flex-col items-center gap-4 text-center">
          <p className="display m-0 text-[30px] text-bone">The studio has no tracks yet</p>
          <button type="button" className="btn btn-signal" onClick={() => void actions.studioImport()}><AudioLines size={14} /> Import audio</button>
        </div>
      </div>
    );
  }
  return (
    <div className="h-full p-[8px]"><div className="panel relative h-full overflow-hidden">
      {view === "mixer" ? <MixStudio doc={doc} /> : view === "fx" ? <ChannelFx doc={doc} /> : view === "routing" ? <Routing doc={doc} /> : view === "room" ? <Room doc={doc} /> : <Analyse doc={doc} />}
    </div></div>
  );
}

function Content({ view }: { view: SecondView }) {
  const workspace = useStore((s) => s.workspace);
  const notice = useStore((s) => s.notice);
  const drag = useStore((s) => s.dragOver);
  const onStudio = OF_STUDIO.includes(view);
  const undo = useStore((s) => (onStudio ? !!s.studio?.canUndo : s.undoDepth > 0 || (view === "spatial" && s.layoutPast.length > 0)));
  const redo = useStore((s) => (onStudio ? !!s.studio?.canRedo : s.redoDepth > 0 || (view === "spatial" && s.layoutFuture.length > 0)));
  return (
    <div className="flex h-full flex-col overflow-hidden">
      <nav className="vbar !px-3" aria-label="Second screen views">
        <div className="vtabs">
          {VIEWS.map((v) => (
            <button key={v.id} type="button" className="vtab" data-on={view === v.id} aria-current={view === v.id ? "page" : undefined} onClick={() => actions.setSecond(v.id)}>
              <v.icon size={15} strokeWidth={1.7} aria-hidden /><span>{v.label}</span>
            </button>
          ))}
        </div>
        <span className="min-w-0 flex-1 truncate px-4 text-right text-[13px] text-bone-dim" role="status">{notice?.text}</span>
        <button type="button" className="vibtn" disabled={!undo} onClick={() => actions.undoAny(historyOf(view))} aria-label="Undo" title="Undo (Ctrl+Z)"><Undo2 size={15} strokeWidth={1.7} aria-hidden /></button>
        <button type="button" className="vibtn" disabled={!redo} onClick={() => actions.redoAny(historyOf(view))} aria-label="Redo" title="Redo (Ctrl+Y)"><Redo2 size={15} strokeWidth={1.7} aria-hidden /></button>
      </nav>
      <ControlBar studio={onStudio} />
      <main className="relative min-h-0 flex-1 overflow-hidden">
        <div key={`${view}-${workspace}`} className="absolute inset-0">
          <Suspense fallback={<div className="label grid h-full place-items-center">Loading…</div>}>
            {onStudio && <StudioView view={view} />}
            {view === "spatial" && <Spatial />}
            {view === "eq" && <Equalizer />}
            {view === "dsp" && <Dsp />}
            {view === "mastering" && <Mastering />}
            {view === "library" && <Library />}
            {view === "devices" && <Devices />}
          </Suspense>
        </div>
      </main>
      {drag && <div className="pointer-events-none fixed inset-4 z-[290] grid place-items-center border border-dashed border-signal bg-ink/80"><span className="display-i text-[56px] text-signal">Release to load</span></div>}
    </div>
  );
}

/** Keeps the second window: gives it the interface's styles, listens to its keys, and notices when it is closed. */
export function SecondScreen({ onKey }: { onKey: (e: KeyboardEvent, history: string) => void }) {
  const view = useStore((s) => s.second);
  const motion = useStore((s) => s.settings.reduceMotion);
  const [root, setRoot] = useState<HTMLElement | null>(null);
  const on = view !== null;
  const win = on ? secondWindow() : null;

  useEffect(() => {
    if (!win) { setRoot(null); return; }
    const doc = win.document;
    doc.title = "Vyomdhvani";
    doc.documentElement.lang = "en";
    for (const el of document.querySelectorAll<HTMLElement>('link[rel="stylesheet"], style')) {
      const copy = doc.importNode(el, true);
      // an empty page has no address of its own to resolve a relative one against
      if (el instanceof HTMLLinkElement) (copy as HTMLLinkElement).href = el.href;
      doc.head.append(copy);
    }
    applyControlTokens(doc.documentElement);
    const box = doc.createElement("div");
    box.id = "root";
    doc.body.append(box);
    setRoot(box);
    const gone = () => closeSecond();
    win.addEventListener("pagehide", gone);
    const left = () => win.close();
    window.addEventListener("pagehide", left);
    const stopRide = ride.listen(win);
    return () => { win.removeEventListener("pagehide", gone); window.removeEventListener("pagehide", left); stopRide(); box.remove(); };
  }, [win]);

  useEffect(() => {
    if (!win) return;
    win.document.documentElement.classList.toggle("reduce-motion", motion === "on");
    win.document.documentElement.classList.toggle("full-motion", motion === "off");
  }, [win, motion]);

  useEffect(() => {
    if (!win || !view) return;
    const key = (e: KeyboardEvent) => {
      // there is no page to load again here: it would only empty the window
      if (e.key === "F5" || ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "r")) { e.preventDefault(); return; }
      onKey(e, historyOf(view));
    };
    win.addEventListener("keydown", key);
    return () => win.removeEventListener("keydown", key);
  }, [win, view, onKey]);

  if (!win || !root || !view) return null;
  return createPortal(
    <WinContext.Provider value={win}><LayoutGroup id="second-screen"><Content view={view} /></LayoutGroup></WinContext.Provider>,
    root,
  );
}
