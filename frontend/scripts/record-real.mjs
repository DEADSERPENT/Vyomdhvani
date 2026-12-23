// RG-11 in the real application: arm two tracks, record a real input with the Record button, edit, save, reopen, save again.
//   node scripts/record-real.mjs <exe> <folder> <log> [input name] [seconds]
// The session and the recorded audio go into <folder>; whoever runs this deletes it. No audio is played (volume 0).
import { spawn, execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";

const [exe, dir, logFile] = process.argv.slice(2, 5).map((p) => path.resolve(p));
const inputName = process.argv[5] ?? "Microphone";
const seconds = Number(process.argv[6] ?? 75);
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const lines = [];
const say = (s) => { console.log(s); lines.push(s); };
let failed = 0;
const check = (name, ok, detail = "") => { say(`${ok ? "pass" : "FAIL"}  ${name}${detail ? `  (${detail})` : ""}`); if (!ok) failed++; };

const recovery = path.join(process.env.APPDATA ?? "", "dev.vyomdhvani.studio", "recovery-studio");
const kept = fs.existsSync(recovery) ? fs.readdirSync(recovery) : [];
if (kept.length) { console.log(`unsaved work is waiting in ${recovery}: ${kept.join(", ")}. Nothing was started.`); process.exit(3); }
fs.mkdirSync(dir, { recursive: true });

const child = spawn(exe, [], { env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9333", VYOM_NO_AUTOPLAY: "1", VYOM_VOLUME: "0" }, stdio: "ignore" });
let browser, page;
try {
  for (let i = 0; i < 80 && !page; i++) {
    await wait(500);
    try {
      browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null });
      page = (await browser.pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash"));
    } catch { /* not up yet */ }
  }
  if (!page) throw new Error("the application did not start");
  // the window is shown when the splash has finished, a few seconds after the page is up
  for (let i = 0; i < 60 && !(await page.evaluate(() => window.__TAURI__.window.getCurrentWindow().isVisible())); i++) await wait(250);
  await wait(1500);
  const inv = (cmd, args) => page.evaluate((c, a) => window.__TAURI_INTERNALS__.invoke(c, a), cmd, args ?? {});
  const op = (o) => inv("studio_do", { op: o });
  const go = (n) => page.evaluate((k) => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith(k))?.click(), n);
  const waves = async (d) => { const out = []; for (const m of d.media) out.push(await inv("studio_waveform", { media: m.id, from: 0, to: m.frames, buckets: 4096 })); return JSON.stringify(out); };

  say(`Recording in the real application, ${new Date().toDateString()}: ${path.basename(exe)}, ${seconds} s, input "${inputName}".`);
  const win = await page.evaluate(async () => { const w = window.__TAURI__.window.getCurrentWindow(); return { max: await w.isMaximized(), size: `${innerWidth} x ${innerHeight}` }; });
  check("the window opens maximised", win.max, win.size);
  const start = await page.evaluate(() => ({ on: document.querySelector("nav button[aria-current=page]")?.getAttribute("aria-label"), mode: !!document.querySelector("[role=radiogroup][aria-label=Mode]"), folded: document.querySelectorAll("main details:not([open])").length, tabs: [...document.querySelectorAll(".vtabs button")].map((b) => b.getAttribute("aria-label")).join(", ") }));
  check("it starts on Spatial with the mode panel open and nothing folded", start.on === "Spatial" && start.mode && start.folded === 0, `pages: ${start.tabs}`);
  let d = await inv("studio_new");
  await op({ op: "addTrack", name: "Vocal" });
  await op({ op: "addTrack", name: "Room" });
  const first = path.join(dir, "first.vydsession");
  await inv("studio_save", { path: first });
  // the interface reads the work again when the Studio opens
  await go("08"); await wait(500); await go("02"); await wait(1500);

  const inputs = await inv("record_inputs");
  const input = inputs.find((i) => i.name.includes(inputName));
  if (!input) throw new Error(`no input is called ${inputName}: ${inputs.map((i) => i.name).join(", ")}`);
  for (const t of ["Vocal", "Room"]) await page.click(`button[aria-label="Arm ${t} for recording"]`);
  await wait(500);
  const chosen = await page.evaluate((id) => {
    const lists = [...document.querySelectorAll("select")].filter((s) => [...s.options].some((o) => o.value === id));
    const set = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value").set;
    for (const s of lists) { set.call(s, id); s.dispatchEvent(new Event("change", { bubbles: true })); }
    return lists.length;
  }, input.id);
  check("the input is chosen on both armed tracks", chosen === 2 || input.isDefault, input.isDefault ? "it is the default input" : `${chosen} lists`);
  if (failed) throw new Error("stopped before recording");
  await wait(300);
  await page.click('button[aria-label="Record"]');
  let peak = 0, dropped = 0;
  const began = Date.now();
  while (Date.now() - began < seconds * 1000) {
    await wait(250);
    const s = await inv("record_status");
    if (!s) continue;
    for (const t of s.takes) { peak = Math.max(peak, t.peak); dropped = Math.max(dropped, t.dropped); if (t.error) throw new Error(t.error); }
  }
  await page.click('button[aria-label="Stop recording"]');
  for (let i = 0; i < 60; i++) { await wait(500); d = await inv("studio_state"); if (d.media.length === 2) break; }
  const clipsOf = (x, n) => x.tracks.find((t) => t.name === n).clips;
  check("two takes are on their tracks", clipsOf(d, "Vocal").length === 1 && clipsOf(d, "Room").length === 1);
  const len = clipsOf(d, "Vocal")[0].length;
  check("the takes are as long as the recording", Math.abs(len / d.sampleRate - seconds) < 2, `${(len / d.sampleRate).toFixed(2)} s`);
  check("no audio was lost", dropped === 0, `${dropped} samples`);
  check("the input delivered a signal", peak > 0, `peak ${(20 * Math.log10(peak || 1e-9)).toFixed(1)} dBFS`);

  const r = d.sampleRate, v = clipsOf(d, "Vocal")[0], g = clipsOf(d, "Room")[0];
  d = await op({ op: "split", clip: v.id, at: v.start + 20 * r });
  d = await op({ op: "fades", clip: v.id, fadeIn: r, fadeOut: r / 2 });
  const second = clipsOf(d, "Vocal").find((c) => c.id !== v.id);
  d = await op({ op: "move", clip: second.id, start: v.start + 25 * r, track: null });
  d = await op({ op: "trim", clip: g.id, start: g.start + 5 * r, end: g.start + 50 * r });
  d = await op({ op: "gain", clip: g.id, db: -6 });
  d = await op({ op: "setTrack", id: d.tracks.find((t) => t.name === "Room").id, name: null, gainDb: -3, pan: 0.4, mute: null, solo: null });
  check("the takes are edited: split, faded, moved, trimmed, gain, pan", clipsOf(d, "Vocal").length === 2);
  const wave = await waves(d);
  // saving notes where each file lies from the session, so what was saved is read back after it
  await inv("studio_save", { path: first });
  d = await inv("studio_state");
  const hash = () => fs.readdirSync(path.join(dir, "Recordings")).sort().map((f) => f + crypto.createHash("sha256").update(fs.readFileSync(path.join(dir, "Recordings", f))).digest("hex")).join();
  const files = hash();

  await inv("studio_new");
  const e = await inv("studio_open", { path: first });
  const same = (k) => JSON.stringify(e[k]) === JSON.stringify(d[k]);
  check("reopened: the same tracks, clips and edits, nothing missing", same("tracks") && same("media") && same("tempo") && e.end === d.end && e.missing.length === 0);
  check("reopened: the same audio", (await waves(e)) === wave);
  await inv("studio_save", { path: path.join(dir, "second.vydsession") });
  check("the recorded files were not changed by any of it", hash() === files);
  await inv("studio_new");
} catch (err) {
  check("the run finished", false, String(err?.message ?? err));
} finally {
  say(failed ? `${failed} check(s) FAILED` : "all checks passed");
  fs.writeFileSync(logFile, lines.join("\n") + "\n");
  try { await browser?.disconnect(); } catch { /* gone */ }
  try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
  // the application was killed with a test session open, and nothing was waiting there before: clear what this run left
  if (fs.existsSync(recovery)) for (const f of fs.readdirSync(recovery)) fs.rmSync(path.join(recovery, f), { force: true, recursive: true });
}
process.exit(failed ? 1 : 0);
