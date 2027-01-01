// More than one screen, in the real application: where it opens, the size it fits, and canvases staying sharp when the scale changes.
//   node scripts/screens-real.mjs <exe> <scratch folder>
// The application runs in a profile of its own inside that folder, so it neither reads nor writes the user's data. Nothing is played.
// A change of screen scale is imitated through the browser's own device metrics, so one screen is enough to run this.
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";
const [exe, dir] = process.argv.slice(2).map((p) => path.resolve(p));
const PORT = process.env.PORT ?? "9351";
const profile = path.join(dir, "profile"), roaming = path.join(profile, "AppData", "Roaming"), local = path.join(profile, "AppData", "Local");
for (const d of [roaming, local]) fs.mkdirSync(d, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const child = spawn(exe, [], { env: { ...process.env, USERPROFILE: profile, APPDATA: roaming, LOCALAPPDATA: local, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`, VYOM_NO_AUTOPLAY: "1" }, stdio: "ignore" });
try {
  let page;
  for (let i = 0; i < 80 && !page; i++) {
    await wait(300);
    try { page = (await (await puppeteer.connect({ browserURL: `http://127.0.0.1:${PORT}`, defaultViewport: null })).pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash")); } catch { /* not up yet */ }
  }
  if (!page) throw new Error("the application did not open");
  const win = () => page.evaluate(async () => {
    const t = window.__TAURI__.window, w = t.getCurrentWindow(), m = await t.currentMonitor();
    return { visible: await w.isVisible(), max: await w.isMaximized(), pos: await w.outerPosition(), size: await w.outerSize(), area: m.workArea, screens: (await t.availableMonitors()).length, inner: [window.innerWidth, window.innerHeight], dpr: window.devicePixelRatio, scale: m.scaleFactor };
  });
  let w = await win();
  for (let i = 0; i < 60 && !w.visible; i++) { await wait(250); w = await win(); }
  await wait(1000); w = await win();
  const cx = w.pos.x + w.size.width / 2, cy = w.pos.y + w.size.height / 2, a = w.area;
  check("opens maximised, on one screen", w.visible && w.max && cx > a.position.x && cx < a.position.x + a.size.width && cy > a.position.y && cy < a.position.y + a.size.height, `${w.screens} screen(s), inside ${w.inner.join(" x ")}, scale ${w.scale}`);
  check("an ordinary screen is not zoomed", Math.abs(w.dpr - w.scale) < 0.01, `${w.dpr}`);

  const inv = (c, x) => page.evaluate((c, x) => window.__TAURI_INTERNALS__.invoke(c, x), c, x ?? {});
  await inv("studio_new");
  await inv("studio_do", { op: { op: "addTrack" } }).catch(() => {});
  await page.reload(); await page.waitForSelector("nav button"); await wait(1200);
  const cdp = await page.createCDPSession();
  const ratios = () => page.$$eval("canvas", (cs) => cs.map((c) => { const r = c.getBoundingClientRect(); return { k: c.width / r.width, w: r.width }; }).filter((x) => x.w > 40));
  for (const no of ["02", "04", "08"]) {
    await page.evaluate((no) => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith(no))?.click(), no); await wait(900);
    const size = await page.evaluate(() => [window.innerWidth, window.innerHeight]);
    const seen = [];
    // the same layout size at another density: nothing resizes, so only a redraw for the scale can keep it sharp
    for (const s of [1, 2, 1.25]) {
      // back to the real screen between two scales: the browser reports only the first of several imitated in a row
      await cdp.send("Emulation.clearDeviceMetricsOverride"); await wait(300);
      await cdp.send("Emulation.setDeviceMetricsOverride", { width: size[0], height: size[1], deviceScaleFactor: s, mobile: false }); await wait(500);
      for (const r of await ratios()) seen.push([s, r.k]);
    }
    await cdp.send("Emulation.clearDeviceMetricsOverride"); await wait(300);
    // the star dust of the empty Bench is drawn at 1.25 at most, on purpose
    const off = seen.filter(([s, k]) => Math.abs(k - (no === "08" ? Math.min(s, 1.25) : s)) > 0.05);
    check(`page ${no}: canvases follow the screen's scale`, seen.length > 0 && !off.length, `${seen.length} readings, ${off.length} off${off.length ? ` ${JSON.stringify(off.slice(0, 4))}` : ""}`);
  }
  // the smallest layout: nothing runs off the side
  await cdp.send("Emulation.setDeviceMetricsOverride", { width: 1280, height: 680, deviceScaleFactor: 1, mobile: false }); await wait(500);
  const over = await page.evaluate(() => [document.documentElement.scrollWidth, document.documentElement.scrollHeight]);
  check("the smallest layout fits", over[0] <= 1280 && over[1] <= 680, over.join(" x "));
  await cdp.send("Emulation.clearDeviceMetricsOverride");
} catch (e) { check("run", false, String(e)); } finally { child.kill(); }
console.log(bad ? `${bad} failed` : "all passed");
process.exit(bad ? 1 : 0);
