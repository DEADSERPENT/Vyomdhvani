// Layout check in the real application: every page at several window sizes, with the eight tracks of Test Audio/ in the Studio.
// Reports a page that scrolls, a region that scrolls, a control outside the window, an element cut by its own panel and a
// control drawn over another. Nothing is played.
//   node scripts/layout-real.mjs <exe> <log>
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import puppeteer from "puppeteer-core";

const exe = path.resolve(process.argv[2] ?? "../dist/Vyomdhvani.exe");
const logFile = path.resolve(process.argv[3] ?? "layout-real.log");
const here = path.dirname(fileURLToPath(import.meta.url));
const audioDir = path.resolve(here, "../../Test Audio");
const files = fs.readdirSync(audioDir).filter((f) => /\.(mp3|m4a|flac|wav|ogg)$/i.test(f)).sort().map((f) => path.join(audioDir, f));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const SIZES = [[1280, 680], [1366, 700], [1536, 800], [1600, 900], [1920, 1000]];
const NAMES = ["bench", "library", "studio", "spatial", "eq", "dsp", "mastering", "devices", "export", "guide", "settings"];

const child = spawn(exe, [], { env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9333", VYOM_NO_AUTOPLAY: "1", VYOM_DEVICE: "Realtek", VYOM_VOLUME: "0.05" }, stdio: "ignore" });
let browser, page;
for (let i = 0; i < 80 && !page; i++) {
  await wait(500);
  try {
    browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null });
    page = (await browser.pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash"));
  } catch { /* not up yet */ }
}
if (!page) throw new Error("the application did not start");
await wait(2500);
const cdp = await page.createCDPSession();
const { windowId } = await cdp.send("Browser.getWindowForTarget");
const lines = [`Layout in the real application, ${new Date().toDateString()}: ${NAMES.length} pages at ${SIZES.length} window sizes, Studio with ${files.length} real tracks. Nothing is played.`, ""];
let issues = 0;
const nav = (n) => page.evaluate((n) => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith(n))?.click(), n);

await nav("03"); await wait(600);
await page.evaluate((paths) => window.__TAURI_INTERNALS__.invoke("studio_import", { paths, at: null }), files);
await nav("01"); await wait(500);

