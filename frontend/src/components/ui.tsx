import { motion } from "motion/react";
import { useState, type CSSProperties, type ReactNode } from "react";
import { parseEntry } from "../lib/entry";
import { clamp } from "../lib/format";
import { actions } from "../lib/store";

/** A framed panel: title row over a hairline panel with registration ticks. */
export function Panel({
  fig, title, aside, children, className = "", style, bodyClass = "p-4",
}: {
  fig?: string; title?: string; aside?: ReactNode; children: ReactNode; className?: string; style?: CSSProperties; bodyClass?: string;
}) {
  return (
    <section className={`panel flex min-h-0 flex-col ${className}`} style={style}>
      {(fig || title || aside) && (
        <header className="hair-b module-head flex h-8 shrink-0 items-center justify-between gap-3 px-3">
          <div className="flex min-w-0 items-center gap-2.5">
            <span aria-hidden className="hw-led shrink-0" data-on="true" style={{ width: 7, height: 7 }} />
            {title && <h2 className="label-b m-0 truncate text-[11px] tracking-[0.18em] text-bone">{title}</h2>}
            {fig && <span className="label num hidden shrink-0 min-[1280px]:inline">{fig.replace(/^Fig\.\s*/, "")}</span>}
          </div>
          {aside && <div className="flex shrink-0 items-center gap-2">{aside}</div>}
        </header>
      )}
      <div className={`min-h-0 flex-1 ${bodyClass}`}>{children}</div>
    </section>
  );
}

export function Slider({
  label, value, min, max, step = 0.01, onChange, format, defaultValue, disabled, hint,
}: {
  label: string; value: number; min: number; max: number; step?: number; onChange: (v: number) => void;
  format?: (v: number) => string; defaultValue?: number; disabled?: boolean; hint?: string;
}) {
  const fill = ((clamp(value, min, max) - min) / (max - min)) * 100;
  const show = (v: number) => (format ? format(v) : v.toFixed(2));
  const [editing, setEditing] = useState<string | null>(null);
  const commit = () => {
    if (editing === null) return;
    const v = parseEntry(editing, show(value), min, max);
    if (v !== null) onChange(v);
    setEditing(null);
  };
  const changed = defaultValue !== undefined && Math.abs(value - defaultValue) > 1e-9;
  const range = `${show(min)} to ${show(max)}`;
  return (
    <div className={disabled ? "opacity-40" : ""} title={[hint, `Range ${range}. Click the value to type an exact number.`, defaultValue !== undefined ? `Default ${show(defaultValue)}.` : "", "Applies to live playback and export."].filter(Boolean).join(" ")}>
      <div className="mb-0.5 flex items-baseline justify-between gap-2">
        <span className="label-b">{label}</span>
        <span className="flex items-baseline gap-1.5">
          {changed && !disabled && (
            <button type="button" aria-label={`Reset ${label} to ${show(defaultValue!)}`} title={`Reset to ${show(defaultValue!)}`} onClick={() => onChange(defaultValue!)} className="inline-flex min-h-[22px] min-w-[22px] cursor-pointer items-center justify-center border-0 bg-transparent p-0 text-[13px] leading-none text-mute hover:text-signal">
              ↺
            </button>
          )}
          {editing !== null ? (
            <input
              autoFocus value={editing} aria-label={`${label}, type a value`} onChange={(e) => setEditing(e.target.value)} onBlur={commit}
              onKeyDown={(e) => { if (e.key === "Enter") commit(); if (e.key === "Escape") setEditing(null); }}
              className="num w-[84px] border border-signal bg-ink px-1 text-right text-[13px] text-bone outline-none"
            />
          ) : (
            <button type="button" disabled={disabled} onClick={() => setEditing(show(value))} className="num min-h-[22px] min-w-[22px] cursor-text border-0 bg-transparent p-0 text-right font-[inherit] text-[13px] text-bone hover:text-signal">
              {show(value)}
            </button>
          )}
        </span>
      </div>
      <input
        type="range" aria-label={label} min={min} max={max} step={step} value={value} disabled={disabled}
        aria-valuetext={show(value)}
        style={{ "--fill": `${fill}%` } as CSSProperties}
        onChange={(e) => onChange(parseFloat(e.target.value))}
        onDoubleClick={() => defaultValue !== undefined && onChange(defaultValue)}
      />
    </div>
  );
}

