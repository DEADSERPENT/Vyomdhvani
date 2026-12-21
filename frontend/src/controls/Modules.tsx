import type { ReactNode } from "react";
import { GripVertical } from "lucide-react";
import { Knob, splitUnit } from "./Knob";
import { Led } from "../components/ui";
import type { BandKind } from "../services/types";

/** Eight-step level ladder: oxide, oxide, oxide, bone, bone, bone, amber, vermilion. Lit steps follow `level` (0..1). */
export function Ladder({ level, dim, className = "" }: { level: number; dim?: boolean; className?: string }) {
  const lit = Math.round(Math.max(0, Math.min(1, level)) * 10);
  const colours = ["#6fcdbf", "#6fcdbf", "#6fcdbf", "#6fcdbf", "#6fcdbf", "#6fcdbf", "#e9e4d8", "#f0b84a", "#ff5a36", "#ff5a36"];
  return (
    <span aria-hidden className={`inline-grid grid-flow-col gap-[2px] ${className}`}>
      {colours.map((c, i) => <i key={i} className="block h-[10px] w-[4px]" style={{ background: c, opacity: dim ? 0.14 : i < lit ? 1 : 0.2 }} />)}
    </span>
  );
}

/**
 * Signal chain module, rack unit (design book sheet 15). A plate with four screws, a slot number, a lamp, an engraved name over a
 * smoked-glass summary, a level ladder with its status word, and an IN / PASS key that bypasses the stage.
 */
export function ChainModule({
  number, name, summary, active, level, status, onToggle, className = "",
}: {
  number: string; name: string; summary: string; active: boolean; level?: number; status?: string; onToggle?: () => void; className?: string;
}) {
  return (
    <div className={`plate flex h-[56px] items-center gap-3 px-[22px] ${className}`}>
      <i aria-hidden className="screw tl" /><i aria-hidden className="screw bl" /><i aria-hidden className="screw tr" /><i aria-hidden className="screw br" />
      <span className="num w-[18px] text-[10px] text-faint">{number}</span>
      <span className="grid h-[24px] w-[24px] shrink-0 place-items-center rounded-full bg-well shadow-[0_0_0_1px_#070605]"><Led tone={active ? "r" : undefined} big /></span>
      <div className="min-w-0 flex-1">
        <div className="label-b text-[9px]">{name}</div>
        <div className={`well mt-1 truncate px-[10px] py-[5px] font-mono text-[11px] ${active ? "text-bone" : "text-mute"}`}>{summary}</div>
      </div>
      <div className="flex shrink-0 flex-col items-end gap-1">
        <Ladder level={level ?? 0.6} dim={!active} />
        <span className="label !text-[8px]">{status ?? (active ? "Active" : "Pass")}</span>
      </div>
      <button
        type="button" onClick={onToggle} aria-pressed={active} aria-label={`${name} ${active ? "in" : "bypassed"}`}
        className={`grid h-[36px] w-[34px] shrink-0 cursor-pointer place-items-center rounded-[2px] border font-mono text-[9px] tracking-[0.12em] ${active ? "border-signal-dim bg-signal-deep text-signal" : "border-rule-2 bg-panel text-mute"}`}
      >
        IN
      </button>
    </div>
  );
}

