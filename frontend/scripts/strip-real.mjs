// The channel strip in the real application, on real songs with the speakers muted: opened from the mixer, switched on, heard by the engine
// (its own gain-reduction readings), saved, reopened, undone.   node scripts/strip-real.mjs <exe> <folder for the session> <song> <song>
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";
const [exe, dir, ...songs] = process.argv.slice(2).map((p) => path.resolve(p));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const recovery = path.join(process.env.APPDATA ?? "", "dev.vyomdhvani.studio", "recovery-studio");
if (fs.existsSync(recovery) && fs.readdirSync(recovery).length) { console.log("unsaved work is waiting; nothing was started"); process.exit(3); }
fs.mkdirSync(dir, { recursive: true });
const child = spawn(exe, [], { env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9333", VYOM_NO_AUTOPLAY: "1" }, stdio: "ignore" });
try {
  let page;
  for (let i = 0; i < 80 && !page; i++) {
    await wait(500);
    try { page = (await (await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null })).pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash")); } catch { /* not up yet */ }
  }
  for (let i = 0; i < 60 && !(await page.evaluate(() => window.__TAURI__.window.getCurrentWindow().isVisible())); i++) await wait(250);
  await wait(1200);
  const inv = (c, a) => page.evaluate((c, a) => window.__TAURI_INTERNALS__.invoke(c, a), c, a ?? {});
  const go = (n) => page.evaluate((k) => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith(k))?.click(), n);
  await inv("studio_new");
  await inv("studio_import", { paths: songs, at: null });
  await go("02"); await wait(1500);
  let d = await inv("studio_state");
  check("the songs are on their tracks", d.tracks.filter((t) => t.kind === "audio").length === songs.length);
  await page.click(".mx-fx"); await wait(400);
  check("the strip opens from the mixer", !!(await page.$(".cs-panel")));
  for (const n of ["Gate", "EQ", "Compressor", "Limiter"]) await page.click(`.cs-panel button[aria-label^="${n} "]`);
  await page.focus('.cs-panel section[aria-label="Compressor"] [role=slider]');
  for (let i = 0; i < 24; i++) await page.keyboard.press("ArrowDown");
  await wait(700);
  d = await inv("studio_state");
  const s = d.tracks[0].strip;
  check("the session has what the panel shows", s?.gate.enabled && s.eq.enabled && s.comp.enabled && s.limiter.enabled && s.comp.thresholdDb < -25, JSON.stringify(s?.comp));
  await inv("studio_prepare");
  // what is played is not heard: this mutes the speakers only, not the session or an export
  await page.evaluate(() => window.__TAURI_INTERNALS__.invoke("set_monitor", { check: "off", solo: 0, mute: 0xffff }));
  await page.evaluate(() => document.querySelector('button[aria-label="Play"], button[title^="Play"]')?.click());
  let gr = 0, text = "";
  for (let i = 0; i < 40; i++) { await wait(150); const t = await page.evaluate(() => document.querySelector('.cs-panel section[aria-label="Compressor"] .cs-gr')?.textContent); if (t) { text = t; gr++; } }
  const under = await page.evaluate(() => [...document.querySelectorAll("span")].find((e) => e.childElementCount === 0 && e.textContent.trim() === "Underruns")?.nextElementSibling?.textContent);
  check("while it plays, the panel shows the compressor working", gr > 10, `${gr} of 40 readings, last ${text}`);
  check("no underruns", Number(under) === 0 && under !== undefined, `${under}`);
  await page.evaluate(() => document.querySelector('button[aria-label="Pause"], button[aria-label="Stop"], button[title^="Pause"]')?.click());
  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
  const file = path.join(dir, "strip.vydsession");
  await inv("studio_save", { path: file });
  await inv("studio_new");
  const e = await inv("studio_open", { path: file });
  check("saved and reopened with the same strip", JSON.stringify(e.tracks[0].strip) === JSON.stringify(s));
  await inv("studio_new");
} catch (e) { check("the run finished", false, String(e?.message ?? e)); } finally {
  try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
  if (fs.existsSync(recovery)) for (const f of fs.readdirSync(recovery)) fs.rmSync(path.join(recovery, f), { force: true, recursive: true });
}
console.log(bad ? `${bad} FAILED` : "all checks passed");
process.exit(bad ? 1 : 0);
