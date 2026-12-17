/** Shared SVG paint for the physical-looking parts: anodised knob caps, a machined fader cap. Rendered once at the root. */
export function HardwareDefs() {
  return (
    <svg width={0} height={0} aria-hidden focusable="false" style={{ position: "absolute" }}>
      <defs>
        <radialGradient id="hw-knob" cx="36%" cy="28%" r="86%">
          <stop offset="0" stopColor="#4a463e" />
          <stop offset="0.55" stopColor="#25231f" />
          <stop offset="1" stopColor="#100f0d" />
        </radialGradient>
        <linearGradient id="hw-knob-rim" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#8a8576" />
          <stop offset="0.5" stopColor="#3a3730" />
          <stop offset="1" stopColor="#0a0908" />
        </linearGradient>
        <linearGradient id="hw-fader" x1="0" y1="0" x2="1" y2="0">
          <stop offset="0" stopColor="#1b1a16" />
          <stop offset="0.18" stopColor="#4b473f" />
          <stop offset="0.5" stopColor="#36332d" />
          <stop offset="0.82" stopColor="#4b473f" />
          <stop offset="1" stopColor="#15140f" />
        </linearGradient>
        <linearGradient id="hw-fader-top" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="#ffffff" stopOpacity="0.22" />
          <stop offset="1" stopColor="#ffffff" stopOpacity="0" />
        </linearGradient>
      </defs>
    </svg>
  );
}
