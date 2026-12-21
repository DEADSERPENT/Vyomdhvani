/** Vyomdhvani design tokens. Generated from tokens.json; edit there, not here. */
export const TOKENS = {
  "color": {
    "ink": "#0D0C0A",
    "chassis": "#0B0A09",
    "panel": "#1A1915",
    "panel-lo": "#151410",
    "panel-2": "#25231E",
    "panel-3": "#28251F",
    "key": "#3A362F",
    "well": "#0A0908",
    "rule": "#2E2B25",
    "rule-strong": "#4B463D",
    "edge": "#070605",
    "bevel": "rgb(255 255 255 / 0.07)",
    "field-edge": "#7A7462",
    "bone": "#E9E4D8",
    "bone-dim": "#BDB6A6",
    "mute": "#9A9383",
    "faint": "#6E6858",
    "signal": "#FF5A36",
    "signal-hover": "#FF7455",
    "signal-dim": "#A63A24",
    "oxide": "#6FCDBF",
    "amber": "#F0B84A",
    "danger": "#F25D60",
    "danger-dim": "#7A2427"
  },
  "track": [
    "#D9A441",
    "#4FB3A6",
    "#E07A5F",
    "#8A97E6",
    "#C77DBA",
    "#9DB55A",
    "#C9A27E",
    "#5AA9D6"
  ],
  "eqBand": [
    "#E0A24B",
    "#D7C35A",
    "#8FC26A",
    "#4FB3A6",
    "#5AA9D6",
    "#8A97E6",
    "#C77DBA"
  ],
  "font": {
    "serif": "'Instrument Serif', 'Times New Roman', serif",
    "sans": "'Inter', 'Segoe UI Variable', 'Segoe UI', system-ui, sans-serif",
    "mono": "'JetBrains Mono', 'Cascadia Mono', Consolas, ui-monospace, monospace"
  },
  "type": {
    "display": {
      "family": "serif",
      "size": 64,
      "lineHeight": 1.0,
      "weight": 400,
      "tracking": -0.01,
      "case": "none"
    },
    "headline": {
      "family": "serif",
      "size": 40,
      "lineHeight": 1.05,
      "weight": 400,
      "tracking": -0.01,
      "case": "none"
    },
    "title": {
      "family": "serif",
      "size": 24,
      "lineHeight": 1.1,
      "weight": 400,
      "tracking": 0,
      "case": "none"
    },
    "panel-title": {
      "family": "sans",
      "size": 14,
      "lineHeight": 1.2,
      "weight": 600,
      "tracking": 0,
      "case": "none"
    },
    "section": {
      "family": "sans",
      "size": 13,
      "lineHeight": 1.2,
      "weight": 600,
      "tracking": 0,
      "case": "none"
    },
    "body": {
      "family": "sans",
      "size": 14,
      "lineHeight": 1.5,
      "weight": 400,
      "tracking": 0,
      "case": "none"
    },
    "label": {
      "family": "sans",
      "size": 13,
      "lineHeight": 1.3,
      "weight": 500,
      "tracking": 0,
      "case": "none"
    },
    "key": {
      "family": "sans",
      "size": 13,
      "lineHeight": 1,
      "weight": 500,
      "tracking": 0,
      "case": "none"
    },
    "caption": {
      "family": "sans",
      "size": 12,
      "lineHeight": 1.35,
      "weight": 400,
      "tracking": 0,
      "case": "none"
    },
    "num-s": {
      "family": "mono",
      "size": 12,
      "lineHeight": 1.2,
      "weight": 400,
      "tracking": 0,
      "case": "none"
    },
    "num": {
      "family": "mono",
      "size": 13.5,
      "lineHeight": 1.2,
      "weight": 400,
      "tracking": 0,
      "case": "none"
    },
    "num-l": {
      "family": "mono",
      "size": 20,
      "lineHeight": 1.1,
      "weight": 500,
      "tracking": 0,
      "case": "none"
    },
    "num-xl": {
      "family": "mono",
      "size": 32,
      "lineHeight": 1.0,
      "weight": 500,
      "tracking": -0.02,
      "case": "none"
    },
    "clock": {
      "family": "mono",
      "size": 26,
      "lineHeight": 1.0,
      "weight": 500,
      "tracking": 0,
      "case": "none"
    }
  },
  "space": {
    "0": 0,
    "1": 2,
    "2": 4,
    "3": 6,
    "4": 8,
    "5": 12,
    "6": 16,
    "7": 20,
    "8": 24,
    "9": 32,
    "10": 40
  },
  "radius": {
    "xs": 2,
    "s": 4,
    "m": 6,
    "l": 8,
    "pill": 999
  },
  "size": {
    "nav-h": 40,
    "control-bar-h": 58,
    "gutter": 6,
    "panel-head-h": 34,
    "control-h": 28,
    "control-h-s": 24,
    "field-h": 28,
    "knob": 56,
    "knob-s": 36,
    "fader-h": 150,
    "fader-cap-w": 30,
    "fader-cap-h": 22,
    "meter-bar": 6,
    "meter-gap": 2,
    "inspector-w": 264,
    "track-header-w": 250,
    "lane-s": 34,
    "lane-m": 64,
    "lane-l": 96,
    "auto-lane": 40,
    "mixer-strip": 118,
    "insert-slot-h": 20
  },
  "meter": {
    "floor-db": -60,
    "zones": [
      {
        "above": -3,
        "color": "signal"
      },
      {
        "above": -12,
        "color": "amber"
      },
      {
        "above": -30,
        "color": "bone"
      },
      {
        "above": -999,
        "color": "oxide"
      }
    ],
    "clip-db": -0.1,
    "hold-ms": 1400,
    "fall-db-per-s": 22,
    "vu-scale": [
      -20,
      -10,
      -7,
      -5,
      -3,
      -2,
      -1,
      0,
      1,
      2,
      3
    ],
    "vu-reference-dbfs": [
      -18,
      -14,
      -10
    ]
  },
  "motion": {
    "quick-ms": 120,
    "base-ms": 200,
    "easing": "cubic-bezier(0.2, 0.7, 0.2, 1)"
  }
} as const;

export type ColorToken = keyof typeof TOKENS.color;
/** Meter zone colour for a level in dBFS. */
export function zoneFor(db: number): ColorToken {
  for (const z of TOKENS.meter.zones) if (db > z.above) return z.color as ColorToken;
  return "oxide";
}
