// The routing matrix in the real application, the speakers muted: connections made in it, measured in the exported mix, and loops refused while it plays (RG-13).
//   node scripts/routing-real.mjs <exe> <folder for the test tones and exports>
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
  // two steady tones, each a whole number of cycles in the window measured
  const files = [path.join(dir, "low.wav"), path.join(dir, "high.wav")];
  [220, 880].forEach((f, i) => execFileSync("ffmpeg", ["-v", "error", "-y", "-f", "lavfi", "-i", `aevalsrc='0.1*sin(2*PI*${f}*t)|0.1*sin(2*PI*${f}*t)':s=48000:d=8`, "-c:a", "pcm_f32le", files[i]]));
  await inv("studio_new");
  await inv("studio_import", { paths: files, at: 0 });
  await inv("studio_do", { op: { op: "addBus", name: "Drums" } });
  await inv("studio_do", { op: { op: "addBus", name: "Room" } });
  await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click()); await wait(1200);
  if (!(await page.$(".rt"))) await page.keyboard.press("F4");
  await wait(700);
  const state = () => inv("studio_state");
  await page.evaluate(() => { window.__ex = null; void window.__TAURI__.event.listen("export-progress", (e) => { window.__ex = e.payload; }); });
  let k = 0;
  /** Level of each tone in the exported mix, dB. */
  const levels = async () => {
    const out = path.join(dir, `routing-${++k}.wav`);
    await page.evaluate(() => { window.__ex = null; });
    await inv("export_batch", { inputs: ["studio:mix"], outputDir: null, outputFile: out, mode: { kind: "bypass" }, params: { gainDb: 0, eq: [], limiterEnabled: false, limiterCeilingDb: -1, bassManagement: false }, format: "float32", rate: null, overwrite: true, layout: null, layoutBassManagement: false });
    let p;
    for (let i = 0; i < 300; i++) { p = await page.evaluate(() => window.__ex); if (p && p.state !== "running") break; await wait(50); }
    if (p?.state !== "done" || !p.results?.[0]?.ok) throw new Error(`the export failed: ${p?.results?.[0]?.error}`);
    const raw = execFileSync("ffmpeg", ["-v", "error", "-i", out, "-ac", "1", "-f", "f32le", "-"], { maxBuffer: 1 << 26 });
    return [220, 880].map((f) => {
      let a = 0, b = 0;
      const from = 3 * 48000, n = 48000;
      for (let i = from; i < from + n; i++) { const v = raw.readFloatLE(i * 4), w = (2 * Math.PI * f * i) / 48000; a += v * Math.cos(w); b += v * Math.sin(w); }
      return 20 * Math.log10((Math.hypot(a, b) * 2) / n + 1e-12);
    });
  };
  const near = (a, b) => a.every((v, i) => Math.abs(v - b[i]) < 0.02), say = (a) => a.map((v) => v.toFixed(2)).join(" / ");
  const click = async (label) => { await page.$eval(`.rt-spot[aria-label^="${label}"]`, (e) => e.click()); await wait(350); };
  let d = await state();
  const [low, high, drums, room] = d.tracks, at = (id) => d.tracks.find((t) => t.id === id);
  const p0 = await levels();
  const mid = (sel, n) => page.evaluate((sel, n) => { const r = [...document.querySelectorAll(sel)].find((x) => x.querySelector(".rt-name")?.textContent === n).getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; }, sel, n);
  const from = await mid(".rt-row", low.name), to = await mid(".rt-col", "Drums");
  await page.mouse.move(...from); await page.mouse.down(); await page.mouse.move(...to, { steps: 8 }); await page.mouse.up(); await wait(500);
  d = await state();
  check("a drag in the application routes the track to the bus", at(low.id).output === drums.id);
  let m = await levels();
  check("the mix is the same through a bus at unity", near(m, p0), `${say(p0)} to ${say(m)}`);
  await inv("studio_do", { op: { op: "setTrack", id: drums.id, gainDb: -6 } });
  m = await levels();
  check("the bus fader moves only what goes through it", near(m, [p0[0] - 6, p0[1]]), say(m));
  await click(`Out: Drums to Room`); await click(`Send ${high.name} to Room`);
  d = await state();
  check("a bus goes to a bus and a track sends to it", at(drums.id).output === room.id && at(high.id).sends[0]?.target === room.id);
  m = await levels();
  // the send is at -6 dB on top of the direct signal, in phase
  check("the send adds what it should, on the same sample", near(m, [p0[0] - 6, p0[1] + 20 * Math.log10(1 + 10 ** (at(high.id).sends[0].gainDb / 20))]), say(m));
  const file = path.join(dir, "routing.vydsession"), was = await state();
  await inv("studio_save", { path: file }); await inv("studio_new");
  const back = await inv("studio_open", { path: file });
  check("saved and reopened with the same routing", JSON.stringify(back.tracks) === JSON.stringify(was.tracks));
  // loops, asked for behind the matrix's back while it plays
  await wait(500);
  await inv("studio_prepare");
  // what is played is not heard: this mutes the speakers only, not the session or an export
  await page.evaluate(() => window.__TAURI_INTERNALS__.invoke("set_monitor", { check: "off", solo: 0, mute: 0xffff }));
  await page.evaluate(() => document.querySelector('button[aria-label="Play"]')?.click()); await wait(700);
  const said = [];
  for (let i = 0; i < 10; i++) {
    for (const op of [{ op: "setRoute", id: room.id, output: drums.id }, { op: "setSend", id: room.id, target: drums.id }]) said.push(await inv("studio_do", { op }).then(() => "made", (e) => String(e?.message ?? e)));
    await wait(150);
  }
  check("every loop is refused by name", said.every((e) => /loop/.test(e) && !e.includes(room.id) && !e.includes(drums.id)), said[0]);
  check("and nothing has changed", JSON.stringify((await state()).tracks) === JSON.stringify(was.tracks));
  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
  check("it is still playing", !!(await page.$('button[aria-label="Pause"]')));
  const under = await page.evaluate(() => [...document.querySelectorAll("span")].find((e) => e.childElementCount === 0 && e.textContent.trim() === "Underruns")?.nextElementSibling?.textContent);
  check("with no underruns", under !== undefined && Number(under) === 0, `${under}`);
  await page.evaluate(() => document.querySelector('button[aria-label="Pause"]')?.click());
  if (await page.$(".rt")) await page.keyboard.press("F4");
  await wait(300);
  await inv("studio_new"); await wait(500);
} catch (e) { check("the run finished", false, String(e?.message ?? e)); }
try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
if (kept().length) console.log(`the application kept unsaved work from this run in ${recovery}: ${kept().join(", ")}`);
console.log(bad ? `${bad} FAILED` : "all checks passed");
process.exit(bad ? 1 : 0);