/** Chain item, selected or bypassed: a plain row with a drag handle, number, name and detail, a mini ladder and a lamp key. */
export function ChainItem({
  number, name, detail, active, selected, level, onSelect, onToggle, className = "",
}: {
  number: string; name: string; detail: string; active: boolean; selected?: boolean; level?: number; onSelect?: () => void; onToggle?: () => void; className?: string;
}) {
  return (
    <div className={`relative flex h-[68px] items-center gap-3 rounded-[3px] border px-3 ${selected ? "border-signal" : "border-rule-2"} bg-[linear-gradient(180deg,#26241f,#1e1c18)] ${active ? "" : "opacity-60"} ${className}`}>
      <button type="button" onClick={onSelect} aria-pressed={selected} className="flex min-w-0 flex-1 cursor-pointer items-center gap-3 border-0 bg-transparent p-0 text-left font-[inherit]">
        <GripVertical size={12} className="text-faint" aria-hidden />
        <span className="num text-[11px] text-faint">{number}</span>
        <span className="min-w-0">
          <span className="block truncate font-sans text-[16px] leading-tight text-bone">{name}</span>
          <span className="num block truncate text-[10.5px] text-mute">{detail}</span>
        </span>
      </button>
      <span className="flex flex-col items-end gap-2">
        <Ladder level={level ?? 0.5} dim={!active} className="scale-[0.8] origin-right" />
        <button type="button" onClick={onToggle} aria-pressed={active} aria-label={`${name} ${active ? "active" : "bypassed"}`} className="grid h-[22px] w-[30px] cursor-pointer place-items-center rounded-[2px] border border-rule-2 bg-[linear-gradient(180deg,#15140f,#1b1915)]">
          <Led tone={active ? "r" : undefined} />
        </button>
      </span>
    </div>
  );
}

/** A/B slot: a well with the slot letter in serif, an edited star, the detail line and a lamp. The selected slot is outlined. */
export function AbSlot({ slot, edited, detail, selected, onSelect, className = "" }: { slot: "A" | "B"; edited?: boolean; detail: string; selected?: boolean; onSelect?: () => void; className?: string }) {
  return (
    <button
      type="button" onClick={onSelect} aria-pressed={selected}
      className={`well relative flex h-[52px] min-w-0 flex-1 cursor-pointer flex-col justify-center px-3 text-left font-[inherit] ${selected ? "!border-signal" : ""} ${className}`}
    >
      <span className={`display text-[22px] leading-none ${selected ? "text-signal" : "text-bone"}`}>{slot}{edited ? "*" : ""}</span>
      <span className="num mt-1 truncate text-[10px] text-mute">{detail}</span>
      <Led tone={selected ? "r" : undefined} className="absolute top-2.5 right-3" />
    </button>
  );
}

/** Glass readout: engraved label over a smoked-glass window; colour carries state (bone normal, amber warning, oxide healthy). */
export function GlassReadout({ label, value, unit, tone, className = "" }: { label: string; value: ReactNode; unit?: string; tone?: "warn" | "ok" | "bad"; className?: string }) {
  const colour = tone === "warn" ? "text-amber" : tone === "ok" ? "text-oxide" : tone === "bad" ? "text-signal" : "text-bone";
  return (
    <div className={className}>
      <div className="label mb-1">{label}</div>
      <div className="well flex items-baseline gap-1.5 px-3 py-2">
        <span className={`num text-[22px] leading-none ${colour}`}>{value}</span>
        {unit && <span className="num text-[10px] text-mute">{unit}</span>}
      </div>
    </div>
  );
}

const KIND_SYMBOL: Record<BandKind, string> = { lowShelf: "M2 11h6l5-6h8", peaking: "M2 11h6q3-9 6 0h6", highShelf: "M2 5h8l5 6h6" };
const KIND_NAME: Record<BandKind, string> = { lowShelf: "Low shelf", peaking: "Bell", highShelf: "High shelf" };

/**
 * EQ band module, selected (design book sheet 15). A plate with the band number and filter glyph, the filter name, a large
 * frequency knob and a small gain knob, their readouts, a Q field and SOLO / BYP keys. The selected band is outlined in amber.
 */
