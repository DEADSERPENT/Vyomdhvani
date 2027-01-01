import { useCallback, useEffect, useRef, useState, type KeyboardEvent, type PointerEvent as RPointerEvent } from "react";
import { useWin } from "../hooks/useWin";
import { actions } from "../lib/store";
import { dragValue, nudge, snap, toNorm, type Range } from "./scales";

export interface AdjustOptions {
  value: number;
  range: Range;
  step: number;
  defaultValue?: number;
  disabled?: boolean;
  onChange: (v: number) => void;
  /** Drag travel for a full sweep, in pixels. */
  span?: number;
  /** Reports that a gesture started (true) or ended (false): lets a parent hold state such as a live readout. */
  onGesture?: (active: boolean) => void;
}

/**
 * The one interaction model for rotary and linear controls (spec section 8):
 * vertical drag, Shift or Ctrl for fine, double-click to reset, wheel, arrows / Page / Home / End,
 * Enter or F2 or the context menu for typing an exact value.
 */
export function useAdjust(o: AdjustOptions) {
  const ref = useRef<HTMLDivElement>(null);
  const live = useRef(o);
  live.current = o;
  const drag = useRef<{ y: number; norm: number; id: number; x0: number; y0: number; moved: number } | null>(null);
  const [dragging, setDragging] = useState(false);
  const [editing, setEditing] = useState(false);

  /** `grid` is the resolution of the result: the step for coarse gestures, a tenth of it for fine ones and for the keyboard's own steps. */
  const emit = useCallback((v: number, grid?: number) => {
    const { range, step, onChange, value } = live.current;
    const next = snap(Math.min(range.max, Math.max(range.min, v)), range.min, grid ?? step / 10);
    if (next !== value) onChange(next);
  }, []);

  const lastClick = useRef({ t: -1e9, x: 0, y: 0 });
  const onPointerDown = (e: RPointerEvent) => {
    if (live.current.disabled || e.button !== 0 || editing) return;
    // Double-click is detected here: preventDefault below suppresses the browser's own click counting.
    // Only a press that did not move counts as a click, so two quick drags never read as a double-click.
    const prev = lastClick.current;
    if (e.timeStamp - prev.t < 400 && Math.hypot(e.clientX - prev.x, e.clientY - prev.y) < 6) {
      lastClick.current.t = -1e9;
      const { defaultValue } = live.current;
      if (defaultValue !== undefined) emit(defaultValue);
      ref.current?.focus({ preventScroll: true });
      e.preventDefault();
      return;
    }
    e.currentTarget.setPointerCapture(e.pointerId);
    drag.current = { y: e.clientY, norm: toNorm(live.current.value, live.current.range), id: e.pointerId, x0: e.clientX, y0: e.clientY, moved: 0 };
    setDragging(true);
    actions.gesture(true);
    live.current.onGesture?.(true);
    ref.current?.focus({ preventScroll: true });
    e.preventDefault();
  };
  const onPointerMove = (e: RPointerEvent) => {
    const d = drag.current;
    if (!d || d.id !== e.pointerId) return;
    d.moved = Math.max(d.moved, Math.hypot(e.clientX - d.x0, e.clientY - d.y0));
    const fine = e.shiftKey || e.ctrlKey || e.metaKey;
    // re-anchor when the modifier changes mid-drag so the value does not jump
    emit(dragValue(d.norm, d.y - e.clientY, live.current.range, fine, live.current.span), fine ? live.current.step / 10 : live.current.step);
  };
  const end = (e: RPointerEvent) => {
    const d = drag.current;
    if (!d) return;
    if (e.type === "pointerup" && d.moved < 4) lastClick.current = { t: e.timeStamp, x: e.clientX, y: e.clientY };
    drag.current = null;
    setDragging(false);
    actions.gesture(false);
    live.current.onGesture?.(false);
    try { e.currentTarget.releasePointerCapture(e.pointerId); } catch { /* already released */ }
  };

  const win = useWin();
  // Shift/Ctrl pressed or released during a drag: restart the anchor from the current value
  useEffect(() => {
    if (!dragging) return;
    const rebase = (ev: KeyboardEvent | globalThis.KeyboardEvent) => {
      if (ev.key !== "Shift" && ev.key !== "Control" && ev.key !== "Meta") return;
      const d = drag.current;
      if (d) { d.norm = toNorm(live.current.value, live.current.range); d.y = lastY.current ?? d.y; }
    };
    win.addEventListener("keydown", rebase);
    win.addEventListener("keyup", rebase);
    return () => { win.removeEventListener("keydown", rebase); win.removeEventListener("keyup", rebase); };
  }, [dragging, win]);
  const lastY = useRef<number | null>(null);
  const trackY = (e: RPointerEvent) => { lastY.current = e.clientY; };

  const onContextMenu = (e: React.MouseEvent) => {
    if (live.current.disabled) return;
    e.preventDefault();
    setEditing(true);
  };
  const onKeyDown = (e: KeyboardEvent) => {
    const { value, range, step, defaultValue, disabled } = live.current;
    if (disabled) return;
    const mode = e.shiftKey ? "fine" : e.ctrlKey || e.metaKey ? "coarse" : "normal";
    let next: number | null = null;
    switch (e.key) {
      case "ArrowUp": case "ArrowRight": next = nudge(value, 1, range, step, mode); break;
      case "ArrowDown": case "ArrowLeft": next = nudge(value, -1, range, step, mode); break;
      case "PageUp": next = nudge(value, 1, range, step, "coarse"); break;
      case "PageDown": next = nudge(value, -1, range, step, "coarse"); break;
      case "Home": next = range.min; break;
      case "End": next = range.max; break;
      case "Backspace": case "Delete": if (defaultValue !== undefined) next = defaultValue; break;
      case "Enter": case "F2": e.preventDefault(); setEditing(true); return;
      default: return;
    }
    if (next !== null) { e.preventDefault(); emit(next); }
  };

  // wheel needs a non-passive listener to stop the page scrolling
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      const { value, range, step, disabled } = live.current;
      if (disabled || e.deltaY === 0) return;
      e.preventDefault();
      emit(nudge(value, e.deltaY < 0 ? 1 : -1, range, step, e.shiftKey || e.ctrlKey ? "fine" : "normal"));
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [emit]);

  return {
    ref, dragging, editing, setEditing,
    handlers: {
      onPointerDown, onPointerMove: (e: RPointerEvent) => { trackY(e); onPointerMove(e); }, onPointerUp: end, onPointerCancel: end,
      onContextMenu, onKeyDown,
    },
  };
}
