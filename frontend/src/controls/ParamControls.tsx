import { Fader } from "./Fader";
import { Knob } from "./Knob";
import { WetDry } from "./Switches";
import { formatParam, param, validate } from "./params";

/**
 * Controls bound to the parameter registry: the range, default, unit, scale, precision and hint all come from
 * `params.ts`, so a parameter is described once. `label` only overrides the wording where a screen needs a different one.
 */
export function ParamKnob({
  id, value, onChange, label, disabled, size, inline,
}: {
  id: string; value: number; onChange: (v: number) => void; label?: string; disabled?: boolean; size?: number; inline?: boolean;
}) {
  const p = param(id);
  if (p.blend) return <WetDry label={label ?? p.label} value={validate(p, value)} defaultValue={p.default} onChange={(v) => onChange(validate(p, v))} hint={p.hint} disabled={disabled} size={size} />;
  return (
    <Knob
      label={label ?? p.label} value={validate(p, value)} min={p.min} max={p.max} step={p.step} taper={p.taper} defaultValue={p.default}
      bipolar={p.bipolar} inline={inline} hint={p.hint} disabled={disabled} size={size} format={(v) => formatParam(p, v)} onChange={(v) => onChange(validate(p, v))}
    />
  );
}

export function ParamFader({
  id, value, onChange, label, disabled, height,
}: {
  id: string; value: number; onChange: (v: number) => void; label?: string; disabled?: boolean; height?: number;
}) {
  const p = param(id);
  return <Fader label={label ?? p.label} value={validate(p, value)} min={p.min} max={p.max} defaultValue={p.default} hint={p.hint} disabled={disabled} height={height} onChange={(v) => onChange(validate(p, v))} />;
}
