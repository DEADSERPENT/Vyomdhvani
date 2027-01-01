// Two real screens: the application opens on the one the pointer is on, fits it, and stays sharp when it is moved to the other.
//   node scripts/two-screens-real.mjs <exe> <scratch folder>     needs a second screen; moves the pointer for a moment
// Runs in a profile of its own inside that folder. Nothing is played.
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import puppeteer from "puppeteer-core";
const [exe, dir] = process.argv.slice(2).map((p) => path.resolve(p));
const P = path.join(dir, "profile"), roaming = path.join(P, "AppData", "Roaming"), local = path.join(P, "AppData", "Local");
for (const d of [roaming, local]) fs.mkdirSync(d, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const ps = spawn("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", path.join(path.dirname(fileURLToPath(import.meta.url)), "_win.ps1")], { stdio: ["pipe", "pipe", "inherit"] });
const lines = createInterface({ input: ps.stdout })[Symbol.asyncIterator]();
const win32 = async (c) => { ps.stdin.write(c + "\n"); return (await lines.next()).value; };
const launch = async (port) => {
  const child = spawn(exe, [], { env: { ...process.env, USERPROFILE: P, APPDATA: roaming, LOCALAPPDATA: local, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}`, VYOM_NO_AUTOPLAY: "1" }, stdio: "ignore" });
  let page;
  for (let i = 0; i < 60 && !page; i++) {
    await wait(300);
    try { page = (await (await puppeteer.connect({ browserURL: `http://127.0.0.1:${port}`, defaultViewport: null })).pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash")); } catch { /* not up yet */ }
  }
  if (!page) { child.kill(); throw new Error("the application did not open"); }
  return { child, page };
};
const look = (page) => page.evaluate(async () => {
  const t = window.__TAURI__.window, w = t.getCurrentWindow(), m = await t.currentMonitor(), p = await w.outerPosition(), s = await w.outerSize();
  return {
    visible: await w.isVisible(), max: await w.isMaximized(), x: p.x, y: p.y, w: s.width, h: s.height, mx: m.position.x, scale: m.scaleFactor, area: [m.workArea.position.x, m.workArea.position.y, m.workArea.size.width, m.workArea.size.height],
    dpr: window.devicePixelRatio, inner: [window.innerWidth, window.innerHeight], over: [document.documentElement.scrollWidth - window.innerWidth, document.documentElement.scrollHeight - window.innerHeight],
    canvases: [...document.querySelectorAll("canvas")].map((c) => { const r = c.getBoundingClientRect(); return [c.width / r.width, r.width]; }).filter((c) => c[1] > 40).map((c) => c[0]),
  };
});
const home = (await win32("where")).split(" ");
let port = 9360;
try {
  let first = await launch(port), screens;
  try { screens = await first.page.evaluate(async () => (await window.__TAURI__.window.availableMonitors()).map((m) => ({ x: m.position.x, y: m.position.y, w: m.size.width, h: m.size.height, scale: m.scaleFactor }))); } finally { first.child.kill(); }
  if (screens.length < 2) throw new Error("only one screen is connected");
  for (const [i, s] of screens.entries()) {
    const other = screens[(i + 1) % screens.length], name = (q) => `${q.w} x ${q.h} at ${q.scale * 100}%`;
    await wait(1200);
    await win32(`cursor ${s.x + Math.round(s.w / 2)} ${s.y + Math.round(s.h / 2)}`);
    const { child, page } = await launch(++port);
    try {
      let v = await look(page);
      for (let k = 0; k < 40 && !v.visible; k++) { await wait(200); v = await look(page); }
      await win32(`cursor ${home.join(" ")}`); await wait(1200);
      await page.evaluate(() => [...document.querySelectorAll('[role="alertdialog"] button')].find((b) => b.textContent === "Discard")?.click()); await wait(300);
      const fits = (v) => Math.abs(v.inner[0] * v.dpr - v.area[2]) < 3 && Math.abs(v.inner[1] * v.dpr - v.area[3]) < 3 && v.over.every((o) => o <= 0);
      const sharp = (v) => v.canvases.length > 0 && v.canvases.every((c) => Math.abs(c - Math.min(v.dpr, 2)) < 0.05);
      const say = (v) => `inside ${v.inner.join(" x ")}, scale ${v.dpr}, ${v.canvases.length} canvases`;
      v = await look(page);
      check(`opens on ${name(s)}, maximised and filling it`, v.mx === s.x && v.max && fits(v), say(v));
      await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("04"))?.click()); await wait(900);
      check("  drawings are sharp there", sharp(v = await look(page)), say(v));
      // across as an ordinary window, as by dragging, then maximised on the other one
      await win32(`show ${child.pid} 9`); await wait(500);
      await win32(`move ${child.pid} ${other.x + 20} ${other.y + 20}`); await wait(1200);
      v = await look(page);
      check(`  moved to ${name(other)}: sharp, nothing cut off`, v.mx === other.x && sharp(v) && v.over.every((o) => o <= 0) && v.w <= v.area[2] + 20, `${say(v)}, window ${v.w} x ${v.h}`);
      await win32(`show ${child.pid} 3`); await wait(900);
      v = await look(page);
      check("  maximised there: fills it, sharp", v.mx === other.x && v.max && fits(v) && sharp(v), say(v));
      await page.screenshot({ path: path.join(dir, `two-${i}.png`) });
    } finally { child.kill(); }
  }
} catch (e) { check("run", false, String(e)); } finally { await win32(`cursor ${home.join(" ")}`); ps.stdin.end(); }
console.log(bad ? `${bad} failed` : "all passed"); process.exit(bad ? 1 : 0);
