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

/** "+2.5 dB" -> ["+2.5", "dB"]: the number is read at a glance, the unit sits beside it in faint mono. */
export function splitUnit(text: string): [string, string] {
  const m = /^([+\-−]?[\d.,]+k?)\s*(\S.*)?$/.exec(text.trim());
  return m ? [m[1], m[2] ?? ""] : [text, ""];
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
  /** Diameter of the dial, px. Design sizes: S 38, M 48, L 58, XL 72; the default is 56. */
  size?: number;
  disabled?: boolean;
  /** Labels at the ends of the sweep, e.g. Dry / Wet. */
  endLabels?: [string, string];
  /** Tick marks around the scale (default 11). */
  ticks?: number;
  /** Label, dial and readout in one row, for a toolbar. */
  inline?: boolean;
  /** Dial only: the host draws its own readout and label (an EQ band module). */
  bare?: boolean;
  /** Arc colour: vermilion by default, amber for a selected EQ band. */
  tone?: "signal" | "amber";
}

/**
 * Control 01, rotary knob (design book sheet 15). A graduated scale, an active-value arc, a knurled anodised cap with a
 * pointer, and a mono readout with its unit. Drag vertically (Shift or Ctrl = fine), wheel, arrows, double-click to reset,
 * right-click to type a value. Focus is a 2 px amber ring outside a 2 px gap.
 */
