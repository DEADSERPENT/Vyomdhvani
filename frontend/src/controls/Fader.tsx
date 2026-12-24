import { useId } from "react";
import { splitUnit } from "./Knob";
import { ReadoutEntry } from "./NumericEntry";
import { FADER_MAX_DB, FADER_MIN_DB, faderScale, type Range } from "./scales";
import { TOKENS } from "./tokens";
import { useAdjust } from "./useAdjust";

const fmtDbVal = (v: number) => (!Number.isFinite(v) || v <= FADER_MIN_DB ? "−∞ dB" : `${v > 0 ? "+" : v < 0 ? "−" : ""}${Math.abs(v).toFixed(1)} dB`);

/** Size of the scale's numbers. Set as a style: `.num` has a size of its own, and it wins over an SVG fontSize attribute. */
const SCALE_PX = 9;

/**
 * Control 02, linear fader (design book sheet 15). Console-style dB law (most travel around 0 dB), a calibrated scale on both
 * sides of a smoked slot, a machined cap with a vermilion reference line, an exact dB readout and optional peak indication.
 * `value` is in dB. Drag, Shift/Ctrl for fine, double-click to reset, arrows, right-click or click the readout to type.
 */
export function Fader({
  label, value, onChange, defaultValue = 0, min = FADER_MIN_DB, max = FADER_MAX_DB, height = TOKENS.fader.height, disabled, peakDb, hint,
}: {
  label: string; value: number; onChange: (db: number) => void; defaultValue?: number; min?: number; max?: number;
  height?: number; disabled?: boolean; /** live peak beside the scale, dBFS */ peakDb?: number; hint?: string;
}) {
  const id = useId();
  const gid = `${id}-f`.replace(/:/g, "");
  const scale = faderScale(min, max);
  const faderPos = scale.pos;
  // the drag works in fader travel, not in dB, so it feels linear under the finger
  const pos = faderPos(value);
  const posRange: Range = { min: 0, max: 1 };
  const { ref, dragging, editing, setEditing, handlers } = useAdjust({
    value: pos, range: posRange, step: 0.002, defaultValue: faderPos(defaultValue), disabled, span: height,
    onChange: (p) => onChange(Math.min(max, Math.max(min, p <= 0.0005 && min <= FADER_MIN_DB ? FADER_MIN_DB : Math.round(scale.db(p) * 10) / 10))),
  });
  // arrows step 0.5 dB rather than 1 % of travel
  const onKeyDown = (e: React.KeyboardEvent) => {
    if (disabled) return;
    const step = e.shiftKey ? 0.1 : e.ctrlKey || e.metaKey ? 3 : 0.5;
    if (e.key === "ArrowUp" || e.key === "ArrowRight" || e.key === "ArrowDown" || e.key === "ArrowLeft") {
      e.preventDefault();
      const dir = e.key === "ArrowUp" || e.key === "ArrowRight" ? 1 : -1;
      const base = Number.isFinite(value) && value > FADER_MIN_DB ? value : min;
      onChange(Math.min(max, Math.max(min, Math.round((base + dir * step) * 10) / 10)));
      return;
    }
    handlers.onKeyDown(e);
  };

  const W = TOKENS.fader.width; // 72
  const H = height + 20;
  const cx = W / 2; // the slot sits on the centre line
  const capW = 34;
  const capH = height >= 190 ? 34 : 28;
  const top = 10, bot = H - 10;
  const y = (db: number) => top + (1 - faderPos(db)) * (bot - top);
  const cy = Math.min(bot - capH / 2 + 10, Math.max(top + capH / 2 - 10, y(value)));
  const peakY = peakDb !== undefined && Number.isFinite(peakDb) ? y(Math.max(min, Math.min(max, peakDb))) : null;
  const changed = Math.abs(value - defaultValue) > 1e-9;
  const minors = Array.from({ length: 25 }, (_, i) => top + (i / 24) * (bot - top));
  // every mark keeps its line; the numbers that would run into another one are left out, the least needed first
  const numbered: number[] = min <= -60 ? [bot] : [];
  const named = new Set<number>();
  for (const t of [0, 6, -12, -24, -48, -6, ...scale.ticks]) {
    if (!scale.ticks.includes(t) || named.has(t) || numbered.some((q) => Math.abs(q - y(t)) < SCALE_PX + 1)) continue;
    named.add(t); numbered.push(y(t));
  }
  const text = fmtDbVal(value);
  const [num, unit] = splitUnit(text);
  const col = disabled ? "#5f5a50" : "#e9e4d8";

  return (
    <div className="fader inline-flex select-none flex-col items-center gap-0.5" style={{ width: W + 8 }}>
      <div
        ref={ref} role="slider" tabIndex={disabled ? -1 : 0} aria-labelledby={`${id}-l`} aria-orientation="vertical"
        aria-valuemin={min} aria-valuemax={max} aria-valuenow={Number.isFinite(value) ? Number(value.toFixed(2)) : min} aria-valuetext={text} aria-disabled={disabled || undefined}
        title={[hint, `Range ${fmtDbVal(min)} to ${fmtDbVal(max)}. Default ${fmtDbVal(defaultValue)}.`, "Drag, Shift for fine, double-click to reset, right-click to type a value."].filter(Boolean).join(" ")}
        {...handlers} onKeyDown={onKeyDown}
        style={{ width: W, height: H, touchAction: "none" }}
        className={`fader-face relative shrink-0 ${disabled ? "cursor-not-allowed" : dragging ? "cursor-ns-resize" : "cursor-pointer"}`} data-dragging={dragging || undefined}
      >
        <svg width={W} height={H} aria-hidden className="absolute inset-0 block overflow-visible">
          <defs>
            <linearGradient id={`${gid}t`} x1="0" y1="0" x2="1" y2="0"><stop offset="0" stopColor="#000" /><stop offset=".5" stopColor="#0d0c0a" /><stop offset="1" stopColor="#000" /></linearGradient>
            <linearGradient id={`${gid}c`} x1="0" y1="0" x2="0" y2="1">
              <stop offset="0" stopColor="#e4ded2" /><stop offset=".12" stopColor="#b7b1a5" /><stop offset=".46" stopColor="#8d877c" /><stop offset=".5" stopColor="#2f2c27" />
              <stop offset=".54" stopColor="#8d877c" /><stop offset=".88" stopColor="#b7b1a5" /><stop offset="1" stopColor="#7d786d" />
            </linearGradient>
          </defs>
          {/* smoked slot */}
          <rect x={cx - 4} y={top - 4} width={8} height={bot - top + 8} rx={4} fill={`url(#${gid}t)`} stroke="#2c2924" />
          <line x1={cx} x2={cx} y1={top} y2={bot} stroke="#1d1b17" strokeWidth={1} />
          {/* minor graduations, both sides */}
          {minors.map((m, i) => (
            <g key={i}><line x1={cx - 14} x2={cx - 10} y1={m} y2={m} stroke="#38342d" strokeWidth={0.6} /><line x1={cx + 10} x2={cx + 14} y1={m} y2={m} stroke="#38342d" strokeWidth={0.6} /></g>
          ))}
          {/* calibrated scale */}
          {scale.ticks.map((t) => (
            <g key={t}>
              <line x1={cx - 18} x2={cx - 9} y1={y(t)} y2={y(t)} stroke={t === 0 ? "#e9e4d8" : "#8c8576"} strokeWidth={1.1} />
              <line x1={cx + 9} x2={cx + 18} y1={y(t)} y2={y(t)} stroke={t === 0 ? "#e9e4d8" : "#8c8576"} strokeWidth={1.1} />
              {named.has(t) && <text x={cx - 20} y={y(t)} textAnchor="end" dominantBaseline="central" className="num" fill={disabled ? "#8c8576" : "#e9e4d8"} style={{ fontSize: SCALE_PX }} fontWeight={500}>{t === 0 ? "0" : t > 0 ? `+${t}` : `−${Math.abs(t)}`}</text>}
            </g>
          ))}
          {min <= -60 && (
            <g><line x1={cx - 18} x2={cx - 9} y1={bot} y2={bot} stroke="#8c8576" strokeWidth={1.1} /><line x1={cx + 9} x2={cx + 18} y1={bot} y2={bot} stroke="#8c8576" strokeWidth={1.1} />
              <text x={cx - 20} y={bot} textAnchor="end" dominantBaseline="central" className="num" fill="#8c8576" style={{ fontSize: SCALE_PX }}>−∞</text></g>
          )}
          {peakY !== null && <rect x={cx + 22} y={peakY - 1} width={5} height={2} fill={peakDb! > -1 ? "var(--color-signal)" : "var(--color-oxide)"} />}
          {/* machined cap */}
          <g transform={`translate(0 ${cy - capH / 2})`} className="fader-cap">
            <rect x={cx - capW / 2 + 2} y={2} width={capW} height={capH} rx={2.5} fill="rgb(0 0 0 / 0.28)" />
            <rect x={cx - capW / 2} y={0} width={capW} height={capH} rx={2.5} fill={`url(#${gid}c)`} stroke="#0a0908" opacity={disabled ? 0.45 : 1} />
            {[-3, -6, -9, 3, 6, 9].map((o) => (
              <g key={o}>
                <line x1={cx - capW / 2 + 3} x2={cx + capW / 2 - 3} y1={capH / 2 + o * (capH / 34) * 1.2 - 0.5} y2={capH / 2 + o * (capH / 34) * 1.2 - 0.5} stroke="#000" strokeOpacity={0.35} strokeWidth={0.8} />
                <line x1={cx - capW / 2 + 3} x2={cx + capW / 2 - 3} y1={capH / 2 + o * (capH / 34) * 1.2 + 0.4} y2={capH / 2 + o * (capH / 34) * 1.2 + 0.4} stroke="#fff" strokeOpacity={0.18} strokeWidth={0.5} />
              </g>
            ))}
            <rect x={cx - capW / 2} y={capH / 2 - 1} width={capW} height={2} fill={disabled ? "#8c8576" : "#ff5a36"} />
            {!disabled && <rect className="fader-touched" x={cx - capW / 2 - 3} y={-3} width={capW + 6} height={capH + 6} rx={4} fill="none" stroke="#a63a24" strokeWidth={1.2} />}
            <rect className="fader-focus" x={cx - capW / 2 - 4} y={-4} width={capW + 8} height={capH + 8} rx={4} fill="none" stroke="var(--color-amber)" strokeWidth={2} />
          </g>
        </svg>
      </div>
      <div className="flex min-h-[18px] items-baseline gap-1">
        <ReadoutEntry
          label={label} text={text} shown={text} editing={editing} min={min} max={max} width={78} disabled={disabled}
          onStart={() => setEditing(true)} onCancel={() => setEditing(false)}
          onCommit={(v) => { onChange(Math.min(max, Math.max(min, v))); setEditing(false); }}
        >
          <span className="num text-[11px]" style={{ color: col }}>{num}</span>
          {unit && <span className="num text-[11px]" style={{ color: col }}>{" "}{unit}</span>}
        </ReadoutEntry>
        {changed && !disabled && !editing && (
          <button type="button" aria-label={`Reset ${label} to ${fmtDbVal(defaultValue)}`} title={`Reset to ${fmtDbVal(defaultValue)}`} onClick={() => onChange(defaultValue)}
            className="reset-glyph inline-flex h-[16px] w-[16px] cursor-pointer items-center justify-center border-0 bg-transparent p-0 text-[11px] leading-none text-mute hover:text-signal">↺</button>
        )}
      </div>
      <span className="label !text-[8px] text-center" id={`${id}-l`}>{label}</span>
    </div>
  );
}
