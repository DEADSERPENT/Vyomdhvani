import { useEffect, useRef, useState } from "react";
import { parseEntry } from "../lib/entry";
import { clamp } from "../lib/format";
import { nudge, snap, type Range } from "./scales";

/**
 * Control 28, precision numeric entry. A compact field with its unit, a distinct editing state,
 * Enter to confirm, Escape to cancel, arrow and wheel increments, and validation against the range.
 * The unit can be typed ("2.5k", "35 %", "-6 dB") and is understood in the context of what is shown.
 */
export function NumericField({
  label, value, min, max, step = 0.01, taper, format, unit, onCommit, disabled, className = "", align = "right",
}: {
  label: string; value: number; min: number; max: number; step?: number; taper?: Range["taper"];
  format?: (v: number) => string; unit?: string; onCommit: (v: number) => void; disabled?: boolean; className?: string; align?: "left" | "right";
}) {
  const show = (v: number) => (format ? format(v) : String(Number(v.toFixed(step < 0.1 ? 2 : step < 1 ? 1 : 0))));
  const [draft, setDraft] = useState<string | null>(null);
  const [invalid, setInvalid] = useState(false);
  const ref = useRef<HTMLInputElement>(null);
  const skipBlur = useRef(false); // Enter and Escape already settled the draft; the blur that follows must not commit it again
  const range: Range = { min, max, taper };

  const commit = () => {
    if (draft === null) return;
    const v = parseEntry(draft, show(value), min, max);
    if (v === null) {
      setInvalid(true);
      return;
    }
    onCommit(snap(clamp(v, min, max), min, step / 100));
    setDraft(null);
    setInvalid(false);
  };
  const cancel = () => { setDraft(null); setInvalid(false); };
  const step1 = (dir: 1 | -1, e: { shiftKey: boolean; ctrlKey: boolean }) =>
    onCommit(nudge(value, dir, range, step, e.shiftKey ? "coarse" : e.ctrlKey ? "fine" : "normal"));

  // the wheel needs a non-passive listener so the page does not scroll under the field
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if (el.ownerDocument.activeElement !== el || disabled) return;
      e.preventDefault();
      onCommit(nudge(value, e.deltaY < 0 ? 1 : -1, range, step, e.shiftKey ? "coarse" : e.ctrlKey ? "fine" : "normal"));
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  });

  return (
    <span
      className={`numeric-field field inline-flex w-auto items-center gap-1 !px-2 ${invalid ? "!border-signal" : ""} ${className}`}
      style={{ height: "var(--ctl-field-height)" }} data-invalid={invalid || undefined} data-editing={draft !== null || undefined}
    >
      <input
        ref={ref} disabled={disabled} inputMode="decimal" spellCheck={false} aria-label={label} aria-invalid={invalid || undefined}
        title={`${label}. Range ${show(min)} to ${show(max)}. Enter confirms, Escape cancels, arrows and wheel step.`}
        value={draft ?? show(value)}
        onFocus={(e) => e.currentTarget.select()}
        onChange={(e) => { setDraft(e.target.value); setInvalid(false); }}
        onBlur={() => {
          if (skipBlur.current) { skipBlur.current = false; return; }
          if (draft !== null && parseEntry(draft, show(value), min, max) === null) cancel(); else commit();
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            if (draft === null || parseEntry(draft, show(value), min, max) !== null) { commit(); skipBlur.current = true; e.currentTarget.blur(); }
            else setInvalid(true);
          } else if (e.key === "Escape") { cancel(); skipBlur.current = true; e.currentTarget.blur(); }
          else if (e.key === "ArrowUp") { e.preventDefault(); setDraft(null); step1(1, e); }
          else if (e.key === "ArrowDown") { e.preventDefault(); setDraft(null); step1(-1, e); }
        }}
        className={`num min-w-0 flex-1 border-0 bg-transparent p-0 text-[11px] text-bone outline-none disabled:text-faint ${align === "right" ? "text-right" : "text-left"}`}
      />
      {unit && <span className="num text-[9px] text-faint" aria-hidden>{unit}</span>}
    </span>
  );
}

/**
 * The readout under a rotary control or fader. Reads as plain text; click (or the context menu / Enter on the
 * control) swaps it for an input in place.
 */
export function ReadoutEntry({
  label, text, editing, onStart, onCommit, onCancel, shown, min, max, width = 72, children, disabled,
}: {
  label: string; text: string; editing: boolean; onStart: () => void; onCommit: (v: number) => void; onCancel: () => void;
  shown: string; min: number; max: number; width?: number; children?: React.ReactNode; disabled?: boolean;
}) {
  const [draft, setDraft] = useState(shown);
  const [invalid, setInvalid] = useState(false);
  const done = useRef(false);
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (!editing) return;
    setDraft(shown); setInvalid(false); done.current = false;
    // The context menu's own mouse-up can land after mount and drop the selection, so select on the next frames too.
    const take = () => { input.current?.focus(); input.current?.select(); };
    take();
    const raf = requestAnimationFrame(() => { take(); window.setTimeout(take, 60); });
    return () => cancelAnimationFrame(raf);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [editing]);
  if (!editing) {
    return (
      <button
        type="button" onClick={onStart} disabled={disabled} aria-label={`${label}, ${text}. Type an exact value`} title="Click to type an exact value"
        className="knob-readout num -my-0.5 inline-flex min-h-[24px] min-w-[24px] cursor-text items-center justify-center border-0 bg-transparent px-0.5 font-[inherit] text-[11px] text-bone hover:text-signal disabled:cursor-not-allowed"
      >
        {children ?? text}
      </button>
    );
  }
  const tryCommit = () => {
    const v = parseEntry(draft, shown, min, max);
    if (v === null) { setInvalid(true); return false; }
    onCommit(v);
    return true;
  };
  return (
    <input
      ref={input} aria-label={`${label}, type a value`} aria-invalid={invalid || undefined} value={draft} spellCheck={false}
      onFocus={(e) => e.currentTarget.select()}
      onChange={(e) => { setDraft(e.target.value); setInvalid(false); }}
      onBlur={() => { if (done.current) return; if (!tryCommit()) onCancel(); }}
      onKeyDown={(e) => {
        if (e.key === "Enter") { if (tryCommit()) done.current = true; }
        else if (e.key === "Escape") { done.current = true; onCancel(); }
      }}
      style={{ width }}
      className={`num rounded-[2px] border bg-well px-1 text-center text-[11px] text-bone outline-none ${invalid ? "border-signal" : "border-signal"}`}
    />
  );
}