for (const [w, h] of SIZES) {
  // the window manager can ignore a resize that follows another one closely: ask again until the window is the size wanted
  let actual = [0, 0];
  for (let tries = 0; tries < 5; tries++) {
    await cdp.send("Browser.setWindowBounds", { windowId, bounds: { windowState: "normal", width: w + 40, height: h + 40 } });
    await wait(500);
    await cdp.send("Browser.setWindowBounds", { windowId, bounds: { windowState: "normal", width: w, height: h } });
    await wait(900);
    actual = await page.evaluate(() => [innerWidth, innerHeight]);
    if (actual[0] === w && actual[1] === h) break;
  }
  if (actual[0] !== w || actual[1] !== h) { lines.push(`${w}x${h}: could not set the window to this size (got ${actual[0]}x${actual[1]}); not counted`); issues++; continue; }
  const found = [];
  for (let i = 0; i < NAMES.length; i++) {
    await nav(String(i + 1).padStart(2, "0")); await wait(i === 2 ? 1800 : 1000);
    // the zoom stays where the user left it when a window is resized: press Fit, as a user would, before measuring the Studio
    if (i === 2) { await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /^fit$/i.test(b.textContent.trim()))?.click()); await wait(700); }
    const r = await page.evaluate(() => {
      const vw = innerWidth, vh = innerHeight, out = [];
      const root = document.documentElement;
      if (root.scrollHeight > vh + 1 || root.scrollWidth > vw + 1) out.push(`the page scrolls (${root.scrollWidth - vw} across, ${root.scrollHeight - vh} down)`);
      const vis = (e) => { const r = e.getBoundingClientRect(), c = getComputedStyle(e); return r.width > 0 && r.height > 0 && c.visibility !== "hidden" && c.display !== "none"; };
      const name = (e) => (e.getAttribute("aria-label") || e.textContent || e.tagName).replace(/\s+/g, " ").trim().slice(0, 34);
      for (const e of document.querySelectorAll("main *")) {
        if (!vis(e)) continue;
        const c = getComputedStyle(e);
        if (e.tagName === "TEXTAREA") continue; // a log or report scrolls its own text
        if (/(auto|scroll)/.test(c.overflowY) && e.scrollHeight > e.clientHeight + 3) out.push(`a region scrolls down by ${e.scrollHeight - e.clientHeight}px (${(typeof e.className === "string" ? e.className : "").split(" ").slice(0, 3).join(".")})`);
        if (/(auto|scroll)/.test(c.overflowX) && e.scrollWidth > e.clientWidth + 3) out.push(`a region scrolls sideways by ${e.scrollWidth - e.clientWidth}px`);
      }
      for (const e of document.querySelectorAll("button, input, select, [role=slider]")) {
        if (!vis(e) || e.closest("[aria-hidden=true]")) continue;
        const r = e.getBoundingClientRect();
        let inScroller = false;
        for (let q = e.parentElement; q && q !== document.body; q = q.parentElement) { const c = getComputedStyle(q); if (/(auto|scroll)/.test(c.overflowY) && q.scrollHeight > q.clientHeight + 1) inScroller = true; }
        if (!inScroller && (r.right > vw + 1 || r.left < -1 || r.bottom > vh + 1)) out.push(`control outside the window: "${name(e)}"`);
      }
      const clipper = (e) => { for (let p = e.parentElement; p && p !== document.body; p = p.parentElement) { const c = getComputedStyle(p); if (/(hidden|clip)/.test(c.overflowX + c.overflowY)) return p; } return null; };
      for (const e of document.querySelectorAll("main button, main input, main select, main h2, main canvas")) {
        if (!vis(e) || e.closest("[aria-hidden=true]")) continue;
        const p = clipper(e);
        if (!p || /(auto|scroll)/.test(getComputedStyle(p).overflowX + getComputedStyle(p).overflowY)) continue;
        let scrolled = false;
        for (let q = e.parentElement; q && q !== p; q = q.parentElement) { const c = getComputedStyle(q); if (/(auto|scroll)/.test(c.overflowX + c.overflowY) && (q.scrollHeight > q.clientHeight + 1 || q.scrollWidth > q.clientWidth + 1)) scrolled = true; }
        if (scrolled) continue;
        const r = e.getBoundingClientRect(), q = p.getBoundingClientRect();
        if (r.right > q.right + 2 || r.bottom > q.bottom + 2 || r.left < q.left - 2 || r.top < q.top - 2) out.push(`cut by its panel: "${name(e)}"`);
      }
      return [...new Set(out)].slice(0, 6);
    });
    for (const f of r) { if (NAMES[i] === "guide" && /scrolls/.test(f)) continue; found.push(`  [${NAMES[i]}] ${f}`); }
  }
  issues += found.length;
  lines.push(`${w}x${h} (window ${actual[0]}x${actual[1]}): ${found.length ? found.length + " issue(s)" : "clean"}`, ...found);
}
lines.push("", issues ? `${issues} ISSUE(S)` : "all pages clean at every size (the Guide is a reading page and scrolls by design)");
console.log(lines.join("\n"));
fs.writeFileSync(logFile, lines.join("\n") + "\n");
await browser.disconnect();
try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
// the app was killed with test tracks in the Studio: its crash autosave must not greet the next real start
try {
  const dir = path.join(process.env.APPDATA ?? "", "dev.vyomdhvani.studio", "recovery-studio");
  for (const f of fs.readdirSync(dir)) fs.rmSync(path.join(dir, f), { force: true, recursive: true });
} catch { /* nothing kept */ }
process.exit(issues ? 1 : 0);
