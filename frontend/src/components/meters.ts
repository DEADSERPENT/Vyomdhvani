import { useCallback, useEffect, useRef } from "react";
import { FADER_MAX_DB, FADER_MIN_DB, faderScale } from "../controls/scales";
import { useStore } from "../lib/store";
import { bridge } from "../services/audioBridge";

/** Meter range, dB: the bottom of the ladder to just above full scale. */
export const M_MIN = -60, M_MAX = 6;
export const pct = (db: number) => Math.max(0, Math.min(100, ((db - M_MIN) / (M_MAX - M_MIN)) * 100));
const fader = faderScale(FADER_MIN_DB, FADER_MAX_DB);
/** On a strip the ladder shares the fader's scale, so 0 on the scale is 0 on the ladder; the bridge has an even one. */
const onFader = (db: number) => (db <= M_MIN ? 0 : Math.max(0, Math.min(100, fader.pos(db) * 100)));
const toDb = (lin: number) => (lin > 1e-6 ? 20 * Math.log10(lin) : -120);
const text = (db: number) => (db <= M_MIN ? "−∞" : `${db > 0 ? "+" : "−"}${Math.abs(db).toFixed(1)}`);

/**
 * Puts an element under the meters' control. The key says what it shows: `<level>` a ladder, where a level is a track's id or its
 * `:l` or `:r` side; `<id>:txt` the held peak; `<id>:max` the highest peak since it was cleared, and `<id>:over` only whether that passed full scale; `<id>:gr`, `<id>:gate` and `<id>:rack.<effect>` how much
 * the strip turns the track down. The same thing shown in a second place takes a prefix: `bridge|<key>`.
 */
export type Register = (key: string, el: HTMLElement | null) => void;

/** The mixer's meters: one poll of the engine that writes straight to the elements, so nothing re-renders at 25 Hz. */
export function useMeters(): { register: Register; clear: (id?: string) => void } {
  const els = useRef(new Map<string, HTMLElement>());
  const top = useRef(new Map<string, number>());
  const playing = useStore((s) => s.status?.state === "playing");
  const register = useCallback<Register>((key, el) => { if (el) els.current.set(key, el); else els.current.delete(key); }, []);
  const clear = useCallback((id?: string) => { if (id) top.current.delete(id); else top.current.clear(); }, []);

  useEffect(() => {
    // per level: a fast attack, a steady fall and a held peak
    const st = new Map<string, { lvl: number; pk: number; at: number }>();
    let alive = true;
    let busy = false;
    const tick = async () => {
      if (busy || !alive) return;
      busy = true;
      const lin = playing ? await bridge.studioLevels().catch(() => ({} as Record<string, number>)) : {};
      busy = false;
      if (!alive) return;
      const now = performance.now();
      const stepped = new Set<string>();
      const level = (id: string) => {
        const s = st.get(id) ?? { lvl: M_MIN, pk: M_MIN, at: 0 };
        if (stepped.has(id)) return s;
        stepped.add(id);
        const db = toDb(lin[id] ?? 0);
        s.lvl = db > s.lvl ? db : Math.max(M_MIN, s.lvl - 1.6);
        if (db >= s.pk) { s.pk = db; s.at = now; } else if (now - s.at > 1400) s.pk = Math.max(M_MIN, s.pk - 0.8);
        st.set(id, s);
        if (db > (top.current.get(id) ?? M_MIN)) top.current.set(id, db);
        return s;
      };
      for (const [place, el] of els.current) {
        const key = place.slice(place.indexOf("|") + 1);
        if (key.endsWith(":gr") || key.endsWith(":gate") || key.includes(":rack.")) { const r = lin[key] ?? 0; el.textContent = r > 0.05 ? `−${r.toFixed(1)} dB` : ""; }
        else if (key.endsWith(":txt")) el.textContent = text(level(key.slice(0, -4)).pk);
        else if (key.endsWith(":max") || key.endsWith(":over")) {
          const id = key.slice(0, key.lastIndexOf(":"));
          level(id);
          const m = top.current.get(id) ?? M_MIN;
          if (key.endsWith(":max")) el.textContent = text(m);
          el.dataset.over = m > 0 ? "true" : "false";
        } else {
          const s = level(key);
          const y = place.startsWith("br|") ? pct : onFader;
          el.style.setProperty("--lvl", `${y(s.lvl)}%`);
          el.style.setProperty("--pk", `${y(s.pk)}%`);
          el.style.setProperty("--warm", `${y(-12)}%`);
          el.style.setProperty("--hot", `${y(-3)}%`);
          el.dataset.clip = s.pk > 0 ? "true" : "false";
        }
      }
    };
    const timer = window.setInterval(() => void tick(), 40);
    return () => { alive = false; window.clearInterval(timer); };
  }, [playing]);

  return { register, clear };
}