export function Knob({
  label, value, min, max, step = 0.01, taper = "linear", defaultValue, format, onChange, bipolar, hint, size, disabled, endLabels, ticks = TOKENS.knob.ticks, inline, bare, tone = "signal",
}: KnobProps) {
  size ??= inline ? TOKENS.knob.sizeInline : TOKENS.knob.size;
  const range: Range = { min, max, taper };
  const show = (v: number) => (format ? format(v) : v.toFixed(step < 0.1 ? 2 : step < 1 ? 1 : 0));
  const { ref, dragging, editing, setEditing, handlers } = useAdjust({ value, range, step, defaultValue, disabled, onChange });
  const n = toNorm(value, range);
  const angle = START + n * SWEEP;
  const zero = bipolar ? 0 : START;
  const changed = defaultValue !== undefined && Math.abs(value - defaultValue) > 1e-9;
  const id = useId();

  const r = size / 2;
  const pad = inline ? 9 : 13;
  const box = size + pad * 2;
  const c = box / 2;
  const ticksOut = Array.from({ length: ticks }, (_, i) => START + (i / (ticks - 1)) * SWEEP);
  const [tx, ty] = polar(c, c, size * 0.125, angle);
  const [px, py] = polar(c, c, size * 0.43, angle);
  const text = show(value);
  const [num, unit] = splitUnit(text);
  const gid = `${id}-g`.replace(/:/g, "");

  return (
    <div className={`knob inline-flex select-none items-center ${inline ? "flex-row gap-2" : "flex-col gap-0.5"} ${disabled ? "opacity-100" : ""}`} style={inline ? undefined : { width: Math.max(box + 4, TOKENS.knob.minColumn - 2) }}>
      {inline && <span className="label !text-[8px]" id={`${id}-l`}>{label}</span>}
      <div
        ref={ref} role="slider" tabIndex={disabled ? -1 : 0} aria-labelledby={`${id}-l`} aria-orientation="vertical"
        aria-valuemin={min} aria-valuemax={max} aria-valuenow={Number(value.toFixed(4))} aria-valuetext={text} aria-disabled={disabled || undefined}
        title={[hint, `Range ${show(min)} to ${show(max)}${taper === "log" ? ", logarithmic" : ""}.`, defaultValue !== undefined ? `Default ${show(defaultValue)}.` : "", "Drag up or down, Shift for fine, double-click to reset, right-click to type a value."].filter(Boolean).join(" ")}
        {...handlers}
        style={{ width: box, height: box, margin: inline ? -pad + 2 : 0, touchAction: "none" }}
        className={`knob-face relative shrink-0 ${disabled ? "cursor-not-allowed" : dragging ? "cursor-ns-resize" : "cursor-pointer"}`}
        data-dragging={dragging || undefined}
      >
        <svg viewBox={`0 0 ${box} ${box}`} width={box} height={box} aria-hidden className="block overflow-visible">
          <defs>
            <radialGradient id={`${gid}c`} cx="40%" cy="32%" r="75%"><stop offset="0" stopColor="#4a463f" /><stop offset=".55" stopColor="#25231f" /><stop offset="1" stopColor="#151411" /></radialGradient>
            <linearGradient id={`${gid}r`} x1="0" y1="0" x2="0" y2="1"><stop offset="0" stopColor="#6c665b" /><stop offset="1" stopColor="#1c1a16" /></linearGradient>
          </defs>
          {/* graduated scale: 11 ticks, the ends and the middle longer */}
          {ticksOut.map((a, i) => {
            const major = i === 0 || i === ticks - 1 || i === (ticks - 1) / 2;
            const [x0, y0] = polar(c, c, r + 4, a);
            const [x1, y1] = polar(c, c, r + (major ? 9 : 7), a);
            return <line key={i} x1={x0} y1={y0} x2={x1} y2={y1} stroke={major ? "#8c8576" : "#5f5a50"} strokeWidth={major ? 1.2 : 0.8} />;
          })}
          {/* active-value arc */}
          <path d={arc(c, c, r + 2, Math.min(zero, angle), Math.max(zero, angle))} fill="none" stroke={disabled ? "#5f5a50" : `var(--color-${tone})`} strokeWidth={2} strokeLinecap="butt" className="knob-arc" />
          {/* anodised cap: rim, body, knurl, inner cap, pointer */}
          <circle cx={c} cy={c} r={r} fill={`url(#${gid}r)`} />
          <circle cx={c} cy={c} r={r - 2.5} fill={`url(#${gid}c)`} stroke="#0a0908" strokeWidth={1} className="knob-cap" />
          {Array.from({ length: 24 }, (_, i) => {
            const a = (i / 24) * Math.PI * 2;
            return <line key={i} x1={c + Math.cos(a) * (r - 3)} y1={c + Math.sin(a) * (r - 3)} x2={c + Math.cos(a) * (r - 1)} y2={c + Math.sin(a) * (r - 1)} stroke="#0c0b09" strokeWidth={1} />;
          })}
          <circle cx={c} cy={c} r={size * 0.31} fill="#1b1a16" stroke="#36332d" strokeWidth={0.8} />
          <line x1={tx} y1={ty} x2={px} y2={py} stroke={disabled ? "#5f5a50" : "var(--color-bone)"} strokeWidth={2} strokeLinecap="round" />
          {bipolar && <path d={`M${c - 3} -0.7L${c + 3} -0.7L${c} 4.1Z`} fill="#e9e4d8" />}
          <circle cx={c} cy={c} r={c - 1.5} fill="none" stroke="var(--color-amber)" strokeWidth={2} className="knob-focus" />
        </svg>
        {endLabels && (
          <>
            <span aria-hidden className="label absolute bottom-[1px] left-[-6px] !text-[7.5px] !tracking-[0.08em]">{endLabels[0]}</span>
            <span aria-hidden className="label absolute right-[-6px] bottom-[1px] !text-[7.5px] !tracking-[0.08em]">{endLabels[1]}</span>
          </>
        )}
      </div>
      {!bare && <div className="flex min-h-[16px] items-baseline gap-1">
        <ReadoutEntry
          label={label} text={text} shown={text} editing={editing} min={min} max={max}
          onStart={() => setEditing(true)} onCancel={() => setEditing(false)}
          onCommit={(v) => { onChange(Math.min(max, Math.max(min, v))); setEditing(false); }}
          disabled={disabled}
        >
          <span className={`num text-[10.5px] ${disabled ? "text-faint" : "text-bone"}`}>{num}</span>
          {unit && <span className="num text-[8px] text-faint">{" "}{unit}</span>}
        </ReadoutEntry>
        {changed && !disabled && !editing && (
          <button type="button" aria-label={`Reset ${label} to ${show(defaultValue!)}`} title={`Reset to ${show(defaultValue!)}`} onClick={() => onChange(defaultValue!)}
            className="reset-glyph inline-flex h-[16px] w-[16px] cursor-pointer items-center justify-center border-0 bg-transparent p-0 text-[11px] leading-none text-mute hover:text-signal">↺</button>
        )}
      </div>}
      {!inline && !bare && <span className="label !text-[8px] !tracking-[0.16em] text-center" id={`${id}-l`}>{label}</span>}
    </div>
  );
}