export function Segmented<T extends string>({
  id, value, options, onChange,
}: {
  id: string; value: T; options: { value: T; label: string; disabled?: boolean; hint?: string }[]; onChange: (v: T) => void;
}) {
  return (
    <div role="radiogroup" className="inline-flex border border-rule-strong">
      {options.map((o) => {
        const active = o.value === value;
        return (
          <button
            key={o.value} type="button" role="radio" aria-checked={active} disabled={o.disabled} title={o.hint}
            onClick={() => onChange(o.value)}
            className={`relative h-8 cursor-pointer border-0 bg-transparent px-4 font-[inherit] text-[11.5px] tracking-[0.14em] uppercase transition-colors disabled:cursor-not-allowed disabled:opacity-35 ${
              active ? "text-ink" : "text-bone-dim hover:text-bone"
            }`}
          >
            {active && <motion.span layoutId={`seg-${id}`} className="absolute inset-0 bg-bone" transition={{ type: "spring", stiffness: 500, damping: 40 }} />}
            <span className="relative">{o.label}</span>
          </button>
        );
      })}
    </div>
  );
}

export function Switch({ label, on, onChange, hint, disabled }: { label: string; on: boolean; onChange: (v: boolean) => void; hint?: string; disabled?: boolean }) {
  return (
    <button
      type="button" role="switch" aria-checked={on} disabled={disabled} title={hint} onClick={() => onChange(!on)}
      className="group flex w-full cursor-pointer items-center justify-between gap-3 border-0 bg-transparent p-0 text-left font-[inherit] disabled:cursor-not-allowed disabled:opacity-35"
    >
      <span className="label-b group-hover:text-bone">{label}</span>
      <span className={`flex h-[18px] w-[38px] items-center border px-[2px] transition-colors ${on ? "border-signal" : "border-rule-strong"}`}>
        <motion.span
          className={`block h-[12px] w-[16px] ${on ? "bg-signal" : "bg-mute"}`}
          animate={{ x: on ? 16 : 0 }} transition={{ type: "spring", stiffness: 600, damping: 38 }}
        />
      </span>
    </button>
  );
}

/** Label over a mono value, for spec sheets. */
export function Spec({ k, v, tone }: { k: string; v: ReactNode; tone?: "signal" | "oxide" | "amber" }) {
  const color = tone === "signal" ? "text-signal" : tone === "oxide" ? "text-oxide" : tone === "amber" ? "text-amber" : "text-bone";
  return (
    <div className="flex items-baseline justify-between gap-4 py-[5px]">
      <dt className="label min-w-0">{k}</dt>
      <dd className={`num m-0 text-right text-[12.5px] ${typeof v === "string" && v.length > 20 ? "num-wrap min-w-0 [overflow-wrap:anywhere]" : "shrink-0"} ${color}`}>{v}</dd>
    </div>
  );
}

export function Empty({ children }: { children: ReactNode }) {
  return <p className="label m-0 py-6 text-center leading-6">{children}</p>;
}

/** A quiet link from a working screen to the Guide topic that explains it. */
export function HelpLink({ topic, label = "Guide" }: { topic: string; label?: string }) {
  return (
    <button type="button" onClick={() => actions.openGuide(topic)} className="cursor-pointer border-0 bg-transparent p-0 font-[inherit] text-[11px] tracking-[0.1em] text-mute uppercase hover:text-signal">
      {label} ›
    </button>
  );
}
