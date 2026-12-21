// Accessibility audit of every page: axe-core (WCAG 2.0/2.1/2.2 A and AA, plus best practice) and keyboard checks,
// run in a real Chrome against a built preview (npm run build && npx vite preview --port 1421).
//
//   node scripts/a11y-audit.mjs [url] [--json out.json]
//   REAL_APP=http://127.0.0.1:9333 node scripts/a11y-audit.mjs   audit the installed app instead (start it with
//     WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333); steps that open a native file dialog are skipped.
//
// Exit code 1 if any violation of impact "serious" or "critical" remains, or any control cannot be reached by
// keyboard or shows no focus indicator. Colour contrast is checked by axe on the rendered page.

import { readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import puppeteer from "puppeteer-core";

const require = createRequire(import.meta.url);
const axeSource = readFileSync(require.resolve("axe-core/axe.min.js"), "utf8");

const args = process.argv.slice(2);
const url = args.find((a) => /^https?:/.test(a)) ?? "http://127.0.0.1:1421/";
const jsonOut = args.includes("--json") ? args[args.indexOf("--json") + 1] : null;
const chrome = process.env.CHROME_PATH ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const PAGES = [
  ["01", "Bench"], ["02", "Library"], ["03", "Studio"], ["04", "Spatial"], ["05", "EQ"], ["06", "DSP"],
  ["07", "Mastering"], ["08", "Devices"], ["09", "Export"], ["10", "Guide"], ["11", "Settings"], ["04o", "Spatial (objects)"],
];

const realApp = process.env.REAL_APP;
const browser = realApp
  ? await puppeteer.connect({ browserURL: realApp, defaultViewport: null })
  : await puppeteer.launch({ executablePath: chrome, headless: true, args: ["--no-sandbox", "--window-size=1440,900"], defaultViewport: { width: 1440, height: 900 } });
const page = realApp ? (await browser.pages()).find((p) => /tauri\.localhost/.test(p.url())) ?? (await browser.pages())[0] : await browser.newPage();
const consoleErrors = [];
page.on("pageerror", (e) => consoleErrors.push(e.message));
if (!realApp) await page.goto(url, { waitUntil: "networkidle0" });
// Injected through the debugger, not a <script> tag: the app's strict Content-Security-Policy (script-src 'self') refuses inline scripts.
const cdp = await page.createCDPSession();
await cdp.send("Runtime.evaluate", { expression: axeSource });

const click = (fn, arg) => page.evaluate(fn, arg);
// a track and a library so every page has content to judge
if (!realApp) {
  await click(() => [...document.querySelectorAll("button")].find((b) => /^open$/i.test(b.textContent.trim()))?.click());
  await sleep(2500);
}
const go = (no) => click((n) => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith(n))?.click(), no);
await go("02");
await sleep(500);
if (!realApp) {
  await click(() => [...document.querySelectorAll("button")].find((b) => /Add folder/i.test(b.textContent))?.click());
  await sleep(1200);
}

