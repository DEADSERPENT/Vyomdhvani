// Test helper: the text of source files, read through Vite so no Node typings are needed.
// Keys are paths relative to this folder, for example "../pages/Dsp.tsx" or "./Knob.tsx".
import fxRust from "../../../crates/audio-dsp/src/fx.rs?raw";

const files = import.meta.glob(["../pages/*.tsx", "../components/*.tsx", "./*.tsx", "./*.ts", "../styles/index.css"], { query: "?raw", import: "default", eager: true }) as Record<string, string>;

export function source(rel: string): string {
  const text = files[rel];
  if (text === undefined) throw new Error(`source file not found: ${rel}`);
  return text;
}

export const fxRs: string = fxRust;
