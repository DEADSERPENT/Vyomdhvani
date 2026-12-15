import { useEffect, useRef, useState } from "react";

/** Call `fn` every `ms` while `enabled`, keeping the latest result. A slow call never overlaps the next. */
export function usePoll<T>(fn: () => Promise<T>, ms: number, enabled = true): T | null {
  const [value, setValue] = useState<T | null>(null);
  const latest = useRef(fn);
  latest.current = fn;
  useEffect(() => {
    if (!enabled) return;
    let live = true;
    let timer: number | undefined;
    const tick = async () => {
      try {
        const v = await latest.current();
        if (live) setValue(v);
      } catch {
        /* the engine may not be running yet; try again */
      }
      if (live) timer = window.setTimeout(tick, ms);
    };
    void tick();
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [ms, enabled]);
  return value;
}