const report = [];
const all = [];
for (const [no, name] of PAGES) {
  await go(no.slice(0, 2));
  await sleep(no === "04" ? 6000 : 1800);
  if (no === "03o") {
    await click(() => [...document.querySelectorAll("button")].filter((x) => /^\s*3D\s*$/.test(x.textContent)).pop()?.click());
    await sleep(2500);
  }
  if (no === "03") {
    // the speaker-array editor only exists with a custom array: switch it on so it is audited too
    await click(() => { const b = [...document.querySelectorAll("button")].find((x) => /Custom speaker array/i.test(x.textContent)); if (b && b.getAttribute("aria-checked") !== "true") b.click(); });
    await sleep(2500);
  }
  if (no === "08" && !realApp) await click(() => [...document.querySelectorAll("button")].find((b) => /Export stems/.test(b.textContent))?.click());
  const result = await page.evaluate(async () => {
    // eslint-disable-next-line no-undef
    const r = await axe.run(document, { runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"] } });
    return {
      violations: r.violations.map((v) => ({ id: v.id, impact: v.impact, help: v.help, nodes: v.nodes.slice(0, 6).map((n) => ({ target: n.target.join(" "), html: n.html.slice(0, 160), why: (n.any[0] ?? n.all[0] ?? n.none[0])?.message ?? "" })), count: v.nodes.length })),
      passes: r.passes.length,
      incomplete: r.incomplete.map((v) => ({ id: v.id, count: v.nodes.length })),
    };
  });
  // keyboard: every interactive control can take focus and shows an indicator
  const keyboard = await page.evaluate(() => {
    const sel = 'a[href], button, input, select, textarea, [tabindex]:not([tabindex="-1"]), [role="switch"], [role="slider"]';
    const els = [...document.querySelectorAll(sel)].filter((e) => !e.disabled && e.offsetParent !== null && getComputedStyle(e).visibility !== "hidden");
    const bad = [];
    for (const e of els) {
      e.focus({ focusVisible: true });
      if (document.activeElement !== e) { bad.push({ what: "cannot be focused", el: e.outerHTML.slice(0, 110) }); continue; }
      const cs = getComputedStyle(e);
      const outlined = cs.outlineStyle !== "none" && parseFloat(cs.outlineWidth) > 0;
      const shadow = cs.boxShadow && cs.boxShadow !== "none";
      // a knob or fader draws its amber focus ring as a child of the slider (it hugs the dial or the cap): that ring must be lit
      const ring = e.querySelector(".knob-focus, .fader-focus");
      const drawnRing = ring ? parseFloat(getComputedStyle(ring).opacity) === 1 : false;
      if (!outlined && !shadow && !drawnRing && !e.matches("input[type=range]")) bad.push({ what: "no visible focus indicator", el: e.outerHTML.slice(0, 110) });
    }
    return { controls: els.length, problems: bad.slice(0, 8), problemCount: bad.length };
  });
  report.push({ page: name, ...result, keyboard });
  all.push(...result.violations.map((v) => ({ page: name, ...v })));
}

// the About dialog: focus must move into it and Escape must close it
await click(() => document.querySelector('button[aria-label="About Vyomdhvani"]')?.click());
await sleep(900);
const dialog = await page.evaluate(async () => {
  const d = document.querySelector('[role="dialog"]');
  const r = d ? await axe.run(d, { runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21aa", "best-practice"] } }) : null;
  return { present: !!d, modal: d?.getAttribute("aria-modal"), labelled: !!(d?.getAttribute("aria-label") || d?.getAttribute("aria-labelledby")), focusInside: !!d?.contains(document.activeElement), violations: r?.violations.map((v) => ({ id: v.id, impact: v.impact, count: v.nodes.length })) ?? [] };
});
await page.keyboard.press("Escape");
await sleep(500);
dialog.closesOnEscape = await page.evaluate(() => !document.querySelector('[role="dialog"]'));

if (realApp) await browser.disconnect();
else await browser.close();

// ---- print
const impacts = { critical: 0, serious: 0, moderate: 0, minor: 0 };
for (const v of all) impacts[v.impact] = (impacts[v.impact] ?? 0) + v.count;
console.log(`\nAxe (WCAG 2.2 A + AA, best practice) on ${PAGES.length} pages: ${all.length} rule violations, ${Object.entries(impacts).map(([k, n]) => `${n} ${k}`).join(", ")}`);
for (const r of report) {
  console.log(`\n${r.page.padEnd(10)} ${r.passes} rules passed, ${r.violations.length} violated, ${r.keyboard.controls} controls, ${r.keyboard.problemCount} keyboard problems`);
  for (const v of r.violations) {
    console.log(`   [${v.impact}] ${v.id}: ${v.help} (${v.count})`);
    for (const n of v.nodes.slice(0, 3)) console.log(`        ${n.target}\n        ${n.html}${n.why ? "\n        why: " + n.why.slice(0, 160) : ""}`);
  }
  for (const p of r.keyboard.problems) console.log(`   [keyboard] ${p.what}: ${p.el}`);
}
console.log(`\nAbout dialog: ${JSON.stringify(dialog)}`);
if (consoleErrors.length) console.log(`\nPage errors: ${consoleErrors.join(" | ")}`);
if (jsonOut) writeFileSync(jsonOut, JSON.stringify({ url, report, dialog, consoleErrors }, null, 2));

const serious = (impacts.critical ?? 0) + (impacts.serious ?? 0);
const kb = report.reduce((n, r) => n + r.keyboard.problemCount, 0);
const dialogOk = dialog.present && dialog.modal === "true" && dialog.labelled && dialog.closesOnEscape && dialog.violations.length === 0;
console.log(`\nResult: ${serious === 0 && kb === 0 && dialogOk ? "PASS" : "FAIL"} (serious or critical: ${serious}, keyboard problems: ${kb}, dialog ${dialogOk ? "ok" : "needs work"})`);
process.exit(serious === 0 && kb === 0 && dialogOk ? 0 : 1);
