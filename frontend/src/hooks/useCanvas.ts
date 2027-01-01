import { useEffect, useRef } from "react";
import { useDpr } from "./useDpr";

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
  const screen = useDpr();

  useEffect(() => {
    const cv = ref.current;
    const ctx = cv?.getContext("2d");
    if (!cv || !ctx) return;
    let raf = 0;
    let w = 0;
    let h = 0;
    const paint = (t = performance.now()) => {
      ctx.clearRect(0, 0, w, h);
      drawRef.current(ctx, w, h, t);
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
    const loop = (t: number) => {
      paint(t);
      raf = requestAnimationFrame(loop);
    };
    const ro = new ResizeObserver(resize);
    ro.observe(cv);
    resize();
    if (continuous) raf = requestAnimationFrame(loop);
    else paint();
    return () => {
      cancelAnimationFrame(raf);
      ro.disconnect();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [continuous, screen, ...deps]);

  return ref;
}
