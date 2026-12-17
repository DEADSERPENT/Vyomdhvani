import { useId } from "react";
import { ReadoutEntry } from "./NumericEntry";
import { toNorm, type Range } from "./scales";
import { TOKENS } from "./tokens";
import { useAdjust } from "./useAdjust";

const SWEEP = TOKENS.knob.sweepDeg; // from 7:30 round to 4:30
const START = -SWEEP / 2;

const polar = (cx: number, cy: number, r: number, deg: number) => {
  const a = ((deg - 90) * Math.PI) / 180;
  return [cx + r * Math.cos(a), cy + r * Math.sin(a)] as const;
};
function arc(cx: number, cy: number, r: number, from: number, to: number) {
  if (Math.abs(to - from) < 0.01) return "";
  const [x0, y0] = polar(cx, cy, r, from);
  const [x1, y1] = polar(cx, cy, r, to);
  return `M${x0.toFixed(2)} ${y0.toFixed(2)}A${r} ${r} 0 ${Math.abs(to - from) > 180 ? 1 : 0} ${to > from ? 1 : 0} ${x1.toFixed(2)} ${y1.toFixed(2)}`;
}

export interface KnobProps {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  taper?: Range["taper"];
  defaultValue?: number;
  format?: (v: number) => string;
  onChange: (v: number) => void;
  /** Arc grows from the centre of travel (pan, balance, trims) rather than from the minimum. */
  bipolar?: boolean;
  /** Engineering unit and physical meaning shown in the tooltip. */
  hint?: string;
  size?: number;
  disabled?: boolean;
  /** Labels at the ends of the sweep, e.g. Dry / Wet. */
  endLabels?: [string, string];
  /** Tick marks around the scale (default 11). */
  ticks?: number;
  /** Label, dial and readout in one row, for a toolbar. */
  inline?: boolean;
}

/**
 * Control 01, rotary knob. A thin graduated scale, an active-value arc, a clear pointer and a numeric readout.
 * Drag vertically (Shift or Ctrl = fine), wheel, arrows, double-click to reset, right-click to type a value.
 */
