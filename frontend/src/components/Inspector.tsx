import { PanelRight, X } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import { useWin } from "../hooks/useWin";

/** Logical viewport width in px, tracked live. */
export function useViewportWidth() {
  const win = useWin();
  const [w, setW] = useState(() => win.innerWidth);
  useEffect(() => {
    const on = () => setW(win.innerWidth);
    on();
    win.addEventListener("resize", on);
    return () => win.removeEventListener("resize", on);
  }, [win]);
  return w;
}

export type InspectorMode = "inline" | "collapsible" | "drawer";

/**
 * How the inspector column behaves at this window width (Design book, sheet 02-4):
 * 1440 and up it is a fixed column (320, or 360 from 1920); 1366 to 1439 it is 280 wide and can be collapsed;
 * below 1366 it becomes a drawer that opens over the content. The shell changes layout, nothing is scaled down.
 * With `startOpen` the drawer is already open when the page appears (Spatial, where the application starts).
 */
export function useInspector(startOpen = false) {
  const win = useWin();
  const w = useViewportWidth();
  const mode: InspectorMode = w >= 1440 ? "inline" : w >= 1366 ? "collapsible" : "drawer";
  const width = w >= 1920 ? 360 : w >= 1440 ? 320 : 280;
  const [open, setOpen] = useState(true);
  const drawer = mode === "drawer";
  const [wasDrawer, setWasDrawer] = useState(startOpen ? drawer : null);
  if (wasDrawer !== drawer) { setWasDrawer(drawer); setOpen(!drawer); }
  useEffect(() => {
    if (!drawer || !open) return;
    const on = (e: KeyboardEvent) => { if (e.key === "Escape") setOpen(false); };
    win.addEventListener("keydown", on);
    return () => win.removeEventListener("keydown", on);
  }, [drawer, open, win]);
  return { mode, width, open: mode === "inline" ? true : open, setOpen };
}
export type InspectorControl = ReturnType<typeof useInspector>;

/** The key that collapses the inspector or opens its drawer; absent when the inspector is a fixed column. */
export function InspectorToggle({ ctl }: { ctl: InspectorControl }) {
  if (ctl.mode === "inline") return null;
  return (
    <button
      type="button" className="btn btn-sm" aria-pressed={ctl.open} aria-expanded={ctl.open} aria-label={ctl.open ? "Hide inspector" : "Show inspector"}
      title={ctl.mode === "drawer" ? "Open the inspector over the content" : "Collapse or expand the inspector"} onClick={() => ctl.setOpen(!ctl.open)}
    >
      <PanelRight size={12} aria-hidden /> Inspector
    </button>
  );
}

/** A page with a main area and an inspector column that follows the responsive rules above. */
export function InspectorPage({ ctl, aside, children, className = "" }: { ctl: InspectorControl; aside: ReactNode; children: ReactNode; className?: string }) {
  const inline = ctl.mode !== "drawer";
  return (
    <div className={`relative grid h-full gap-[8px] p-[8px] ${className}`} style={{ gridTemplateColumns: inline && ctl.open ? `minmax(0,1fr) ${ctl.width}px` : "minmax(0,1fr)" }}>
      {children}
      {inline && ctl.open && <div className="flex min-h-0 flex-col gap-[8px] overflow-x-hidden overflow-y-auto">{aside}</div>}
      {!inline && ctl.open && (
        <aside aria-label="Inspector" className="plate absolute inset-y-[10px] right-[10px] z-30 flex w-[320px] max-w-[calc(100%-20px)] flex-col shadow-[0_0_0_9999px_rgb(13_12_10/0.55)]">
          <div className="hair-b flex h-[30px] shrink-0 items-center justify-between px-3">
            <span className="label-b">Inspector</span>
            <button type="button" className="btn btn-ghost btn-sm !px-1.5" aria-label="Close inspector" onClick={() => ctl.setOpen(false)}><X size={12} /></button>
          </div>
          <div className="flex min-h-0 flex-1 flex-col gap-[10px] overflow-x-hidden overflow-y-auto p-[10px]">{aside}</div>
        </aside>
      )}
    </div>
  );
}
