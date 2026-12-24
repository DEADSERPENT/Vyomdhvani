// Groups in the real application, the speakers muted: a VCA, a link and a bus from the panel, measured in the exported mix.
//   node scripts/groups-real.mjs <exe> <folder for the test tones and exports>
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
  const go = (n) => page.evaluate((k) => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith(k))?.click(), n);
  const down = async (sel, n) => { await page.focus(sel); for (let i = 0; i < n; i++) await page.keyboard.press("ArrowDown"); await wait(500); };
  // three tones two octaves apart, so that each can be measured on its own in the exported mix
  const tones = [220, 880, 3520], files = tones.map((f) => path.join(dir, `tone-${f}.wav`));
  tones.forEach((f, i) => execFileSync("ffmpeg", ["-v", "error", "-y", "-f", "lavfi", "-i", `sine=frequency=${f}:duration=8:sample_rate=48000`, "-ac", "2", files[i]]));
  await inv("studio_new");
  await inv("studio_import", { paths: files, at: null });
  await go("02"); await wait(1200);
  if (!(await page.$(".ms"))) await page.keyboard.press("F3");
  await wait(700);
  const state = () => inv("studio_state");
  await page.evaluate(() => { window.__ex = null; void window.__TAURI__.event.listen("export-progress", (e) => { window.__ex = e.payload; }); });
  let k = 0;
  /** The level of each tone in the exported mix, in dB, read back from the file. */
  const mixed = async () => {
    const out = path.join(dir, `groups-${++k}.wav`);
    await page.evaluate(() => { window.__ex = null; });
    await inv("export_batch", { inputs: ["studio:mix"], outputDir: null, outputFile: out, mode: { kind: "bypass" }, params: { gainDb: 0, eq: [], limiterEnabled: false, limiterCeilingDb: -1, bassManagement: false }, format: "float32", rate: null, overwrite: true, layout: null, layoutBassManagement: false });
    let p;
    for (let i = 0; i < 300; i++) { p = await page.evaluate(() => window.__ex); if (p && p.state !== "running") break; await wait(50); }
    if (p?.state !== "done" || !p.results?.[0]?.ok) throw new Error(`the export failed: ${p?.results?.[0]?.error}`);
    const raw = execFileSync("ffmpeg", ["-v", "error", "-ss", "2", "-t", "1", "-i", out, "-ac", "1", "-f", "f32le", "-"], { maxBuffer: 1 << 26 }), n = raw.length / 4;
    // one second holds whole cycles of all three: a plain correlation reads each exactly
    return tones.map((f) => {
      let a = 0, b = 0;
      for (let i = 0; i < n; i++) { const v = raw.readFloatLE(i * 4), w = (2 * Math.PI * f * i) / 48000; a += v * Math.cos(w); b += v * Math.sin(w); }
      return 20 * Math.log10((Math.hypot(a, b) * 2) / n + 1e-12);
    });
  };
  const near = (a, b) => a.every((v, i) => Math.abs(v - b[i]) < 0.01);
  const say = (a) => a.map((v) => v.toFixed(3)).join(" / ");
  const group = async (kind, picks) => {
    await page.click('button[aria-label="Group channels"]'); await page.waitForSelector(".grp-pop");
    const rows = await page.$$(".grp-pop .grp-row");
    for (const i of picks) await rows[i].click();
    await page.evaluate((k) => [...document.querySelectorAll(".grp-kinds button")].find((b) => b.querySelector("b").textContent === k).click(), kind); await wait(400);
  };
  const VCA = '.ms-ch[data-kind="vca"]';
  const p0 = await mixed();
  await group("VCA", [0, 1]);
  await down(`${VCA} .fader-face`, 12);
  let d = await state(), m = await mixed();
  check("a VCA from the panel, its fader at -6 dB, the tracks' own faders untouched", d.groups[0]?.gainDb === -6 && d.tracks.every((t) => t.gainDb === 0));
  check("in the export its two tracks are 6 dB down and the third is not", near(m, [p0[0] - 6, p0[1] - 6, p0[2]]), `${say(p0)} to ${say(m)}`);
  await page.click(`${VCA} button[aria-label^="Solo"]`); await wait(300);
  m = await mixed();
  check("its solo leaves only its tracks", near(m.slice(0, 2), [p0[0] - 6, p0[1] - 6]) && m[2] < -100, say(m));
  await page.click(`${VCA} button[aria-label^="Solo"]`); await wait(300);
  await page.click(`${VCA} button[aria-label^="Remove VCA"]`); await wait(400);
  d = await state(); m = await mixed();
  check("taking it away leaves the sound the same", d.groups.length === 0 && near(m, [p0[0] - 6, p0[1] - 6, p0[2]]), say(m));
  await group("Link", [1, 2]);
  await down(".ms-ch[data-channel]:nth-child(3) .fader-face", 6);
  d = await state();
  const levels = d.tracks.slice(0, 3).map((t) => t.gainDb).join();
  check("a linked fader takes the other with it by the same amount", levels === "-6,-9,-3", levels);
  await group("Group bus", [0, 1]);
  d = await state(); m = await mixed();
  const bus = d.tracks.find((t) => t.kind === "bus");
  check("a group bus takes two tracks and the sound is the same", d.tracks.filter((t) => t.output === bus?.id).length === 2 && near(m, [p0[0] - 6, p0[1] - 9, p0[2] - 3]), say(m));
  // a VCA over a track and the bus, saved and opened again
  await group("VCA", [2, 3]);
  await down(`${VCA} .fader-face`, 6);
  const was = await state(), file = path.join(dir, "groups.vydsession");
  await inv("studio_save", { path: file });
  await inv("studio_new");
  const back = await inv("studio_open", { path: file });
  m = await mixed();
  check("the groups are saved with the session", back.groups.length === 2 && JSON.stringify(back.groups) === JSON.stringify(was.groups));
  check("and it sounds as it did", near(m, [p0[0] - 9, p0[1] - 12, p0[2] - 6]), say(m));
  await inv("studio_prepare");
  // what is played is not heard: this mutes the speakers only, not the session or an export
  await page.evaluate(() => window.__TAURI_INTERNALS__.invoke("set_monitor", { check: "off", solo: 0, mute: 0xffff }));
  await page.evaluate(() => document.querySelector('button[aria-label="Play"]')?.click()); await wait(2500);
  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
  const under = await page.evaluate(() => [...document.querySelectorAll("span")].find((e) => e.childElementCount === 0 && e.textContent.trim() === "Underruns")?.nextElementSibling?.textContent);
  check("it plays with no underruns", under !== undefined && Number(under) === 0, `${under}`);
  await page.evaluate(() => document.querySelector('button[aria-label="Pause"]')?.click());
  await page.keyboard.press("F3"); await wait(300);
  await inv("studio_new"); await wait(500);
} catch (e) { check("the run finished", false, String(e?.message ?? e)); }
try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
if (kept().length) console.log(`the application kept unsaved work from this run in ${recovery}: ${kept().join(", ")}`);
console.log(bad ? `${bad} FAILED` : "all checks passed");
process.exit(bad ? 1 : 0);
