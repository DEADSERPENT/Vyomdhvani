import { useId } from "react";
import { ReadoutEntry } from "./NumericEntry";
import { FADER_MAX_DB, FADER_MIN_DB, faderScale, type Range } from "./scales";
import { TOKENS } from "./tokens";
import { useAdjust } from "./useAdjust";

const fmtDbVal = (v: number) => (!Number.isFinite(v) || v <= FADER_MIN_DB ? "−∞ dB" : `${v > 0 ? "+" : v < 0 ? "−" : ""}${Math.abs(v).toFixed(1)} dB`);

/**
 * Control 02, linear fader. Console-style dB law (most travel around 0 dB), calibrated scale, a clear 0 dB reference,
 * a distinct cap, an exact dB readout and optional peak indication beside the scale.
 * `value` is in dB. Drag, Shift/Ctrl for fine, double-click to reset, arrows, right-click or click the readout to type.
 */
export function Fader({
  label, value, onChange, defaultValue = 0, min = FADER_MIN_DB, max = FADER_MAX_DB, height = TOKENS.fader.height, disabled, peakDb, hint,
}: {
  label: string; value: number; onChange: (db: number) => void; defaultValue?: number; min?: number; max?: number;
  height?: number; disabled?: boolean; /** live peak beside the scale, dBFS */ peakDb?: number; hint?: string;
}) {
  const id = useId();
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

  const trackH = height;
  const capH = TOKENS.fader.capHeight;
  const y = (db: number) => (1 - faderPos(db)) * (trackH - capH) + capH / 2;
  const peakY = peakDb !== undefined && Number.isFinite(peakDb) ? y(Math.max(min, Math.min(max, peakDb))) : null;
  const changed = Math.abs(value - defaultValue) > 1e-9;

  return (
    <div className={`fader inline-flex select-none flex-col items-center gap-1 ${disabled ? "opacity-40" : ""}`} style={{ width: TOKENS.fader.column }}>
      <span className="label-b flex min-h-[26px] max-w-full items-end justify-center text-center !text-[10px] !leading-[1.15] !tracking-[0.1em]" id={`${id}-l`}>{label}</span>
      <div
        ref={ref} role="slider" tabIndex={disabled ? -1 : 0} aria-labelledby={`${id}-l`} aria-orientation="vertical"
        aria-valuemin={min} aria-valuemax={max} aria-valuenow={Number.isFinite(value) ? Number(value.toFixed(2)) : min} aria-valuetext={fmtDbVal(value)} aria-disabled={disabled || undefined}
        title={[hint, `Range ${fmtDbVal(min)} to ${fmtDbVal(max)}. Default ${fmtDbVal(defaultValue)}.`, "Drag, Shift for fine, double-click to reset, right-click to type a value."].filter(Boolean).join(" ")}
        {...handlers} onKeyDown={onKeyDown}
        style={{ width: TOKENS.fader.width, height: trackH, touchAction: "none" }}
        className={`fader-face relative shrink-0 ${dragging ? "cursor-ns-resize" : "cursor-pointer"}`} data-dragging={dragging || undefined}
      >
        <svg width={TOKENS.fader.width} height={trackH} aria-hidden className="absolute inset-0 block overflow-visible">
          {/* slot */}
          <rect x={27} y={capH / 2} width={2} height={trackH - capH} fill="var(--color-ink)" stroke="var(--color-rule-strong)" strokeWidth={1} />
          <rect x={27.5} y={y(value)} width={1} height={Math.max(0, trackH - capH / 2 - y(value))} fill={disabled ? "var(--color-mute)" : "var(--color-signal)"} opacity={0.85} />
          {/* calibrated scale, both sides of the slot */}
          {scale.ticks.map((t) => (
            <g key={t}>
              <line x1={t === 0 ? 14 : 18} x2={24} y1={y(t)} y2={y(t)} stroke={t === 0 ? "var(--color-signal)" : "var(--color-rule-strong)"} strokeWidth={t === 0 ? 1.4 : 1} />
              <line x1={32} x2={t === 0 ? 42 : 38} y1={y(t)} y2={y(t)} stroke={t === 0 ? "var(--color-signal)" : "var(--color-rule-strong)"} strokeWidth={t === 0 ? 1.4 : 1} />
              <text x={t === 0 ? 11 : 15} y={y(t)} textAnchor="end" dominantBaseline="middle" className="num" fill={t === 0 ? "var(--color-signal)" : "var(--color-mute)"} fontSize={9}>{t === 0 ? "0" : t}</text>
            </g>
          ))}
          {scale.minor.map((t) => <line key={t} x1={21} x2={24} y1={y(t)} y2={y(t)} stroke="var(--color-rule-strong)" strokeWidth={0.8} />)}
          {peakY !== null && <rect x={44} y={peakY - 1} width={6} height={2} fill={peakDb! > -1 ? "var(--color-signal)" : "var(--color-oxide)"} />}
          {/* cap */}
          <g transform={`translate(0 ${y(value) - capH / 2})`} className="fader-cap">
            <rect x={14} y={0} width={28} height={capH} rx={2} fill="url(#hw-fader)" stroke={dragging ? "var(--color-signal)" : "#050504"} strokeWidth={1} />
            <rect x={14.5} y={0.5} width={27} height={capH / 2} rx={1.5} fill="url(#hw-fader-top)" />
            <line x1={14} x2={42} y1={capH / 2} y2={capH / 2} stroke="var(--color-bone)" strokeWidth={1.6} />
            <line x1={17} x2={39} y1={capH / 2 - 5} y2={capH / 2 - 5} stroke="var(--color-rule-strong)" strokeWidth={1} />
            <line x1={17} x2={39} y1={capH / 2 + 5} y2={capH / 2 + 5} stroke="var(--color-rule-strong)" strokeWidth={1} />
          </g>
        </svg>
      </div>
      <div className="flex min-h-[20px] items-center gap-1">
        <ReadoutEntry
          label={label} text={fmtDbVal(value)} shown={fmtDbVal(value)} editing={editing} min={min} max={max} width={78}
          onStart={() => setEditing(true)} onCancel={() => setEditing(false)}
          onCommit={(v) => { onChange(Math.min(max, Math.max(min, v))); setEditing(false); }}
        />
        {changed && !disabled && !editing && (
          <button type="button" aria-label={`Reset ${label} to ${fmtDbVal(defaultValue)}`} title={`Reset to ${fmtDbVal(defaultValue)}`} onClick={() => onChange(defaultValue)}
            className="inline-flex h-[18px] w-[18px] cursor-pointer items-center justify-center border-0 bg-transparent p-0 text-[12px] leading-none text-mute hover:text-signal">↺</button>
        )}
      </div>
    </div>
  );
}
