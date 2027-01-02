import { useEffect, useRef } from "react";
import { useDpr } from "./useDpr";
import { useWin } from "./useWin";

type Draw = (ctx: CanvasRenderingContext2D, w: number, h: number, t: number) => void;

/**
 * HiDPI canvas that redraws on resize and whenever `deps` change. With `continuous` it runs a
 * requestAnimationFrame loop instead (meters, playheads) and reads live data inside `draw`
 * rather than through React state.
 */
export function useCanvas(draw: Draw, deps: unknown[], continuous = false) {
  const ref = useRef<HTMLCanvasElement>(null);
  const drawRef = useRef(draw);
  drawRef.current = draw;
  const win = useWin();
  const screen = useDpr();

  useEffect(() => {
    const cv = ref.current;
    const ctx = cv?.getContext("2d");
    if (!cv || !ctx) return;
    let raf = 0;
    let w = 0;
    let h = 0;
    // always this clock: the time a frame is given counts from when its own window opened, which is later for the second screen
    const paint = () => {
      ctx.clearRect(0, 0, w, h);
      drawRef.current(ctx, w, h, performance.now());
    };
    const resize = () => {
      const r = cv.getBoundingClientRect();
      const dpr = Math.min(screen, 2);
      w = r.width;
      h = r.height;
      cv.width = Math.max(1, Math.round(w * dpr));
      cv.height = Math.max(1, Math.round(h * dpr));
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      if (!continuous) paint();
    };
    const loop = () => {
      paint();
      raf = win.requestAnimationFrame(loop);
    };
    const ro = new win.ResizeObserver(resize);
    ro.observe(cv);
    resize();
    if (continuous) raf = win.requestAnimationFrame(loop);
    else paint();
    return () => {
      win.cancelAnimationFrame(raf);
      ro.disconnect();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [continuous, screen, win, ...deps]);

  return ref;
}
