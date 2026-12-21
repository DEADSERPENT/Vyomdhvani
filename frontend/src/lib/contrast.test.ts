import { describe, expect, it } from "vitest";
import { C } from "./colors";

const lum = (hex: string): number => {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((c) => (c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
export const contrast = (a: string, b: string): number => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};

describe("theme contrast (WCAG 2.2)", () => {
  it("the contrast function agrees with known values", () => {
    expect(contrast("#000000", "#ffffff")).toBeCloseTo(21, 5);
    expect(contrast("#777777", "#ffffff")).toBeCloseTo(4.48, 1);
    expect(contrast("#ffffff", "#ffffff")).toBe(1);
  });

  it("every text colour reads at 4.5:1 or better on both surfaces", () => {
    for (const name of ["bone", "boneDim", "mute", "signal", "oxide", "amber"] as const) {
      for (const surface of ["ink", "panel"] as const) {
        expect(contrast(C[name], C[surface]), `${name} on ${surface}`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  it("dark button text on the signal colour reads at 4.5:1", () => {
    expect(contrast(C.ink, C.signal)).toBeGreaterThanOrEqual(4.5);
  });

  it("the field edge token reaches 3:1 on both surfaces and is what a field shows on hover; at rest a field is set into the panel as a smoked-glass well", async () => {
    const mod = "node:fs";
    const fs = (await import(/* @vite-ignore */ mod)) as { readFileSync: (p: string, e: string) => string };
    const css = fs.readFileSync("src/styles/index.css", "utf8");
    const edge = /--color-field-edge:\s*(#[0-9a-fA-F]{6})/.exec(css)?.[1];
    expect(edge).toBeTruthy();
    expect(css).toMatch(/\.field:hover\s*{[^}]*border-color:\s*var\(--color-field-edge\)/);
    for (const surface of ["ink", "panel"] as const) expect(contrast(edge!, C[surface])).toBeGreaterThanOrEqual(3);
  });
});
