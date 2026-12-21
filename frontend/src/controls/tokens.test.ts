import { describe, expect, it } from "vitest";
import { source } from "./testSources";
import { applyControlTokens, TOKENS, zoneFor } from "./tokens";

const read = (f: string) => source(f.startsWith("controls/") ? `./${f.slice(9)}` : `../${f}`);

describe("design tokens", () => {
  it("publishes every custom property the stylesheet and the controls read", () => {
    const root = document.createElement("div");
    applyControlTokens(root);
    const used = new Set<string>();
    for (const f of ["styles/index.css", "controls/NumericEntry.tsx", "controls/Knob.tsx", "controls/Fader.tsx", "controls/Switches.tsx"]) {
      for (const m of read(f).matchAll(/var\((--ctl-[a-z-]+)/g)) used.add(m[1]);
    }
    expect(used.size).toBeGreaterThan(2);
    for (const name of used) expect(root.style.getPropertyValue(name), name).not.toBe("");
    expect(root.style.getPropertyValue("--ctl-knob-size")).toBe(`${TOKENS.knob.size}px`);
  });

  it("the controls draw their dimensions, timing and meter behaviour from the tokens, not from literals", () => {
    for (const f of ["Knob", "Fader", "Switches", "Meters", "scales"]) expect(read(f === "scales" ? "controls/scales.ts" : `controls/${f}.tsx`), f).toContain("TOKENS");
    const knob = read("controls/Knob.tsx");
    expect(knob).not.toMatch(/size = 56|ticks = 11|SWEEP = 270/);
    const fader = read("controls/Fader.tsx");
    expect(fader).not.toMatch(/height = 150|capH = 22/);
    const meters = read("controls/Meters.tsx");
    expect(meters).not.toMatch(/floorDb = -60|holdMs = 1400|fallDbPerSec = 22/);
  });

  it("meter zones run from the hottest level down and cover every level", () => {
    expect(zoneFor(0)).toBe("signal");
    expect(zoneFor(-2.9)).toBe("signal");
    expect(zoneFor(-3)).toBe("amber");
    expect(zoneFor(-9)).toBe("bone");
    expect(zoneFor(-8.9)).toBe("amber");
    expect(zoneFor(-20)).toBe("oxide");
    expect(zoneFor(-19.9)).toBe("bone");
    expect(zoneFor(-200)).toBe("oxide");
    const above = TOKENS.meter.zones.map((z) => z.above);
    expect([...above].sort((a, b) => b - a)).toEqual(above);
  });

  it("uses only colour roles that exist in the theme", () => {
    const css = read("styles/index.css");
    for (const role of Object.values(TOKENS.roles)) expect(css, role).toContain(`--color-${role}:`);
    for (const z of TOKENS.meter.zones) expect(css, z.color).toContain(`--color-${z.color}:`);
  });

  it("is dimensionally sound", () => {
    expect(TOKENS.knob.fineRatio).toBeGreaterThan(1);
    expect(TOKENS.knob.sweepDeg).toBeLessThan(360);
    expect(TOKENS.fader.capHeight).toBeLessThan(TOKENS.fader.height);
    expect(TOKENS.switch.heightSmall).toBeLessThanOrEqual(TOKENS.switch.height);
    expect(TOKENS.meter.floorDb).toBeLessThan(TOKENS.meter.clipThresholdDb);
  });
});
