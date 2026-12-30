// Automation in the real application, the speakers muted: lanes drawn and chosen in the Studio, measured in the exported mix.
//   node scripts/automation-real.mjs <exe> <folder for the test tones and exports>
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
  const tone = path.join(dir, "tone.wav");
  execFileSync("ffmpeg", ["-v", "error", "-y", "-f", "lavfi", "-i", "aevalsrc='0.1*cos(2*PI*400*t)|0.1*cos(2*PI*400*t)':s=48000:d=8", "-c:a", "pcm_f32le", tone]);
  await inv("studio_new");
  await inv("studio_import", { paths: [tone], at: 0 });
  await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click()); await wait(1200);
  const state = () => inv("studio_state"), op = (o) => inv("studio_do", { op: o });
  await page.evaluate(() => { window.__ex = null; void window.__TAURI__.event.listen("export-progress", (e) => { window.__ex = e.payload; }); });
  let k = 0;
  /** The left side of the exported mix. */
  const mix = async () => {
    const out = path.join(dir, `automation-${++k}.wav`);
    await page.evaluate(() => { window.__ex = null; });
    await inv("export_batch", { inputs: ["studio:mix"], outputDir: null, outputFile: out, mode: { kind: "bypass" }, params: { gainDb: 0, eq: [], limiterEnabled: false, limiterCeilingDb: -1, bassManagement: false }, format: "float32", rate: null, overwrite: true, layout: null, layoutBassManagement: false });
    let p;
    for (let i = 0; i < 300; i++) { p = await page.evaluate(() => window.__ex); if (p && p.state !== "running") break; await wait(50); }
    if (p?.state !== "done" || !p.results?.[0]?.ok) throw new Error(`the export failed: ${p?.results?.[0]?.error}`);
    const raw = execFileSync("ffmpeg", ["-v", "error", "-i", out, "-af", "pan=mono|c0=c0", "-f", "f32le", "-"], { maxBuffer: 1 << 26 });
    return new Float32Array(raw.buffer.slice(raw.byteOffset, raw.byteOffset + raw.length));
  };
  /** Level of the 400 Hz tone around a time, dB: 30 whole cycles. */
  const level = (x, t) => { let a = 0, b = 0; const n = 3600, from = Math.round(t * 48000); for (let i = from; i < from + n; i++) { const w = (2 * Math.PI * 400 * i) / 48000; a += x[i] * Math.cos(w); b += x[i] * Math.sin(w); } return 20 * Math.log10((Math.hypot(a, b) * 2) / n + 1e-12); };
  const first = (a, b) => a.findIndex((v, i) => v !== b[i]);
  const id = (await state()).tracks[0].id;
  const plain = await mix();

  // a lane opened, chosen and drawn by hand
  await page.click("button[aria-label^='Automation of ']"); await wait(300);
  await page.select("[data-lane] select[aria-label^='Automated']", "fx.eq.2.gain"); await wait(300);
  const box = await (await page.$("[data-lane] canvas")).boundingBox();
  await page.mouse.click(box.x + box.width * 0.2, box.y + box.height * 0.3); await wait(500);
  let d = await state();
  check("a click in the lane is a point in the session", d.automation.length === 1 && d.automation[0].target.param === "fx.eq.2.gain" && d.automation[0].points.length === 1, JSON.stringify(d.automation));

  // the band sits on the tone: the lane is the level
  const strip = { inputGainDb: 0, balance: 0, eq: { enabled: true, lowCut: false, lowCutHz: 80, bands: [{ shape: "lowShelf", freq: 100, gainDb: 0, q: 0.7 }, { shape: "bell", freq: 400, gainDb: 0, q: 1 }, { shape: "bell", freq: 2500, gainDb: 0, q: 1 }, { shape: "highShelf", freq: 8000, gainDb: 0, q: 0.7 }] } };
  await op({ op: "setStrip", id, strip });
  const lin = (frame, value) => ({ frame, value, curve: "linear" }), hold = (frame, value) => ({ frame, value, curve: "step" });
  await op({ op: "lane", track: id, param: "fx.eq.2.gain", points: [lin(96_000, 0), lin(288_000, 12)] });
  let x = await mix();
  const got = [1, 4, 7].map((t) => level(x, t) - level(plain, t));
  check("an EQ band rises 12 dB as drawn", Math.abs(got[0]) < 0.05 && Math.abs(got[1] - 6.2) < 0.2 && Math.abs(got[2] - 12) < 0.05, got.map((v) => v.toFixed(2)).join(" / "));
  await op({ op: "lane", track: id, param: "fx.eq.2.gain", points: [] });

  // to the sample
  const AT = 100_003;
  const still = await mix();
  for (const [track, param, a, b] of [[id, "fx.input", 0, -12], [id, "gain", 0, -12], ["master", "fx.eq.2.gain", 0, 6], ["master", "gain", 0, -6]]) {
    if (track === "master" && param.startsWith("fx.eq")) await op({ op: "setStrip", id: "master", strip });
    await op({ op: "lane", track, param, points: [hold(0, a), hold(AT, b)] });
    const at = first(await mix(), still);
    check(`${param} of ${track === "master" ? "the master" : "the track"} changes on the sample it is drawn at`, at === AT, `${at}, drawn at ${AT}`);
    await op({ op: "lane", track, param, points: [] });
  }

  // a send that is ridden down, heard on its own
  d = await op({ op: "addBus", name: "Ride", fx: null });
  const bus = (d.tracks ?? (await state()).tracks).find((t) => t.kind === "bus").id;
  await op({ op: "setSend", id, target: bus, gainDb: 0, preFader: true });
  await op({ op: "setTrack", id, mute: true });
  await op({ op: "lane", track: id, param: `send.${bus}`, points: [lin(48_000, 0), lin(336_000, -24)] });
  x = await mix();
  const sent = [0.5, 3.9625, 7.5].map((t) => level(x, t) - level(plain, t));
  check("a send goes down 24 dB as drawn", Math.abs(sent[0]) < 0.02 && Math.abs(sent[1] + 12) < 0.1 && Math.abs(sent[2] + 24) < 0.02, sent.map((v) => v.toFixed(2)).join(" / "));

  const file = path.join(dir, "automation.vydsession"), was = await state();
  await inv("studio_save", { path: file }); await inv("studio_new");
  const back = await inv("studio_open", { path: file });
  check("saved and reopened with the same lanes", JSON.stringify(back.automation) === JSON.stringify(was.automation) && back.automation.length === 1);
  check("and the same sound", first(await mix(), x) === -1);

  // the lane moves the filter while it plays; what is played is not heard, only the speakers are muted
  await op({ op: "lane", track: id, param: "fx.eq.2.freq", points: [lin(0, 60), lin(48_000, 12_000), lin(96_000, 60), lin(144_000, 12_000)] });
  await wait(500);
  await inv("studio_prepare");
  await inv("set_monitor", { check: "off", solo: 0, mute: 0xffff });
  await page.evaluate(() => document.querySelector('button[aria-label="Play"]')?.click());
  await wait(3500);
  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
  const under = await page.evaluate(() => [...document.querySelectorAll("span")].find((e) => e.childElementCount === 0 && e.textContent.trim() === "Underruns")?.nextElementSibling?.textContent);
  check("it plays with no underruns", under !== undefined && Number(under) === 0, `${under}`);
  await page.evaluate(() => document.querySelector('button[aria-label="Pause"]')?.click());

  await op({ op: "removeTrack", id });
  check("an automated track can be deleted, and its lanes go with it", (await state()).automation.length === 0);
  await inv("studio_undo");
  check("one undo brings them back", (await state()).automation.length === 2);
  await inv("studio_new"); await wait(500);
} catch (e) { check("the run finished", false, String(e?.message ?? e)); }
child.kill();
await wait(1500);
if (kept().length) console.log(`the application kept unsaved work in ${recovery}`);
process.exit(bad ? 1 : 0);
