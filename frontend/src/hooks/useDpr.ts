import { useSyncExternalStore } from "react";

const read = () => window.devicePixelRatio || 1;
const listeners = new Set<() => void>();
let stop: (() => void) | null = null;

/** Two signals, either is enough: the media query for the current scale, and the page measured in the screen's own pixels. */
function start(): () => void {
  const tell = () => listeners.forEach((f) => f());
  let query: MediaQueryList | null = null;
  const changed = () => { arm(); tell(); };
  // the query names one scale, so it is asked again after each change
  const arm = () => {
    query?.removeEventListener("change", changed);
    query = typeof window.matchMedia === "function" ? window.matchMedia(`(resolution: ${read()}dppx)`) : null;
    query?.addEventListener("change", changed);
  };
  arm();
  const ro = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(changed);
  ro?.observe(document.documentElement, { box: "device-pixel-content-box" });
  return () => { query?.removeEventListener("change", changed); ro?.disconnect(); };
}

function subscribe(cb: () => void) {
  listeners.add(cb);
  stop ??= start();
  return () => {
    listeners.delete(cb);
    if (!listeners.size) { stop?.(); stop = null; }
  };
}

/** Pixels per CSS pixel of the screen the window is on. Changes when the window moves to a screen with another scale, so canvases redraw sharp. */
export const useDpr = (): number => useSyncExternalStore(subscribe, read);
