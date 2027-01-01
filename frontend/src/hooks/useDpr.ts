import { useCallback, useSyncExternalStore } from "react";
import { useWin } from "./useWin";

type Win = Window & typeof globalThis;
const read = (win: Win) => win.devicePixelRatio || 1;
/** One watch for each window, shared by every canvas in it. */
const watches = new Map<Win, { listeners: Set<() => void>; stop: () => void }>();

/** Two signals, either is enough: the media query for the current scale, and the page measured in the screen's own pixels. */
function start(win: Win, tell: () => void): () => void {
  let query: MediaQueryList | null = null;
  const changed = () => { arm(); tell(); };
  // the query names one scale, so it is asked again after each change
  const arm = () => {
    query?.removeEventListener("change", changed);
    query = typeof win.matchMedia === "function" ? win.matchMedia(`(resolution: ${read(win)}dppx)`) : null;
    query?.addEventListener("change", changed);
  };
  arm();
  const ro = typeof win.ResizeObserver === "undefined" ? null : new win.ResizeObserver(changed);
  ro?.observe(win.document.documentElement, { box: "device-pixel-content-box" });
  return () => { query?.removeEventListener("change", changed); ro?.disconnect(); };
}

/** Pixels per CSS pixel of the screen the window is on. Changes when the window moves to a screen with another scale, so canvases redraw sharp. */
export function useDpr(): number {
  const win = useWin();
  const subscribe = useCallback((cb: () => void) => {
    let w = watches.get(win);
    if (!w) {
      const listeners = new Set<() => void>();
      w = { listeners, stop: start(win, () => listeners.forEach((f) => f())) };
      watches.set(win, w);
    }
    const mine = w;
    mine.listeners.add(cb);
    return () => {
      mine.listeners.delete(cb);
      if (!mine.listeners.size) { mine.stop(); watches.delete(win); }
    };
  }, [win]);
  return useSyncExternalStore(subscribe, () => read(win));
}
