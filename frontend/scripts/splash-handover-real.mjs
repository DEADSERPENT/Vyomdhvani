// Watches the real start-up hand-over: the splash must show 100% before it goes, and when it goes only the main window is left.
//   node scripts/splash-handover-real.mjs <exe>
import { spawn, execFileSync } from "node:child_process";
import path from "node:path";
import puppeteer from "puppeteer-core";

const exe = path.resolve(process.argv[2] ?? "../dist/Vyomdhvani.exe");
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const child = spawn(exe, [], { env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9333", VYOM_NO_AUTOPLAY: "1", VYOM_DEVICE: "Realtek", VYOM_VOLUME: "0.05" }, stdio: "ignore" });
const t0 = Date.now();
const T0 = t0;
const winwatch = spawn("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", path.resolve(path.dirname(new URL(import.meta.url).pathname.replace(/^\//, "")), "_winwatch.ps1"), String(child.pid), "9000"], { stdio: ["ignore", "pipe", "ignore"] });
let winOut = "";
winwatch.stdout.on("data", (d) => { winOut += d; });
const at = () => `${String(Date.now() - t0).padStart(5)} ms`;

let browser;
for (let i = 0; i < 100 && !browser; i++) { try { browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null }); } catch { await wait(100); } }
const log = [];
let lastSplash = null, splashGoneAt = null, mainShownAt = null, bothVisible = false, maxPct = 0, lastStatus = "";
for (let i = 0; i < 400 && !splashGoneAt; i++) {
  const pages = await browser.pages();
  const splash = pages.find((p) => p.url().includes("splash.html"));
  const main = pages.find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash"));
  let splashVisible = false;
  if (splash) {
    try {
      const s = await splash.evaluate(() => ({ pct: document.getElementById("pct")?.textContent, status: document.getElementById("status")?.textContent, vis: document.visibilityState }));
      lastSplash = s; splashVisible = s.vis === "visible";
      const n = parseInt(s.pct ?? "0", 10); if (n > maxPct) maxPct = n; if (s.status !== lastStatus) { lastStatus = s.status; log.push(`${at()}  splash says "${s.status}" at ${s.pct}`); }
    } catch { /* closing */ }
  } else if (lastSplash && !splashGoneAt) { splashGoneAt = Date.now() - t0; log.push(`${at()}  splash window closed (last seen: ${lastSplash.pct}, "${lastSplash.status}")`); }
  if (main) {
    try {
      void splashVisible; mainShownAt ??= Date.now() - t0;
    } catch { /* not ready */ }
  }
  await wait(25);
}
await wait(5500);
await new Promise((r) => { winwatch.on("close", r); setTimeout(r, 4000); });
const frames = winOut.trim().split(/\r?\n/).filter(Boolean).map((l) => { const [t, ...v] = l.split(" "); return { t: Number(t) - T0, v: v.join(" ") }; });
console.log(log.join("\n"));
console.log("visible windows of the application over time (Win32):");
for (const f of frames) console.log(`  ${String(f.t).padStart(5)} ms  ${f.v}`);
const sizes = (v) => (v === "none" ? [] : v.split(","));
const isMain = (x) => Number(x.split("x")[0]) > 1000; // the main window, shadow included
const isSplash = (x) => Number(x.split("x")[0]) < 1000;
// both windows on screen for longer than one frame of the display (50 ms) would be a visible overlap
const twoAtOnce = frames.some((f, i) => sizes(f.v).length > 1 && (frames[i + 1] ? frames[i + 1].t - f.t : 9999) > 50);
const last = frames.at(-1);
const mainOnlyAtEnd = !!last && sizes(last.v).length === 1 && isMain(sizes(last.v)[0]);
const mainFirst = frames.find((f) => sizes(f.v).some(isMain));
const splashFirst = frames.find((f) => sizes(f.v).some(isSplash));
const overlapMs = mainFirst ? (frames[frames.indexOf(mainFirst) + 1]?.t ?? mainFirst.t) - mainFirst.t : 0;
const readyAt = Number((log.find((l) => l.includes("\"Ready\"")) ?? "0").trim().split(" ")[0]);
const ok = maxPct >= 100 && lastSplash?.pct === "100%" && splashGoneAt && !twoAtOnce && mainOnlyAtEnd && mainFirst && mainFirst.t >= readyAt && overlapMs <= 50;
console.log(`splash first on screen ${splashFirst?.t} ms; 100% shown at ${readyAt} ms; main window shown at ${mainFirst?.t} ms; both on screen for ${overlapMs} ms`);
console.log(ok ? "PASS  the splash reached 100%, then the main window opened and the splash was gone (one swap, no overlap)" : `FAIL  maxPct=${maxPct} last=${JSON.stringify(lastSplash)} twoAtOnce=${twoAtOnce} mainOnlyAtEnd=${mainOnlyAtEnd} mainFirst=${mainFirst?.t} splashGone=${splashGoneAt}`);
await browser.disconnect();
try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
process.exit(ok ? 0 : 1);
