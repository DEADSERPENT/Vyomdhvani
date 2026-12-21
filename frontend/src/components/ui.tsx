import { useState, type CSSProperties, type ReactNode } from "react";
import { parseEntry } from "../lib/entry";
import { clamp } from "../lib/format";

/** A framed panel: engraved title strip over a graphite panel. The figure number lets a manual point at any region. */
export function Panel({
  fig, title, aside, children, className = "", style, bodyClass = "p-4",
}: {
  fig?: string; title?: string; aside?: ReactNode; children: ReactNode; className?: string; style?: CSSProperties; bodyClass?: string;
}) {
  return (
    <section className={`panel flex min-h-0 flex-col ${className}`} style={style}>
      {(fig || title || aside) && (
        <header className="ph">
          {title && <h2>{title}</h2>}
          {aside && <div className="ml-auto flex shrink-0 items-center gap-1.5">{aside}</div>}
        </header>
      )}
      <div className={`panel-body min-h-0 flex-1 ${bodyClass}`}>{children}</div>
    </section>
  );
}

/** A plate: raised anodised surface for modules and rack units, held by four screws. */
export function Plate({ children, className = "", style }: { children: ReactNode; className?: string; style?: CSSProperties }) {
  return (
    <div className={`plate ${className}`} style={style}>
      <i aria-hidden className="screw tl" /><i aria-hidden className="screw tr" /><i aria-hidden className="screw bl" /><i aria-hidden className="screw br" />
      {children}
    </div>
  );
}

/** Jewelled lamp: red is live, amber attention, green healthy; no tone is off. */
export function Led({ tone, big, className = "" }: { tone?: "r" | "a" | "g"; big?: boolean; className?: string }) {
  return <span aria-hidden className={`led ${tone ? `led-${tone}` : ""} ${big ? "led-big" : ""} ${className}`} />;
}

/** Status badge: red shared/live, amber edited, green healthy, neutral default, solid for a selected key. */
export function Badge({ tone, children, className = "" }: { tone?: "r" | "a" | "g" | "solid"; children: ReactNode; className?: string }) {
  return <span className={`badge ${tone ? `badge-${tone}` : ""} ${className}`}>{children}</span>;
}

export function Slider({
  label, value, min, max, step = 0.01, onChange, format, defaultValue, disabled, hint, tone = "signal",
}: {
  label: string; value: number; min: number; max: number; step?: number; onChange: (v: number) => void;
  format?: (v: number) => string; defaultValue?: number; disabled?: boolean; hint?: string; tone?: "signal" | "oxide" | "amber";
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
        <span className="label">{label}</span>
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
              className="num w-[84px] rounded-[2px] border border-signal bg-well px-1 text-right text-[10px] text-bone outline-none"
            />
          ) : (
            <button type="button" disabled={disabled} onClick={() => setEditing(show(value))} className="num min-h-[22px] min-w-[22px] cursor-text border-0 bg-transparent p-0 text-right font-[inherit] text-[10px] text-bone hover:text-signal">
              {show(value)}
            </button>
          )}
        </span>
      </div>
      <input
        type="range" aria-label={label} min={min} max={max} step={step} value={value} disabled={disabled}
        aria-valuetext={show(value)}
        style={{ "--fill": `${fill}%`, "--slider-fill": `var(--color-${tone})` } as CSSProperties}
        onChange={(e) => onChange(parseFloat(e.target.value))}
        onDoubleClick={() => defaultValue !== undefined && onChange(defaultValue)}
      />
    </div>
  );
}

export function Segmented<T extends string>({
  id, value, options, onChange, tone,
}: {
  id: string; value: T; options: { value: T; label: string; disabled?: boolean; hint?: string }[]; onChange: (v: T) => void; tone?: "signal";
}) {
  return (
    <div role="radiogroup" data-seg={id} className={`seg ${tone === "signal" ? "seg-signal" : ""}`}>
      {options.map((o) => (
        <button
          key={o.value} type="button" role="radio" aria-checked={o.value === value} disabled={o.disabled} title={o.hint}
          onClick={() => onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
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
      <span className="toggle" data-on={on} />
    </button>
  );
}

/** Checkbox with its label; checked is filled vermilion with a dark tick. */
export function Checkbox({ label, checked, onChange, disabled }: { label: string; checked: boolean; onChange: (v: boolean) => void; disabled?: boolean }) {
  return (
    <button type="button" role="checkbox" aria-checked={checked} disabled={disabled} onClick={() => onChange(!checked)} className="flex cursor-pointer items-center gap-2 border-0 bg-transparent p-0 text-left font-[inherit] disabled:cursor-not-allowed disabled:opacity-35">
      <span className="check" data-on={checked}>{checked && <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.6" aria-hidden><path d="M5 12l5 5 9-10" /></svg>}</span>
      <span className="label-b">{label}</span>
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
/** The inline "Guide" link is gone from the working screens: instructions live in the separate guide. Kept so call sites stay valid. */
export function HelpLink(_: { topic: string; label?: string }) {
  return null;
}
