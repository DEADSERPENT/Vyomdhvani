import { describe, expect, it } from "vitest";
import { HELP, HELP_BY_ID, HELP_GROUPS, searchHelp } from "./help";
import { SHORTCUTS } from "./shortcuts";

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

  it("puts every topic under a heading and leads only to topics that exist", () => {
    for (const t of HELP) {
      expect(HELP_GROUPS, t.id).toContain(t.group);
      for (const r of t.related ?? []) { expect(HELP_BY_ID[r], `${t.id} leads to ${r}`).toBeDefined(); expect(r).not.toBe(t.id); }
    }
  });

  it("covers the whole application and promises nothing for later", () => {
    for (const id of ["recording", "editing", "mixing", "projects", "secondscreen", "monitoring", "calibration", "inputs", "hardware", "shortcuts"]) expect(HELP_BY_ID[id], id).toBeDefined();
    const all = HELP.flatMap((t) => [t.title, ...t.body]).join(" ");
    for (const no of [/not part of this version/i, /coming soon/i, /future (version|update)/i, /not yet/i, /\b8D\b/]) expect(all).not.toMatch(no);
  });

  it("finds topics by any words, titles first", () => {
    expect(searchHelp("").length).toBe(HELP.length);
    expect(searchHelp("speaker calibration")[0].id).toBe("calibration");
    expect(searchHelp("zzzz")).toEqual([]);
  });

  it("lists each shortcut once in its group", () => {
    for (const g of SHORTCUTS) expect(new Set(g.keys.map(([k]) => k)).size, g.name).toBe(g.keys.length);
  });

  it("keeps the explanations the screens no longer show", () => {
    const all = HELP.flatMap((t) => t.body).join(" ");
    for (const must of ["not an eight-channel audio format", "cannot recover discrete surround", "generic HRTF is not personalised", "RT60", "never overwritten", "IAudioClient3", "SimpleFreeFieldHRIR"]) {
      expect(all, must).toContain(must);
    }
  });
});
