// Modulators of a channel strip. The engine's own are in `session-model/src/modulation.rs`; here is what the screen needs to draw them.

export type ModShape = "sine" | "triangle" | "saw" | "square" | "random" | "steps" | "envelope";
export interface Modulator {
  id: string; enabled: boolean; shape: ModShape;
  /** The setting it moves, by the name its automation lane has. */
  target: string;
  /** Share of the whole travel, -1 to 1. */
  amount: number;
  sync: boolean; hz: number; beats: number; phase: number;
  steps: number[]; glide: number;
  attackMs: number; decayMs: number; sustain: number; releaseMs: number; hold: number;
}
export const MAX_MODULATORS = 16;
export const MAX_STEPS = 32;
export const SHAPES: { id: ModShape; name: string }[] = [
  { id: "sine", name: "Sine" }, { id: "triangle", name: "Triangle" }, { id: "saw", name: "Saw" }, { id: "square", name: "Square" },
  { id: "random", name: "Random" }, { id: "steps", name: "Steps" }, { id: "envelope", name: "Envelope" },
];
/** Lengths of a cycle, in quarter notes. */
export const CYCLES: [string, number][] = [["8 bars", 32], ["4 bars", 16], ["2 bars", 8], ["1 bar", 4], ["1/2", 2], ["1/4", 1], ["1/8D", 0.75], ["1/8", 0.5], ["1/8T", 1 / 3], ["1/16", 0.25], ["1/32", 0.125]];

export const newModulator = (shape: ModShape, target: string): Modulator => ({
  id: `m-${crypto.getRandomValues(new Uint32Array(2)).reduce((a, n) => a + n.toString(36), "")}`, enabled: true, shape, target, amount: 0.25, sync: true, hz: 1, beats: 4, phase: 0,
  steps: [1, 0, 0.5, 0, 1, 0, 0.5, 0.25], glide: 0, attackMs: 10, decayMs: 200, sustain: 0.5, releaseMs: 300, hold: 0.5,
});

const ease = (t: number) => t * t * (3 - 2 * t);
/** What it gives at `x` cycles, `ms` long each: -1 to 1, and 0 to 1 for an envelope. Chance is drawn as an example of itself. */
export function modValue(m: Modulator, x: number, ms: number): number {
  const c = x + m.phase, n = Math.floor(c), t = c - n;
  switch (m.shape) {
    case "sine": return Math.sin(2 * Math.PI * t);
    case "triangle": return 1 - 4 * Math.abs(((t + 0.25) % 1) - 0.5);
    case "saw": return 1 - 2 * t;
    case "square": return t < 0.5 ? 1 : -1;
    case "random": { const d = (k: number) => { const s = Math.sin((k + 1) * 127.1) * 43758.5453; return (s - Math.floor(s)) * 2 - 1; }; return d(n) + (d(n + 1) - d(n)) * ease(t); }
    case "steps": {
      const k = m.steps.length, p = t * k, i = Math.min(k - 1, Math.floor(p)), a = m.steps[i], b = m.steps[(i + 1) % k];
      return a + (b - a) * ease(Math.min(1, Math.max(0, p - i - (1 - m.glide)) / Math.max(1e-9, m.glide)));
    }
    case "envelope": {
      const held = (at: number) => { if (at < m.attackMs) return at / m.attackMs; const d = Math.min(1, (at - m.attackMs) / Math.max(1e-3, m.decayMs)); return m.sustain + (1 - m.sustain) * (1 - d) ** 2; };
      const at = t * ms, off = m.hold * ms;
      return at <= off ? held(at) : held(off) * (1 - Math.min(1, (at - off) / Math.max(1e-3, m.releaseMs))) ** 2;
    }
  }
}
