import { useCallback, useLayoutEffect, useRef, type KeyboardEvent, type PointerEvent, type RefObject } from "react";
import { useWin } from "./useWin";

export interface Spot { x: number; y: number }
/** How much of a panel's title always stays in the window, so it can be taken hold of again. */
const HOLD = 160, BAR = 36;

export const keepInReach = (at: Spot, width: number, view: { w: number; h: number }): Spot => ({
  x: Math.round(Math.max(Math.min(0, HOLD - width), Math.min(view.w - HOLD, at.x))),
  y: Math.round(Math.max(0, Math.min(view.h - BAR, at.y))),
});

/** Where each kind of panel was left. Kept while the application runs; absent until it has been moved. */
const left = new Map<string, Spot>();

/** Lets a panel be moved by its title: with the pointer, or with the arrow keys on its move key. Double-click puts it back. */
export function useFloating(ref: RefObject<HTMLElement | null>, name: string) {
  const win = useWin();
  const key = `${win === window ? "main" : "second"}:${name}`;
  const drag = useRef<{ id: number; dx: number; dy: number } | null>(null);

  const place = useCallback((to?: Spot) => {
    const el = ref.current;
    if (!el) return;
    const at = to ?? left.get(key);
    if (!at) { for (const p of ["left", "top", "bottom", "transform"] as const) el.style[p] = ""; return; }
    const spot = keepInReach(at, el.offsetWidth, { w: win.innerWidth, h: win.innerHeight });
    if (to) left.set(key, spot);
    Object.assign(el.style, { left: `${spot.x}px`, top: `${spot.y}px`, bottom: "auto", transform: "none" });
  }, [ref, key, win]);

  useLayoutEffect(() => {
    place();
    const on = () => place();
    win.addEventListener("resize", on);
    return () => win.removeEventListener("resize", on);
  }, [place, win]);

  const reset = () => { left.delete(key); place(); };
  const title = {
    onPointerDown: (e: PointerEvent<HTMLElement>) => {
      const grip = (e.target as Element).closest("[data-grip]");
      if (e.button !== 0 || (!grip && (e.target as Element).closest("button, input, select, a"))) return;
      const r = ref.current!.getBoundingClientRect();
      drag.current = { id: e.pointerId, dx: e.clientX - r.left, dy: e.clientY - r.top };
      e.currentTarget.setPointerCapture(e.pointerId);
    },
    onPointerMove: (e: PointerEvent<HTMLElement>) => { const d = drag.current; if (d?.id === e.pointerId) place({ x: e.clientX - d.dx, y: e.clientY - d.dy }); },
    onPointerUp: () => { drag.current = null; },
    onPointerCancel: () => { drag.current = null; },
    onDoubleClick: (e: { target: EventTarget }) => { const t = e.target as Element; if (t.closest("[data-grip]") || !t.closest("button, input, select, a")) reset(); },
  };
  const onGripKey = (e: KeyboardEvent<HTMLElement>) => {
    const step = e.shiftKey ? 80 : 20, move = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[e.key];
    if (!move && e.key !== "Home") return;
    e.preventDefault(); e.stopPropagation();
    if (!move) return reset();
    const r = ref.current!.getBoundingClientRect();
    place({ x: r.left + move[0], y: r.top + move[1] });
  };
  return { title, onGripKey };
}
