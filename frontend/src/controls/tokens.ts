/**
 * Design tokens for the audio controls: sizes, timing, interaction constants and meter zones in one place.
 * Colours stay in the theme (`--color-*` in styles/index.css, mirrored for canvas drawing by lib/colors.ts); the state
 * colours used by controls are named here so a control never picks a colour on its own.
 *
 * `applyControlTokens()` publishes the numeric tokens as `--ctl-*` custom properties, which the control styles read.
 */
export const TOKENS = {
  knob: {
    /** Diameter of the dial, px. */
    size: 56,
    /** Dial in a toolbar. */
    sizeInline: 40,
    /** Sweep of the scale, degrees, centred on 12 o'clock. */
    sweepDeg: 270,
    /** Tick marks around the scale. */
    ticks: 11,
    /** Width of the column the knob and its label sit in, beyond the dial. */
    columnExtra: 28,
    minColumn: 84,
    /** Pointer travel for a full sweep, px. */
    dragSpanPx: 180,
    /** Fine adjustment (Shift or Ctrl) is this many times slower. */
    fineRatio: 8,
  },
  fader: {
    width: 56,
    column: 64,
    height: 150,
    capHeight: 22,
    capWidth: 28,
  },
  meter: {
    floorDb: -60,
    holdMs: 1400,
    /** Fall rate of a peak bar, dB per second. */
    peakFallDbPerSec: 22,
    /** Fall rate of a gain-reduction bar, dB per second. */
    reductionFallDbPerSec: 24,
    clipThresholdDb: -0.1,
    /** Segment colour by level: above `db` the colour applies. */
    zones: [
      { above: -3, color: "signal" },
      { above: -12, color: "amber" },
      { above: -30, color: "bone" },
      { above: -Infinity, color: "oxide" },
    ] as const,
  },
  field: { height: 24 },
  switch: { height: 26, heightSmall: 22 },
  motion: {
    /** Short state transitions: hover, focus, arc colour. */
    quickMs: 120,
    easing: "cubic-bezier(0.2, 0.7, 0.2, 1)",
  },
  /** Meter and control colours by role, as theme token names. */
  roles: { active: "signal", reference: "oxide", warning: "amber", idle: "rule-strong", bypassed: "mute", edge: "field-edge" },
} as const;

export type ZoneColor = (typeof TOKENS.meter.zones)[number]["color"];

/** The zone colour for a level. */
export function zoneFor(db: number): ZoneColor {
  for (const z of TOKENS.meter.zones) if (db > z.above) return z.color;
  return "oxide";
}

/** Publish the numeric tokens as CSS custom properties on `root`. */
export function applyControlTokens(root: HTMLElement = document.documentElement) {
  const set = (k: string, v: string | number) => root.style.setProperty(`--ctl-${k}`, String(v));
  set("knob-size", `${TOKENS.knob.size}px`);
  set("knob-size-inline", `${TOKENS.knob.sizeInline}px`);
  set("fader-width", `${TOKENS.fader.width}px`);
  set("fader-height", `${TOKENS.fader.height}px`);
  set("field-height", `${TOKENS.field.height}px`);
  set("switch-height", `${TOKENS.switch.height}px`);
  set("switch-height-sm", `${TOKENS.switch.heightSmall}px`);
  set("quick-ms", `${TOKENS.motion.quickMs}ms`);
  set("easing", TOKENS.motion.easing);
}
