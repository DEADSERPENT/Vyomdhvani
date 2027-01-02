// The frame of the redesigned interface (Design book: Vyomdhvani-UI-redesign, component-specs section 2):
// a view bar with the eight main views, and under it a control bar with the file, the transport, the LCD, the position bar, the output and the engine health.
import { useWin } from "../hooks/useWin";
import { Activity, AudioLines, BookOpen, Copy, FolderOpen, Gauge, Headphones, Library as LibraryIcon, Minus, MonitorUp, Orbit, Pause, Play, Redo2, Repeat, Rows3, Save, Settings2, SkipBack, SkipForward, Square, SlidersVertical, Undo2, Upload, Volume2, VolumeX, X, type LucideIcon } from "lucide-react";
import { Fragment, useEffect, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { ParamKnob } from "../controls";
import { isTauri } from "../services/audioBridge";
import { channelNames, fmtRate, fmtTime } from "../lib/format";
import { describeSignalPath } from "../lib/signalPath";
import { closeSecond, openSecond } from "../lib/secondScreen";
import { actions, useStore, type PageId } from "../lib/store";
import { fmtBars, fmtClock } from "../lib/studio";

const VERSION = "0.1.0";

/**
 * Every view, in the order of the bar and of the number keys: create, manage, process, finish, then the technical bench.
 * The first eight are the main views; the last three sit as icon keys on the right.
 * This set is fixed through M8: Mix Studio belongs in Studio, Monitor Matrix in Devices, Acoustic Lab in Bench.
 */
export const PAGES: { id: PageId; no: string; label: string; icon: LucideIcon; main: boolean }[] = [
  { id: "spatial", no: "01", label: "Spatial", icon: Orbit, main: true },
  { id: "studio", no: "02", label: "Studio", icon: Rows3, main: true },
  { id: "library", no: "03", label: "Library", icon: LibraryIcon, main: true },
  { id: "eq", no: "04", label: "EQ", icon: SlidersVertical, main: true },
  { id: "dsp", no: "05", label: "DSP", icon: AudioLines, main: true },
  { id: "mastering", no: "06", label: "Mastering", icon: Gauge, main: true },
  { id: "export", no: "07", label: "Export", icon: Upload, main: true },
  { id: "bench", no: "08", label: "Bench", icon: Activity, main: true },
  { id: "devices", no: "09", label: "Devices", icon: Headphones, main: false },
  { id: "guide", no: "10", label: "Guide", icon: BookOpen, main: false },
  { id: "settings", no: "11", label: "Settings", icon: Settings2, main: false },
];

/** The main views in groups, a thin line between them: production, assets, processing, delivery and tools. */
const GROUPS: PageId[][] = [["spatial", "studio"], ["library"], ["eq", "dsp", "mastering"], ["export", "bench"]];

/** The logo kit's app icon: the full logo on its rounded dark tile, never stretched (square in, square out). */
export function Glyph({ size = 32 }: { size?: number }) {
  return <img src="/brand/icon-128.png" srcSet="/brand/icon-128.png 1x, /brand/icon-256.png 2x" width={size} height={size} alt="" draggable={false} className="block aspect-square" style={{ width: size, height: size }} />;
}

/** Minimise, maximise and close: the window has no system title bar, so the view bar carries them. */
function WindowControls() {
  const [maximised, setMaximised] = useState(false);
  useEffect(() => {
    const w = getCurrentWindow();
    let off: (() => void) | undefined;
    const sync = () => void w.isMaximized().then(setMaximised).catch(() => {});
    sync();
    void w.onResized(sync).then((u) => { off = u; });
    return () => off?.();
  }, []);
  const w = getCurrentWindow();
  return (
    <div className="ml-2 flex self-stretch">
      <button type="button" className="winctl" aria-label="Minimize" onClick={() => void w.minimize()}><Minus size={14} strokeWidth={1.4} aria-hidden /></button>
      <button type="button" className="winctl" aria-label={maximised ? "Restore" : "Maximize"} onClick={() => void w.toggleMaximize()}>
        {maximised ? <Copy size={12} strokeWidth={1.4} aria-hidden /> : <Square size={12} strokeWidth={1.4} aria-hidden />}
      </button>
      <button type="button" className="winctl winctl-close" aria-label="Close" onClick={() => void w.close()}><X size={15} strokeWidth={1.4} aria-hidden /></button>
    </div>
  );
}

/** Opens the second screen, or closes it when it is open. */
function SecondKey() {
  const on = useStore((s) => s.second !== null);
  return (
    <button type="button" className="vibtn" data-on={on} aria-pressed={on} aria-label="Second screen" title={on ? "Close the second screen" : "Second screen: the mixer or another view in a window of its own"} onClick={() => (on ? closeSecond() : openSecond())}>
      <MonitorUp size={16} strokeWidth={1.7} aria-hidden />
    </button>
  );
}

function UndoRedo() {
  // on the Studio page the history is the studio's: its edits, not the processing settings
  const onStudio = useStore((s) => s.page === "studio");
  const undo = useStore((s) => (s.page === "studio" ? (s.studio?.canUndo ? 1 : 0) : s.undoDepth));
  const redo = useStore((s) => (s.page === "studio" ? (s.studio?.canRedo ? 1 : 0) : s.redoDepth));
  return (
    <>
      <button type="button" className="vibtn" disabled={!undo} onClick={() => actions.undoAny()} aria-label="Undo" title={undo ? (onStudio ? "Undo the last edit (Ctrl+Z)" : `Undo (Ctrl+Z), ${undo} step${undo === 1 ? "" : "s"}`) : "Nothing to undo"}><Undo2 size={15} /></button>
      <button type="button" className="vibtn" disabled={!redo} onClick={() => actions.redoAny()} aria-label="Redo" title={redo ? (onStudio ? "Redo the edit (Ctrl+Y)" : `Redo (Ctrl+Y), ${redo} step${redo === 1 ? "" : "s"}`) : "Nothing to redo"}><Redo2 size={15} /></button>
    </>
  );
}

/** The view bar: logo, the eight main views as one recessed tab group, undo and redo, Open, and the three utility views as icon keys. */
export function ViewBar({ onAbout }: { onAbout: () => void }) {
  const page = useStore((s) => s.page);
  const key = (p: (typeof PAGES)[number]) => (
    <button
      key={p.id} type="button" onClick={() => actions.setPage(p.id)} aria-current={page === p.id ? "page" : undefined} aria-label={p.label} title={`${p.no} ${p.label}`}
      className={p.main ? "vtab" : "vibtn"} data-on={page === p.id}
    >
      <p.icon size={p.main ? 15 : 16} strokeWidth={1.7} aria-hidden />
      {p.main && <span>{p.label}</span>}
    </button>
  );
  return (
    <nav className="vbar" aria-label="Views" data-tauri-drag-region>
      <button type="button" onClick={onAbout} aria-label="About Vyomdhvani" className="vlogo"><Glyph size={30} /></button>
      <div className="vtabs">
        {GROUPS.map((g, i) => (
          <Fragment key={g[0]}>
            {i > 0 && <span className="vsep2" aria-hidden />}
            {PAGES.filter((p) => g.includes(p.id)).map(key)}
          </Fragment>
        ))}
      </div>
      <div className="ml-auto flex items-center gap-1" data-tauri-drag-region>
        <UndoRedo />
        <button type="button" className="vibtn" onClick={() => void actions.saveProject()} aria-label="Save project" title="Save the project: the Studio and every other page in one file (Ctrl+S)"><Save size={15} strokeWidth={1.7} aria-hidden /></button>
        <button type="button" className="btn btn-signal ml-1" title="Open audio or a project" onClick={() => void actions.openTrack()}><FolderOpen size={14} /> Open</button>
        <span className="vsep2" aria-hidden />
        <SecondKey />
        {PAGES.filter((p) => !p.main).map(key)}
        <span className="vver num ml-2 mr-1 text-[12px] text-mute">v{VERSION}</span>
      </div>
      {isTauri && <WindowControls />}
    </nav>
  );
}

function Scrub() {
  const pos = useStore((s) => s.status?.positionSecs ?? 0);
  const dur = useStore((s) => s.status?.durationSecs ?? s.track?.durationSecs ?? 0);
  const [drag, setDrag] = useState<number | null>(null);
  const lastSent = useRef(0);
  const value = drag ?? pos;
  const fill = dur > 0 ? (Math.min(value, dur) / dur) * 100 : 0;
  return (
    <input
      type="range" aria-label="Seek" min={0} max={dur || 1} step={0.01} value={Math.min(value, dur || 1)} disabled={!dur}
      style={{ "--fill": `${fill}%` } as React.CSSProperties}
      onChange={(e) => {
        const v = parseFloat(e.target.value);
        setDrag(v);
        const now = performance.now();
        if (now - lastSent.current > 70) { lastSent.current = now; void actions.seek(v); }
      }}
      onPointerUp={() => { if (drag !== null) void actions.seek(drag); setDrag(null); }}
      onKeyUp={() => setDrag(null)}
    />
  );
}

/** The LCD. Most views: the position and the length. The Studio: bar, beat and tick from the same transport position as the playhead, then time, tempo and metre. */
function Lcd({ onStudio }: { onStudio: boolean }) {
  const pos = useStore((s) => s.status?.positionSecs ?? 0);
  const dur = useStore((s) => s.status?.durationSecs ?? s.track?.durationSecs ?? null);
  const doc = useStore((s) => s.studio);
  const live = useStore((s) => s.track?.path === "Timeline");
  const cursor = useStore((s) => s.studioCursor);
  if (onStudio && doc) {
    const frame = live ? Math.round(pos * doc.sampleRate) : cursor;
    const t = doc.tempo[0] ?? { bpm: 120, numerator: 4, denominator: 4 };
    return (
      <div className="lcdx" role="group" aria-label="Position">
        <div className="cell"><span className="big">{fmtBars(doc, frame)}</span><span className="sm">Bar · beat · tick</span></div>
        <div className="cell"><span className="mid">{fmtClock(frame, doc.sampleRate).replace(/^0:/, "00:").slice(0, 9)}</span><span className="sm">Time</span></div>
        <div className="cell opt"><span className="mid">{t.bpm.toFixed(0)}</span><span className="sm">Tempo</span></div>
        <div className="cell opt"><span className="mid">{t.numerator}/{t.denominator}</span><span className="sm">Metre</span></div>
      </div>
    );
  }
  return (
    <div className="lcdx" role="group" aria-label="Position">
      <div className="cell" style={{ flexDirection: "row", gap: 10, alignItems: "baseline" }}>
        <span className="big">{fmtTime(pos)}</span>
        <span className="dur">/ {dur != null ? fmtTime(dur, false) : "--:--"}</span>
      </div>
    </div>
  );
}

/** The control bar: on every view, under the view bar, and on the second screen, where `studio` says that a studio view is shown. */
export function ControlBar({ studio = false }: { studio?: boolean }) {
  const track = useStore((s) => s.track);
  const studioName = useStore((s) => (s.track?.path === "Timeline" ? s.studio?.name ?? null : null));
  const status = useStore((s) => s.status);
  const mode = useStore((s) => s.mode);
  const devices = useStore((s) => s.devices);
  const deviceId = useStore((s) => s.deviceId);
  const sys = useStore((s) => s.systemVolume);
  const loopFlag = useStore((s) => s.loop);
  const studioDoc = useStore((s) => s.studio);
  const onStudio = useStore((s) => s.page === "studio") || studio;
  const studioSel = useStore((s) => s.studioSel);
  // in the Studio the Loop key sets a range on the work (the selected clip, or all of it); elsewhere it repeats the track
  const rangeMode = onStudio && !!studioDoc && studioDoc.end > 0;
  const loop = rangeMode ? studioDoc!.loopRange !== null : loopFlag;
  const toggleLoop = () => {
    if (!rangeMode || !studioDoc) return actions.toggleLoop();
    if (studioDoc.loopRange) return void actions.studioSetLoop(null);
    const c = studioDoc.tracks.flatMap((t) => t.clips).find((x) => x.id === studioSel);
    void actions.studioSetLoop(c ? [c.start, c.start + c.length] : [0, studioDoc.end]);
  };
  const hasNext = useStore((s) => s.queueIndex + 1 < s.queue.length);
  const playing = status?.state === "playing";
  // a work with audio in it can be played before the engine holds it: Play hands it over
  const studioPlayable = (onStudio || !track) && !!studioDoc && studioDoc.end > 0;
  const loaded = track !== null || studioPlayable;
  const buffered = status?.bufferedMs ?? 0;
  const underruns = status?.underruns ?? 0;
  const latency = status?.latencyFrames ?? 0;
  const p = describeSignalPath({ track, status, mode, devices, deviceId });
  const name = track ? (studioName ?? track.name).replace(/\.[^.]+$/, "") : studioPlayable ? studioDoc!.name : null;
  const meta = track
    ? `${track.codec} · ${fmtRate(track.sampleRate)} · ${channelNames(track.layout ?? "stereo").length === track.channels ? track.layout : `${track.channels} ch`}${track.bits ? ` · ${track.bits}-bit` : ""}`
    : studioPlayable ? `Studio · ${studioDoc!.tracks.filter((t) => t.kind === "audio").length} tracks · ${fmtRate(studioDoc!.sampleRate)}` : "Open or drop a file";
  return (
    <header className="cbar" data-tauri-drag-region={useWin() === window ? true : undefined}>
      <div className="file">
        <div className={`n ${name ? "" : "none"}`} title={track?.path}>
          <span className="truncate">{name ?? "No track loaded"}</span>
          {name && <span className={`pill ${playing ? "" : "idle"}`}><i />{playing ? "Playing" : "Idle"}</span>}
        </div>
        <div className="m truncate">{meta}</div>
      </div>
      <div className="tkeys" role="group" aria-label="Transport">
        <button type="button" className="tbtn" aria-label="Previous track" title="Previous track, or back to the start" disabled={!loaded} onClick={() => void actions.queuePrev()}><SkipBack size={16} /></button>
        <button type="button" className={`tbtn play ${loaded ? "" : "off"}`} aria-label={playing ? "Pause" : "Play"} title={playing ? "Pause (Space or K)" : "Play (Space or K)"} disabled={!loaded} onClick={() => void actions.togglePlay(studio)}>
          {playing ? <Pause size={17} strokeWidth={2.2} /> : <Play size={17} strokeWidth={2.2} className="translate-x-[1px]" />}
        </button>
        <button type="button" className="tbtn" aria-label="Stop" title="Stop and return to the start" disabled={!loaded} onClick={() => void actions.stop()}><Square size={15} /></button>
        <button type="button" className="tbtn" aria-label="Next track" title="Next track in the queue" disabled={!hasNext} onClick={() => void actions.queueNext()}><SkipForward size={16} /></button>
        <button type="button" className={`tbtn ${loop ? "on" : ""}`} aria-pressed={loop} aria-label="Loop" title={loop ? (rangeMode ? "Loop is on: the range repeats" : "Loop is on: it starts again at the end") : rangeMode ? "Loop the selected clip, or the whole work" : "Loop: start again at the end"} onClick={toggleLoop}><Repeat size={15} /></button>
      </div>
      <Lcd onStudio={onStudio} />
      <div className="scrub" title="Seek. J back 5 s, L forward 5 s, K or Space play and pause."><Scrub /></div>
      <div className="outdev" title={`${p.device} · WASAPI shared mode`}>
        <Volume2 size={17} aria-hidden />
        <div className="min-w-0">
          <div className="a">{p.deviceName}</div>
          <div className="b">{track ? `${p.processing}, ${p.output.replace(" · ", ", ").replace(/ ch/, " ch")}` : p.processing}</div>
        </div>
      </div>
      <div className="sysvol" title="The Windows volume of the selected output. The volume keys and the Windows mixer move this too.">
        <ParamKnob inline size={34} id="system.volume" value={sys?.volume ?? 0} disabled={!sys} onChange={actions.setSystemVolume} />
        <button type="button" aria-label={sys?.muted ? "Unmute" : "Mute"} aria-pressed={sys?.muted ?? false} disabled={!sys} onClick={() => void actions.toggleMute()} className={`btn btn-ghost !h-[26px] !w-[26px] shrink-0 p-0 ${sys?.muted ? "!text-signal" : ""}`}>
          {sys?.muted ? <VolumeX size={15} /> : <Volume2 size={15} />}
        </button>
      </div>
      <div className="health">
        <span>Buffer</span><b>{buffered.toFixed(0)} ms</b>
        <span>Underruns</span><b className={underruns ? "" : "ok"} style={underruns ? { color: "var(--color-danger)" } : undefined}>{underruns}</b>
        <span>Latency</span><b>{latency} fr</b>
      </div>
    </header>
  );
}