export function EqBandModule({
  index, kind, freq, gainDb, q, enabled, selected = true, onFreq, onGain, onQ, onSolo, onToggle, className = "",
}: {
  index: number; kind: BandKind; freq: number; gainDb: number; q: number; enabled: boolean; selected?: boolean;
  onFreq: (hz: number) => void; onGain: (db: number) => void; onQ: (q: number) => void; onSolo?: () => void; onToggle?: (enabled: boolean) => void; className?: string;
}) {
  const hz = freq >= 1000 ? `${(freq / 1000).toFixed(2)}k` : `${Math.round(freq)}`;
  const tone = selected ? "amber" : "signal";
  return (
    <div className={`plate w-[134px] px-[11px] pt-[10px] pb-[11px] ${selected ? "!border-amber" : ""} ${className}`}>
      <div className="flex items-center justify-between">
        <span className={`num text-[12px] ${selected ? "text-amber" : "text-bone-dim"}`}>B{index + 1}</span>
        <svg width="26" height="14" viewBox="0 0 24 14" aria-hidden><path d={KIND_SYMBOL[kind]} fill="none" stroke={selected ? "#f0b84a" : "#a8a293"} strokeWidth="1.4" /></svg>
        <Led tone={enabled ? "r" : undefined} />
      </div>
      <div className="label mt-1.5">{KIND_NAME[kind]}</div>
      <div className="-mx-2 -mt-0.5 flex items-center justify-center">
        <div className={selected ? "is-focus" : ""}><Knob bare tone={tone} label="Frequency" value={freq} min={20} max={20000} step={1} taper="log" defaultValue={1000} onChange={onFreq} size={44} disabled={!enabled} /></div>
        <div className="-ml-4"><Knob bare bipolar tone={tone} label="Gain" value={gainDb} min={-24} max={24} step={0.1} defaultValue={0} onChange={onGain} size={30} disabled={!enabled} /></div>
      </div>
      <div className="-mt-1 flex items-baseline justify-between">
        <span className="num text-[12px] text-bone">{hz}<span className="ml-1 text-[8px] text-faint">Hz</span></span>
        <span className={`num text-[12px] ${gainDb === 0 ? "text-bone" : "text-amber"}`}>{`${gainDb >= 0 ? "+" : "−"}${Math.abs(gainDb).toFixed(1)}`}<span className="ml-1 text-[8px] text-faint">dB</span></span>
      </div>
      <div className="mt-1.5 flex items-center gap-3">
        <span className="label">Q</span>
        <input aria-label="Q" className="field num !h-[30px] flex-1 !text-right !text-[14px]" value={q.toFixed(2)} onChange={(e) => { const v = parseFloat(e.target.value); if (Number.isFinite(v)) onQ(v); }} />
      </div>
      <div className="mt-1.5 grid grid-cols-2 gap-1.5">
        <button type="button" className="btn !h-[26px] !px-0 !text-[9px]" onClick={onSolo}>Solo</button>
        <button type="button" className="btn !h-[26px] !px-0 !text-[9px]" aria-pressed={!enabled} onClick={() => onToggle?.(!enabled)}>Byp</button>
      </div>
    </div>
  );
}

/** Delivery check row: lamp, check name, measured value, and a verdict word (colour is never alone). */
export function CheckRow({ name, value, verdict, className = "" }: { name: string; value: string; verdict: "pass" | "review" | "fail"; className?: string }) {
  const tone = verdict === "pass" ? "g" : verdict === "review" ? "a" : "r";
  const colour = verdict === "pass" ? "text-oxide" : verdict === "review" ? "text-amber" : "text-signal";
  return (
    <div className={`grid h-[40px] grid-cols-[14px_minmax(0,1fr)_auto_64px] items-center gap-3 border-b border-[#201e1a] last:border-b-0 ${className}`}>
      <Led tone={tone} big />
      <span className="truncate font-sans text-[14px] text-bone">{name}</span>
      <span className="num text-[12px] text-bone">{value}</span>
      <span className={`num text-right text-[9.5px] tracking-[0.16em] uppercase ${colour}`}>{verdict}</span>
    </div>
  );
}

/** Speaker badge: two lines, the name and then the level or angle. Default and selected. */
export function SpeakerBadge({ name, detail, selected, onClick, className = "" }: { name: string; detail: string; selected?: boolean; onClick?: () => void; className?: string }) {
  const [num, unit] = splitUnit(detail);
  return (
    <button
      type="button" onClick={onClick} aria-pressed={selected}
      className={`inline-flex min-w-[56px] cursor-pointer flex-col items-center justify-center gap-0.5 rounded-[2px] border px-2.5 py-1 font-mono ${selected ? "border-signal bg-signal-deep" : "border-rule-strong bg-well"} ${className}`}
    >
      <span className="text-[10px] font-semibold text-bone">{name}</span>
      <span className="text-[9px] text-bone-dim">{unit ? `${num} ${unit}` : num}</span>
    </button>
  );
}
