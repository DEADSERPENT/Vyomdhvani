import { Knob } from "./Knob";
import { TOKENS } from "./tokens";
import type { Band, BandKind } from "../services/types";

/**
 * Control 05, bypass switch. A compact hardware-style button with an LED. `active` means the stage is processing;
 * off means bypassed and the settings are kept. One look for every effect, EQ band, graph node and dynamics stage.
 */
export function BypassSwitch({
  stage, active, onChange, label, disabled, hint, size = "md",
}: {
  stage: string; active: boolean; onChange: (active: boolean) => void; label?: string; disabled?: boolean; hint?: string; size?: "sm" | "md";
}) {
  const h = size === "sm" ? TOKENS.switch.heightSmall : TOKENS.switch.height;
  return (
    <button
      type="button" role="switch" aria-checked={active} aria-label={`${stage} ${active ? "active" : "bypassed"}`} disabled={disabled}
      title={hint ?? (active ? `${stage} is processing. Click to bypass; settings are kept.` : `${stage} is bypassed. Click to engage.`)}
      onClick={() => onChange(!active)}
      className="bypass-switch inline-flex shrink-0 cursor-pointer items-center gap-[6px] border-0 bg-transparent p-0 font-[inherit] disabled:cursor-not-allowed disabled:opacity-35"
    >
      <span
        aria-hidden style={{ height: h }}
        className={`grid w-[30px] place-items-center rounded-[2px] border border-[#3a362f] ${active ? "bg-[linear-gradient(180deg,#2c2a25,#1c1a17)]" : "bg-[linear-gradient(180deg,#15140f,#1b1915)]"}`}
      >
        <span className={`led ${active ? "led-r" : ""}`} />
      </span>
      <span className="num text-[8px] tracking-[0.16em] text-mute uppercase">{label ?? "Byp"}</span>
    </button>
  );
}

/**
 * Control 13, wet/dry. A rotary blend with clearly labelled Dry and Wet endpoints, shown as a percentage because
 * the blend is a ratio, not a physical unit. `value` is 0 (all dry) to 1 (all wet).
 */
export function WetDry({
  value, onChange, defaultValue = 0.5, label = "Mix", disabled, size, hint,
}: {
  value: number; onChange: (v: number) => void; defaultValue?: number; label?: string; disabled?: boolean; size?: number; hint?: string;
}) {
  return (
    <Knob
      label={label} value={value} min={0} max={1} step={0.01} defaultValue={defaultValue} onChange={onChange} disabled={disabled} size={size} endLabels={["Dry", "Wet"]}
      format={(v) => `${Math.round(v * 100)} %`} hint={hint ?? "Blend: 0 % is the unprocessed signal, 100 % is fully processed."}
    />
  );
}

const KIND_SYMBOL: Record<BandKind, string> = { lowShelf: "M3 11h4l4-6h6", peaking: "M2 11h5q3-9 6 0h5", highShelf: "M3 5h6l4 6h4" };
const KIND_NAME: Record<BandKind, string> = { lowShelf: "low shelf", peaking: "bell", highShelf: "high shelf" };

/**
 * Control 09, EQ band selector. A row of numbered bands: click to select, the lamp toggles the band on or off,
 * double-click resets it, and the small glyph shows the filter type. Selection is shared with the response graph.
 */
export function EqBandSelector({
  bands, selected, onSelect, onToggle, onReset,
}: {
  bands: Band[]; selected: number | null; onSelect: (i: number) => void; onToggle: (i: number, enabled: boolean) => void; onReset: (i: number) => void;
}) {
  return (
    <div role="radiogroup" aria-label="EQ band" className="flex flex-wrap items-stretch gap-1.5">
      {bands.map((b, i) => {
        const on = b.enabled !== false;
        const sel = i === selected;
        const touched = Math.abs(b.gainDb) > 1e-6;
        return (
          <div key={i} className={`flex items-stretch rounded-[2px] border bg-[linear-gradient(180deg,#26241f,#1e1c18)] transition-colors ${sel ? "border-signal" : "border-rule-2"} ${on ? "" : "opacity-60"}`}>
            <button
              type="button" role="radio" aria-checked={sel} aria-label={`Band ${i + 1}, ${KIND_NAME[b.kind]}, ${Math.round(b.freq)} Hz, ${b.gainDb.toFixed(1)} dB${on ? "" : ", bypassed"}`}
              title={`Band ${i + 1}: ${KIND_NAME[b.kind]}. Click to select, double-click to reset.`}
              onClick={() => onSelect(i)} onDoubleClick={() => onReset(i)}
              className="flex h-[30px] cursor-pointer items-center gap-1.5 border-0 bg-transparent pl-2 pr-1.5 font-[inherit] text-bone"
            >
              <span className={`num text-[12px] ${sel ? "text-signal" : "text-bone-dim"}`}>{i + 1}</span>
              <svg width={20} height={14} viewBox="0 0 20 14" aria-hidden><path d={KIND_SYMBOL[b.kind]} fill="none" stroke={on ? (touched ? "var(--color-signal)" : "var(--color-bone-dim)") : "var(--color-mute)"} strokeWidth={1.4} /></svg>
            </button>
            <button
              type="button" aria-pressed={on} aria-label={`Band ${i + 1} ${on ? "on, bypass" : "bypassed, engage"}`} title={on ? "Click to bypass this band" : "Bypassed: click to engage"}
              onClick={() => onToggle(i, !on)}
              className="grid w-[24px] cursor-pointer place-items-center border-0 border-l border-rule-2 bg-transparent p-0"
            >
              <span aria-hidden className={`led ${on ? "led-r" : ""}`} />
            </button>
          </div>
        );
      })}
    </div>
  );
}
