// Effects on buses in the real application, the speakers muted: returns from the menu, sends, the tail after the last clip, the export.
//   node scripts/fx-real.mjs <exe> <folder for the test tones and exports>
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
  const tone = path.join(dir, "burst.wav");
  execFileSync("ffmpeg", ["-v", "error", "-y", "-f", "lavfi", "-i", "sine=frequency=440:duration=2:sample_rate=48000", "-af", "volume=15dB", "-ac", "2", tone]);
  await inv("studio_new");
  await inv("studio_import", { paths: [tone], at: null });
  await go("02"); await wait(1200);
  if (!(await page.$(".ms"))) await page.keyboard.press("F3");
  await wait(700);
  for (const n of ["Reverb", "Delay", "Parallel"]) {
    await page.click('button[aria-label="Add a bus"]'); await wait(200);
    await page.evaluate((n) => [...document.querySelectorAll(".bus-menu [role=menuitem]")].find((e) => e.textContent.startsWith(n)).click(), n); await wait(400);
  }
  let d = await inv("studio_state");
  const by = (n) => d.tracks.find((t) => t.name === n), song = d.tracks[0];
  check("the menu adds the three returns, set to give only their effect", by("Reverb")?.strip.reverb.mix === 1 && by("Delay")?.strip.delay.mix === 1 && by("Parallel")?.strip.comp.enabled);
  for (const n of ["Reverb", "Delay", "Parallel"]) {
    await page.focus(`.ms-send input[aria-label$="to ${n}"]`); for (let i = 0; i < 6; i++) await page.keyboard.press("PageUp"); await wait(450);
  }
  d = await inv("studio_state");
  check("a drag on each send bar reaches it", d.tracks[0].sends.length === 3 && d.tracks[0].sends.every((s) => s.gainDb > -30), JSON.stringify(d.tracks[0].sends.map((s) => s.gainDb)));
  // a strong send and a long room, so that its tail outlasts the slow fall of the track's own ladder
  await inv("studio_do", { op: { op: "setSend", id: song.id, target: by("Reverb").id, gainDb: 0 } });
  await inv("studio_do", { op: { op: "setStrip", id: by("Reverb").id, strip: { ...by("Reverb").strip, reverb: { ...by("Reverb").strip.reverb, decaySecs: 6 } } } });
  await inv("studio_prepare");
  const lvl = (id) => page.evaluate((id) => parseFloat(document.querySelector(`[data-channel="${id}"] .ms-sides .mx-meter`).style.getPropertyValue("--lvl")), id);
  // what is played is not heard: this mutes the speakers only, not the session or an export
  await page.evaluate(() => window.__TAURI_INTERNALS__.invoke("set_monitor", { check: "off", solo: 0, mute: 0xffff }));
  await page.evaluate(() => document.querySelector('button[aria-label="Play"]')?.click());
  await wait(1500);
  const during = [await lvl(song.id), await lvl(by("Reverb").id), await lvl(by("Delay").id), await lvl(by("Parallel").id)];
  check("the track and all three returns sound", during.every((v) => v > 5), during.map((v) => v.toFixed(0)).join(" / "));
  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
  // from here on, the first moment the track is silent, and what the reverb does then and after
  const seen = [];
  for (let i = 0; i < 55; i++) { const t = await page.evaluate(() => document.body.innerText.match(/00:0\d\.\d{3}/)?.[0] ?? ""); seen.push([t, await lvl(song.id), await lvl(by("Reverb").id)]); await wait(50); }
  const quiet = seen.filter((x) => x[1] < 1), rings = quiet.filter((x) => x[2] > 2);
  check("past the last clip the track is silent, the reverb rings on and dies away", rings.length >= 5 && rings[0][2] > rings.at(-1)[2], `${rings.length} looks, ${rings[0]} to ${rings.at(-1)}; the clock went on to ${seen.at(-1)[0]}`);
  const under = await page.evaluate(() => [...document.querySelectorAll("span")].find((e) => e.childElementCount === 0 && e.textContent.trim() === "Underruns")?.nextElementSibling?.textContent);
  check("no underruns", Number(under) === 0 && under !== undefined, `${under}`);
  await page.evaluate(() => document.querySelector('button[aria-label="Pause"]')?.click());
  // the export keeps the tail
  await page.evaluate(() => { window.__ex = null; void window.__TAURI__.event.listen("export-progress", (e) => { window.__ex = e.payload; }); });
  const out = path.join(dir, "fx-mix.wav");
  await inv("export_batch", { inputs: ["studio:mix"], outputDir: null, outputFile: out, mode: { kind: "bypass" }, params: { gainDb: 0, eq: [], limiterEnabled: true, limiterCeilingDb: -1, bassManagement: false }, format: "float32", rate: null, overwrite: true, layout: null, layoutBassManagement: false });
  let p; for (let i = 0; i < 200; i++) { p = await page.evaluate(() => window.__ex); if (p && p.state !== "running") break; await wait(100); }
  check("the export is written and validated", p?.state === "done" && p.results?.[0]?.ok, p?.results?.[0]?.error ?? "");
  const secs = Number(execFileSync("ffprobe", ["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", out]).toString());
  check("the exported mix holds the tail as well", secs > 6 && secs < 12, `${secs.toFixed(2)} s from a 2 s clip`);
  await page.keyboard.press("F3"); await wait(300);
  await inv("studio_new");
} catch (e) { check("the run finished", false, String(e?.message ?? e)); } finally {
  try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
  if (fs.existsSync(recovery)) for (const f of fs.readdirSync(recovery)) fs.rmSync(path.join(recovery, f), { force: true, recursive: true });
}
console.log(bad ? `${bad} FAILED` : "all checks passed");
process.exit(bad ? 1 : 0);
