export function fmtTime(secs: number, centis = true): string {
  if (!Number.isFinite(secs) || secs < 0) secs = 0;
  // Work in whole centiseconds: `(secs % 1) * 100` loses a hair of precision (3599.99 -> .98).
  const total = Math.floor(secs * 100 + 1e-6);
  const m = Math.floor(total / 6000);
  const s = Math.floor(total / 100) % 60;
  const base = `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
  return centis ? `${base}.${String(total % 100).padStart(2, "0")}` : base;
}

export function fmtDb(db: number, digits = 1): string {
  if (!Number.isFinite(db) || db <= -119) return "-inf";
  return `${db >= 0 ? "+" : ""}${db.toFixed(digits)}`;
}

export function fmtHz(hz: number): string {
  return hz >= 1000 ? `${(hz / 1000).toFixed(hz >= 10000 ? 1 : 2).replace(/\.?0+$/, "")}k` : `${Math.round(hz)}`;
}

export function fmtRate(hz: number): string {
  return `${(hz / 1000).toFixed(hz % 1000 === 0 ? 0 : 1)} kHz`;
}

export const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** Channel names for a layout string ("stereo" | "5.1" | "7.1"), in interleave order. */
export function channelNames(layout: string | null | undefined): string[] {
  switch (layout) {
    case "5.1": return ["FL", "FR", "FC", "LFE", "BL", "BR"];
    case "7.1": return ["FL", "FR", "FC", "LFE", "BL", "BR", "SL", "SR"];
    case "7.1.4": return ["FL", "FR", "FC", "LFE", "BL", "BR", "SL", "SR", "TFL", "TFR", "TBL", "TBR"];
    case "mono": return ["FC"];
    default: return ["FL", "FR"];
  }
}

export function layoutChannels(layout: string | null | undefined): number {
  return channelNames(layout).length;
}
