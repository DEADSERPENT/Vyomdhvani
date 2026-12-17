// Drives the running desktop app (WebView2 on --remote-debugging-port=9333) through the A/B settings slot workflow.
//   set WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333, launch Vyomdhvani.exe, then: node scripts/slots-check.mjs [shotDir]
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";

const OUT = process.argv[2] ?? "slots-shots";
fs.mkdirSync(OUT, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null });
const page = (await browser.pages()).find((p) => p.url().includes("tauri.localhost"));
const results = [];
const check = (name, ok, detail = "") => { results.push({ name, ok, detail }); console.log(`${ok ? "PASS" : "FAIL"}  ${name}${detail ? "  — " + detail : ""}`); };

const nav = (n) => page.evaluate((n) => [...document.querySelectorAll("nav button")].find((b) => b.textContent.replace(/\s/g, "").startsWith(n))?.click(), n);
const bar = () => page.evaluate(() => {
  const g = document.querySelector("[aria-label='Settings A/B slots']");
  if (!g) return null;
  const btns = [...g.querySelectorAll("button")];
  const byTitle = (t) => btns.find((b) => b.title.startsWith(t));
  const slot = (id) => { const b = btns.find((x) => x.getAttribute("aria-pressed") !== null && x.textContent.trim().startsWith(id)); return b ? { text: b.textContent.trim(), on: b.getAttribute("aria-pressed") === "true", disabled: b.disabled } : null; };
  return { a: slot("A"), b: slot("B"), diff: g.querySelector("span.label")?.textContent ?? "", copyDisabled: byTitle("Copy A to B")?.disabled, swapDisabled: byTitle("Swap")?.disabled, clearDisabled: byTitle("Clear")?.disabled, rect: g.getBoundingClientRect().toJSON(), scrollW: g.scrollWidth, clientW: g.clientWidth };
});
const click = (title) => page.evaluate((t) => [...document.querySelectorAll("[aria-label='Settings A/B slots'] button")].find((b) => b.title.startsWith(t))?.click(), title);
const clickSlot = (id) => page.evaluate((id) => [...document.querySelectorAll("[aria-label='Settings A/B slots'] button")].find((b) => b.getAttribute("aria-pressed") !== null && b.textContent.trim().startsWith(id))?.click(), id);
const shot = (name) => page.screenshot({ path: path.join(OUT, name + ".png") });
const gainText = () => page.evaluate(() => { const f = document.querySelector(".fader"); return f?.getAttribute("aria-valuetext") ?? f?.querySelector("[role=slider]")?.getAttribute("aria-valuetext") ?? null; });

export { page, browser, wait, nav, bar, click, clickSlot, shot, check, results, gainText, OUT };

if (process.argv.includes("--probe")) {
  await nav("04");
  await wait(800);
  console.log(JSON.stringify(await bar(), null, 1));
  console.log(await gainText());
  await shot("probe-eq");
  await browser.disconnect();
}
