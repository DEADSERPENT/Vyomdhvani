// React wrapper for the Star Dust backdrop of the empty Bench (design book: vyomdhvani-bench-stardust).
import { useEffect, useRef } from "react";
import { useDpr } from "../hooks/useDpr";
import { createStarDust, type StarDust, type StarDustOptions } from "./bench-stardust.js";

type Props = StarDustOptions & {
  className?: string;
  paused?: boolean;
  /** Draw one still frame and do not animate (the app's Reduced motion setting). */
  still?: boolean;
};

// density 0.75 keeps the figures full while costing about a quarter of one core's main thread at 24 fps
export default function BenchStarDust({ className, paused = false, still = false, level, density = 0.75, ...options }: Props) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const dustRef = useRef<StarDust | null>(null);

  // create once; options are read at creation time
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    let dust: StarDust;
    try {
      dust = createStarDust(canvas, { density, ...options, ...(level !== undefined ? { level } : {}) });
    } catch {
      return; // no 2D canvas here: the empty state simply has no backdrop
    }
    dustRef.current = dust;
    if (still) { dust.resize(); dust.renderAt(2.6); }
    else if (!paused) dust.start();
    return () => { dust.destroy(); dustRef.current = null; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [still]);

  useEffect(() => { const d = dustRef.current; if (!d || still) return; paused ? d.stop() : d.start(); }, [paused, still]);
  // a screen with another scale: drawn again at its own sharpness
  const dpr = useDpr();
  useEffect(() => { const d = dustRef.current; if (!d) return; d.resize(); if (still) d.renderAt(2.6); }, [dpr, still]);
  useEffect(() => { if (level !== undefined) dustRef.current?.setLevel(level); }, [level]);

  return <canvas ref={canvasRef} className={className} aria-hidden="true" style={{ display: "block", width: "100%", height: "100%" }} />;
}
