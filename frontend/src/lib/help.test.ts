import { describe, expect, it } from "vitest";
import { HELP, HELP_BY_ID } from "./help";

describe("Guide content", () => {
  it("has unique ids, titles and real paragraphs for every topic", () => {
    expect(new Set(HELP.map((t) => t.id)).size).toBe(HELP.length);
    expect(new Set(HELP.map((t) => t.title)).size).toBe(HELP.length);
    for (const t of HELP) {
      expect(t.body.length, t.id).toBeGreaterThan(0);
      for (const p of t.body) expect(p.trim().length, t.id).toBeGreaterThan(20);
    }
  });

  it("every Guide link in the screens points at a topic that exists", async () => {
    const mod = "node:fs";
    const fs = (await import(/* @vite-ignore */ mod)) as { readFileSync: (p: string, enc: string) => string; readdirSync: (p: string) => string[] };
    const files = ["src/App.tsx", ...fs.readdirSync("src/pages").map((f) => `src/pages/${f}`), ...fs.readdirSync("src/components").map((f) => `src/components/${f}`)].filter((f) => f.endsWith(".tsx"));
    const used = new Set<string>();
    for (const f of files) {
      const text = fs.readFileSync(f, "utf-8");
      for (const m of text.matchAll(/topic[=:] ?["{]*"([a-z]+)"/g)) used.add(m[1]);
    }
    // the working screens no longer carry inline Guide links (the Guide is its own document), so there may be few or none; any that remain must be valid
    for (const id of used) expect(HELP_BY_ID[id], `Guide topic "${id}" is linked but missing`).toBeDefined();
  });

  it("keeps the explanations the screens no longer show", () => {
    const all = HELP.flatMap((t) => t.body).join(" ");
    for (const must of ["not an eight-channel audio format", "cannot recover discrete surround", "generic HRTF is not personalised", "RT60", "never overwritten", "IAudioClient3", "SimpleFreeFieldHRIR"]) {
      expect(all, must).toContain(must);
    }
  });
});