export function Knob({
  label, value, min, max, step = 0.01, taper = "linear", defaultValue, format, onChange, bipolar, hint, size, disabled, endLabels, ticks = TOKENS.knob.ticks, inline,
}: KnobProps) {
  size ??= inline ? TOKENS.knob.sizeInline : TOKENS.knob.size;
  const range: Range = { min, max, taper };
  const show = (v: number) => (format ? format(v) : v.toFixed(step < 0.1 ? 2 : step < 1 ? 1 : 0));
  const { ref, dragging, editing, setEditing, handlers } = useAdjust({ value, range, step, defaultValue, disabled, onChange });
  const n = toNorm(value, range);
  const angle = START + n * SWEEP;
  const zero = bipolar ? START + SWEEP / 2 : START;
  const changed = defaultValue !== undefined && Math.abs(value - defaultValue) > 1e-9;
  const id = useId();

  const C = 32;
  const ticksOut = Array.from({ length: ticks }, (_, i) => START + (i / (ticks - 1)) * SWEEP);
  const [px, py] = polar(C, C, 17, angle);
  const [tx, ty] = polar(C, C, 7, angle);
  const defaultAngle = defaultValue !== undefined ? START + toNorm(defaultValue, range) * SWEEP : null;

  return (
    <div className={`knob inline-flex select-none items-center ${inline ? "flex-row gap-2" : "w-[var(--knob-w)] flex-col gap-0.5"} ${disabled ? "opacity-40" : ""}`} style={{ "--knob-w": `${Math.max(size + TOKENS.knob.columnExtra, TOKENS.knob.minColumn)}px` } as React.CSSProperties}>
      <span className={`label-b flex max-w-full justify-center text-center ${inline ? "" : "min-h-[26px] items-end"} !text-[10px] !leading-[1.15] !tracking-[0.1em]`} id={`${id}-l`}>{label}</span>
      <div
        ref={ref} role="slider" tabIndex={disabled ? -1 : 0} aria-labelledby={`${id}-l`} aria-orientation="vertical"
        aria-valuemin={min} aria-valuemax={max} aria-valuenow={Number(value.toFixed(4))} aria-valuetext={show(value)} aria-disabled={disabled || undefined}
        title={[hint, `Range ${show(min)} to ${show(max)}${taper === "log" ? ", logarithmic" : ""}.`, defaultValue !== undefined ? `Default ${show(defaultValue)}.` : "", "Drag up or down, Shift for fine, double-click to reset, right-click to type a value."].filter(Boolean).join(" ")}
        {...handlers}
        style={{ width: size, height: size, touchAction: "none" }}
        className={`knob-face relative shrink-0 rounded-full ${dragging ? "cursor-ns-resize" : "cursor-pointer"}`}
        data-dragging={dragging || undefined}
      >
        <svg viewBox="0 0 64 64" width={size} height={size} aria-hidden className="block overflow-visible">
          {/* graduated scale */}
          {ticksOut.map((a, i) => {
            const major = i === 0 || i === ticks - 1 || i === (ticks - 1) / 2;
            const [x0, y0] = polar(C, C, major ? 25.5 : 26.5, a);
            const [x1, y1] = polar(C, C, 29, a);
            return <line key={i} x1={x0} y1={y0} x2={x1} y2={y1} stroke="var(--color-rule-strong)" strokeWidth={major ? 1.2 : 0.8} />;
          })}
          {/* track and active arc */}
          <path d={arc(C, C, 22, START, START + SWEEP)} fill="none" stroke="var(--color-rule)" strokeWidth={2.4} strokeLinecap="butt" />
          <path d={arc(C, C, 22, Math.min(zero, angle), Math.max(zero, angle))} fill="none" stroke={disabled ? "var(--color-mute)" : "var(--color-signal)"} strokeWidth={2.4} strokeLinecap="butt" className="knob-arc" />
          {defaultAngle !== null && !bipolar && <circle cx={polar(C, C, 22, defaultAngle)[0]} cy={polar(C, C, 22, defaultAngle)[1]} r={1.3} fill="var(--color-bone-dim)" opacity={0.7} />}
          {/* cap */}
          <circle cx={C} cy={C} r={18} fill="url(#hw-knob-rim)" className="knob-cap" />
          <circle cx={C} cy={C} r={16.2} fill="url(#hw-knob)" stroke="#050504" strokeWidth={0.8} />
          <circle cx={C} cy={C} r={12.5} fill="none" stroke="rgb(255 255 255 / 0.07)" strokeWidth={3} strokeDasharray="1 1.45" />
          <path d={arc(C, C, 14.2, -80, -25)} fill="none" stroke="rgb(255 255 255 / 0.22)" strokeWidth={1} strokeLinecap="round" />
          <circle cx={C} cy={C} r={17} fill="none" stroke="var(--color-signal)" strokeWidth={1} opacity={dragging ? 0.9 : 0} className="knob-glow" />
          <line x1={tx} y1={ty} x2={px} y2={py} stroke="var(--color-bone)" strokeWidth={2.2} strokeLinecap="round" />
        </svg>
        {endLabels && (
          <>
            <span aria-hidden className="label absolute -bottom-[3px] left-[-6px] !text-[9px] !tracking-[0.08em]">{endLabels[0]}</span>
            <span aria-hidden className="label absolute -bottom-[3px] right-[-6px] !text-[9px] !tracking-[0.08em]">{endLabels[1]}</span>
          </>
        )}
      </div>
      <div className="flex min-h-[20px] items-center gap-1">
        <ReadoutEntry
          label={label} text={show(value)} shown={show(value)} editing={editing} min={min} max={max}
          onStart={() => setEditing(true)} onCancel={() => setEditing(false)}
          onCommit={(v) => { onChange(Math.min(max, Math.max(min, v))); setEditing(false); }}
        />
        {changed && !disabled && !editing && (
          <button type="button" aria-label={`Reset ${label} to ${show(defaultValue!)}`} title={`Reset to ${show(defaultValue!)}`} onClick={() => onChange(defaultValue!)}
            className="inline-flex h-[18px] w-[18px] cursor-pointer items-center justify-center border-0 bg-transparent p-0 text-[12px] leading-none text-mute hover:text-signal">↺</button>
        )}
      </div>
    </div>
  );
}
