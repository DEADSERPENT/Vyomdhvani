export type StarDustMode = [n: number, m: number, turn: number, sign: -1 | 1, size: number];

export interface StarDustOptions {
  signal?: [number, number, number];
  teal?: [number, number, number];
  bone?: [number, number, number];
  fps?: number;          // default 30
  dpr?: number;          // 0 = window.devicePixelRatio
  density?: number;      // 1 = about 15,000 specks in a 1440x762 area
  clearLeft?: number;    // fraction of the width kept clear for the headline (default 0.34)
  level?: number;        // 0..1 brightness of the dust
  seed?: number;
  modes?: StarDustMode[];
  hold?: number;         // seconds per pattern (default 2.4)
  speed?: number;        // how fast the dust re-forms (default 1)
}

export interface StarDust {
  start(): void;
  stop(): void;
  resize(): void;
  renderAt(t: number): void;
  setLevel(v: number): void;
  destroy(): void;
  cycleSeconds: number;
}

export function createStarDust(canvas: HTMLCanvasElement, options?: StarDustOptions): StarDust;
