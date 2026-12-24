// The Studio's mix exported by the real application, on 20 s of two real songs with the speakers muted, while it plays and is edited.
//   node scripts/mix-export-real.mjs <exe> <folder: a.wav and b.wav at 48 kHz in it; the exports go beside them>
// tools/mix-export-check.py then judges the files with libsndfile, numpy and ffmpeg.
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";
const [exe, dir] = process.argv.slice(2).map((p) => path.resolve(p));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const recovery = path.join(process.env.APPDATA ?? "", "dev.vyomdhvani.studio", "recovery-studio");
if (fs.existsSync(recovery) && fs.readdirSync(recovery).length) { console.log("unsaved work is waiting; nothing was started"); process.exit(3); }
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
  await page.evaluate(() => { window.__ex = null; void window.__TAURI__.event.listen("export-progress", (e) => { window.__ex = e.payload; }); });
  await inv("studio_new");
  await inv("studio_import", { paths: [path.join(dir, "a.wav"), path.join(dir, "b.wav")], at: null });
  await go("02"); await wait(1500);
  const d = await inv("studio_state");
  await page.click('button[aria-label="Export the mix"]'); await wait(700);
  const text = await page.evaluate(() => document.querySelector("main")?.innerText ?? document.body.innerText);
  check("the Studio's export key opens the Export page with the mix in the queue", /Studio mix/.test(text) && /Untitled · /.test(text));
  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
  await go("02"); await wait(300);
  await inv("studio_prepare");
  // what is played is not heard: this mutes the speakers only, not the session or an export
  await page.evaluate(() => window.__TAURI_INTERNALS__.invoke("set_monitor", { check: "off", solo: 0, mute: 0xffff }));
  await page.evaluate(() => document.querySelector('button[aria-label="Play"]')?.click());
  await wait(500);
  const params = { gainDb: 0, eq: [], limiterEnabled: true, limiterCeilingDb: -1, bassManagement: false };
  for (const [name, format, mode] of [["float32.wav", "float32", { kind: "bypass" }], ["pcm24.wav", "pcm24", { kind: "bypass" }], ["flac24.flac", "flac24", { kind: "bypass" }]]) {
    await page.evaluate(() => { window.__ex = null; });
    await inv("export_batch", { inputs: ["studio:mix"], outputDir: null, outputFile: path.join(dir, `mix-${name}`), mode, params, format, rate: null, overwrite: true, layout: null, layoutBassManagement: false });
    // an edit while it renders must not be in the file
    if (format === "float32") await inv("studio_do", { op: { op: "setTrack", id: d.tracks[0].id, mute: true } });
    let p; for (let i = 0; i < 200; i++) { p = await page.evaluate(() => window.__ex); if (p && p.state !== "running") break; await wait(100); }
    const r = p?.results?.[0];
    check(`${name} is written and validated`, p?.state === "done" && r?.ok, r ? `${r.error ?? ""}${r.frames} frames, true peak ${r.truePeakDb.toFixed(2)} dBTP, ${r.integratedLufs?.toFixed(2)} LUFS, limiter ${r.limited ? "in" : "out"}` : JSON.stringify(p));
    if (format === "float32") await inv("studio_undo");
  }
  const under = await page.evaluate(() => [...document.querySelectorAll("span")].find((e) => e.childElementCount === 0 && e.textContent.trim() === "Underruns")?.nextElementSibling?.textContent);
  check("it kept playing without a dropout", Number(under) === 0 && under !== undefined, `${under}`);
  await page.evaluate(() => document.querySelector('button[aria-label="Pause"]')?.click());
  await inv("studio_new");
} catch (e) { check("the run finished", false, String(e?.message ?? e)); } finally {
  try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
  if (fs.existsSync(recovery)) for (const f of fs.readdirSync(recovery)) fs.rmSync(path.join(recovery, f), { force: true, recursive: true });
}
console.log(bad ? `${bad} FAILED` : "all checks passed");
process.exit(bad ? 1 : 0);
