// The sidechain in the real application, the speakers muted: a key chosen in the strip, its ducking measured in the exported mix.
//   node scripts/sidechain-real.mjs <exe> <folder for the test tones and exports>
// It leaves its files where they are and says so if the application kept any unsaved work.
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";
const [exe, dir] = process.argv.slice(2).map((p) => path.resolve(p));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const recovery = path.join(process.env.APPDATA ?? "", "dev.vyomdhvani.studio", "recovery-studio");
const kept = () => (fs.existsSync(recovery) ? fs.readdirSync(recovery) : []);
if (kept().length) { console.log("unsaved work is waiting; nothing was started"); process.exit(3); }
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
  // a kick stand-in that sounds for half of each second, and a steady bass two octaves up
  const files = [path.join(dir, "key.wav"), path.join(dir, "bass.wav")];
  const make = (expr, out) => execFileSync("ffmpeg", ["-v", "error", "-y", "-f", "lavfi", "-i", `aevalsrc='${expr}|${expr}':s=48000:d=8`, "-c:a", "pcm_f32le", out]);
  make("0.5*sin(2*PI*220*t)*lt(mod(t,1),0.5)", files[0]);
  make("0.1*sin(2*PI*880*t)", files[1]);
  await inv("studio_new");
  await inv("studio_import", { paths: files, at: 0 });
  await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click()); await wait(1200);
  if (!(await page.$(".ms"))) await page.keyboard.press("F3");
  await wait(700);
  const state = () => inv("studio_state");
  await page.evaluate(() => { window.__ex = null; void window.__TAURI__.event.listen("export-progress", (e) => { window.__ex = e.payload; }); });
  let k = 0;
  /** Level of the bass in the exported mix, dB, while the key sounds and while it does not. */
  const bass = async () => {
    const out = path.join(dir, `sidechain-${++k}.wav`);
    await page.evaluate(() => { window.__ex = null; });
    await inv("export_batch", { inputs: ["studio:mix"], outputDir: null, outputFile: out, mode: { kind: "bypass" }, params: { gainDb: 0, eq: [], limiterEnabled: false, limiterCeilingDb: -1, bassManagement: false }, format: "float32", rate: null, overwrite: true, layout: null, layoutBassManagement: false });
    let p;
    for (let i = 0; i < 300; i++) { p = await page.evaluate(() => window.__ex); if (p && p.state !== "running") break; await wait(50); }
    if (p?.state !== "done" || !p.results?.[0]?.ok) throw new Error(`the export failed: ${p?.results?.[0]?.error}`);
    const raw = execFileSync("ffmpeg", ["-v", "error", "-i", out, "-ac", "1", "-f", "f32le", "-"], { maxBuffer: 1 << 26 });
    // the last quarter second of each half: whole cycles of both tones
    return [3.25, 3.75].map((t) => {
      let a = 0, b = 0;
      const from = t * 48000, n = 12000;
      for (let i = from; i < from + n; i++) { const v = raw.readFloatLE(i * 4), w = (2 * Math.PI * 880 * i) / 48000; a += v * Math.cos(w); b += v * Math.sin(w); }
      return 20 * Math.log10((Math.hypot(a, b) * 2) / n + 1e-12);
    });
  };
  const say = (a) => a.map((v) => v.toFixed(2)).join(" / ");
  const open = async (i) => { await (await page.$$(".ms-ch[data-kind=audio]"))[i].$$eval("button", (b) => b.find((x) => /strip/i.test(x.title) || /strip/i.test(x.getAttribute("aria-label") ?? "")).click()); await page.waitForSelector(".cs-panel"); await wait(200); };
  const p0 = await bass();
  await open(1);
  const names = (await state()).tracks.map((t) => t.name);
  const KEY = 'select[aria-label="Compressor key"]';
  const list = await page.$eval(KEY, (e) => [...e.options].map((o) => o.textContent));
  check("the strip offers the other track as the key", list.join() === `Own signal,${names[0]}`, list.join());
  await page.select(KEY, await page.$eval(KEY, (e) => e.options[1].value)); await wait(400);
  await page.click('.cs-panel button[aria-label^="Compressor "]'); await wait(500);
  let d = await state();
  const c = d.tracks[1].strip.comp;
  check("the session has the key", c.enabled && c.key === d.tracks[0].id);
  // the key peaks at -6 dB, 12 over the threshold, at 3:1: 8 dB. The bass alone, at -20, would lose under half a decibel.
  let m = await bass();
  check("the bass goes down 8 dB while the key sounds", Math.abs(m[0] - p0[0] + 8) < 0.3, `${say(p0)} to ${say(m)}`);
  check("and comes back between", Math.abs(m[1] - p0[1]) < 0.6, say(m));
  await page.keyboard.press("Escape"); await wait(200);
  await page.click(`button[aria-label="Mute ${names[0]}"]`); await wait(400);
  const muted = await bass();
  check("a muted key ducks just the same", muted.every((v, i) => Math.abs(v - m[i]) < 0.01), say(muted));
  const id = d.tracks[0].id;
  await inv("studio_do", { op: { op: "setStrip", id, strip: { ...c && d.tracks[1].strip, comp: { ...c, enabled: false, key: null }, limiter: { enabled: true, ceilingDb: 0, releaseMs: 100 } } } });
  const late = await bass();
  check("and still does when its strip looks ahead", late.every((v, i) => Math.abs(v - m[i]) < 0.01), say(late));
  const file = path.join(dir, "sidechain.vydsession");
  const was = await state();
  await inv("studio_save", { path: file }); await inv("studio_new");
  const back = await inv("studio_open", { path: file });
  check("saved and reopened with the same key", JSON.stringify(back.tracks) === JSON.stringify(was.tracks));
  // playing it: the strip shows the ducking and nothing drops out
  await wait(500); await open(1);
  await inv("studio_prepare");
  // what is played is not heard: this mutes the speakers only, not the session or an export
  await page.evaluate(() => window.__TAURI_INTERNALS__.invoke("set_monitor", { check: "off", solo: 0, mute: 0xffff }));
  await page.evaluate(() => document.querySelector('button[aria-label="Play"]')?.click());
  const seen = [];
  for (let i = 0; i < 60; i++) { await wait(50); seen.push(await page.$eval('.cs-panel section[aria-label="Compressor"] .cs-gr', (e) => parseFloat(e.textContent.replace("−", "-")) || 0)); }
  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
  check("while it plays the meter follows the key", Math.min(...seen) < -7 && Math.max(...seen) > -2, `${Math.min(...seen)} to ${Math.max(...seen)} dB`);
  const under = await page.evaluate(() => [...document.querySelectorAll("span")].find((e) => e.childElementCount === 0 && e.textContent.trim() === "Underruns")?.nextElementSibling?.textContent);
  check("it plays with no underruns", under !== undefined && Number(under) === 0, `${under}`);
  await page.evaluate(() => document.querySelector('button[aria-label="Pause"]')?.click());
  await page.keyboard.press("Escape"); await wait(200);
  // deleting the key
  await inv("studio_do", { op: { op: "removeTrack", id } });
  d = await state();
  const left = d.tracks[0].strip?.comp;
  m = await bass();
  check("deleting the key switches the compressor off", !left?.enabled && !left?.key && m.every((v, i) => Math.abs(v - p0[i]) < 0.01), say(m));
  d = await inv("studio_undo");
  check("one undo brings both back", d.tracks[1].strip.comp.key === id && d.tracks[1].strip.comp.enabled);
  if (await page.$(".ms")) await page.keyboard.press("F3");
  await wait(300);
  await inv("studio_new"); await wait(500);
} catch (e) { check("the run finished", false, String(e?.message ?? e)); }
try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
if (kept().length) console.log(`the application kept unsaved work from this run in ${recovery}: ${kept().join(", ")}`);
console.log(bad ? `${bad} FAILED` : "all checks passed");
process.exit(bad ? 1 : 0);
