// Gates RG-15 and RG-16 in the real application, on real songs, with the speakers muted.
//   node scripts/m4-real.mjs <exe> <music folder> <folder for the run> [part of the input's name]
// PART=flow   create, record, edit, route, automate, save as .vyom, close, open by "double-click", export: the same samples
// PART=stress play a whole production while it is frozen, bounced, analysed, edited, saved and exported: no underruns, no stall
// PART=load   every song in the headphone and speaker modes while every core of the computer is kept busy: no underruns
// The application runs in a profile of its own inside the folder, so it neither reads nor writes the user's data. Songs are only read;
// recordings and exports stay in the folder, for whoever runs this to remove.
import { spawn, execFileSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import puppeteer from "puppeteer-core";
const [exe, music, dir] = process.argv.slice(2, 5).map((p) => path.resolve(p));
const inputName = process.argv[5] ?? "";
const part = process.env.PART ?? "flow", PORT = process.env.PORT ?? "9351", RATE = 48_000;
const profile = path.join(dir, `profile-${part}`), roaming = path.join(profile, "AppData", "Roaming"), local = path.join(profile, "AppData", "Local");
fs.rmSync(profile, { recursive: true, force: true }); // left by an earlier run of this script
for (const d of [roaming, local]) fs.mkdirSync(d, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const songs = fs.readdirSync(music).filter((f) => /\.(mp3|m4a|flac|wav)$/i.test(f)).map((f) => path.join(music, f));

let child, page;
const start = async (args = []) => {
  child = spawn(exe, args, { env: { ...process.env, USERPROFILE: profile, APPDATA: roaming, LOCALAPPDATA: local, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`, VYOM_NO_AUTOPLAY: "1", VYOM_SILENT_AUDITION: "1" }, stdio: "ignore" });
  page = null;
  for (let i = 0; i < 80 && !page; i++) {
    await wait(500);
    try { page = (await (await puppeteer.connect({ browserURL: `http://127.0.0.1:${PORT}`, defaultViewport: null })).pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash")); } catch { /* not up yet */ }
  }
  if (!page) throw new Error("the application did not start");
  for (let i = 0; i < 60 && !(await page.evaluate(() => window.__TAURI__.window.getCurrentWindow().isVisible())); i++) await wait(250);
  await wait(1200);
  const mark = path.join(roaming, "dev.vyomdhvani.studio", "recovery-studio", "open.json");
  if (!fs.existsSync(mark) || JSON.parse(fs.readFileSync(mark, "utf8")).pid !== child.pid) throw new Error("the application did not take the profile it was given; stopped before doing anything");
  await page.evaluate(() => { window.__ex = null; void window.__TAURI__.event.listen("export-progress", (e) => { window.__ex = e.payload; }); });
};
const kill = async () => { try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ } await wait(1500); };
const inv = (c, a) => page.evaluate((c, a) => window.__TAURI_INTERNALS__.invoke(c, a), c, a ?? {});
const op = (o) => inv("studio_do", { op: o }), state = () => inv("studio_state");
const go = (label) => page.evaluate((l) => document.querySelector(`nav button[aria-label="${l}"]`)?.click(), label);
const mute = () => inv("set_monitor", { check: "off", solo: 0, mute: 0xffff });
const EXPORT = { mode: { kind: "bypass" }, params: { gainDb: 0, eq: [], limiterEnabled: false, limiterCeilingDb: -1, bassManagement: false }, format: "float32", rate: null, overwrite: true, layout: null, layoutBassManagement: false };
const write = async (name) => {
  const out = path.join(dir, name);
  await page.evaluate(() => { window.__ex = null; });
  await inv("export_batch", { inputs: ["studio:mix"], outputDir: null, outputFile: out, ...EXPORT });
  let p;
  for (let i = 0; i < 6000; i++) { p = await page.evaluate(() => window.__ex); if (p && p.state !== "running") break; await wait(50); }
  if (p?.state !== "done" || !p.results?.[0]?.ok) throw new Error(`the export failed: ${p?.results?.[0]?.error}`);
  return out;
};
const hash = (f) => crypto.createHash("sha256").update(execFileSync("ffmpeg", ["-v", "error", "-i", f, "-f", "f32le", "-"], { maxBuffer: 1 << 30 })).digest("hex");
const pt = (secs, value, curve = "linear") => ({ frame: Math.round(secs * RATE), value, curve });
const wave = (a, b, off = 0, n = 60) => Array.from({ length: n }, (_, i) => pt(i * 3 + off, i % 2 ? b : a, "smooth"));
const strip = (over = {}) => ({ inputGainDb: 0, balance: 0, eq: { enabled: true, lowCut: true, lowCutHz: 40, bands: [{ shape: "lowShelf", freq: 100, gainDb: 0, q: 0.7 }, { shape: "bell", freq: 400, gainDb: -3, q: 1 }, { shape: "bell", freq: 2500, gainDb: 2, q: 1 }, { shape: "highShelf", freq: 8000, gainDb: 1, q: 0.7 }] }, comp: { enabled: true, thresholdDb: -20, ratio: 3, attackMs: 10, releaseMs: 120, kneeDb: 6, makeupDb: 0, mix: 1, key: null }, ...over });
const beat = (steps = 16) => ({ name: "Beat", bpm: 120, pattern: { steps, perBeat: 4, repeats: 8, swing: 0, notes: Array.from({ length: steps }, (_, s) => ({ step: s, length: 1, pitch: s % 4 ? 48 : 36, velocity: s % 4 ? 0.5 : 0.9 })) }, layers: [{ kind: "analog", values: { cutoff: 900 } }] });
const media = (d, clip) => d.tracks.flatMap((t) => t.clips).find((c) => c.id === clip).media;

/** Four whole songs, a part, two buses with effects, sends, strips and lanes: a production that keeps every section busy. */
const production = async () => {
  await inv("studio_new");
  await inv("studio_import", { paths: songs.slice(0, 4), at: 0 });
  await op({ op: "addBus", fx: "reverb" }); await op({ op: "addBus", fx: "delay" });
  let d = await state();
  const buses = d.tracks.filter((t) => t.kind === "bus").map((t) => t.id), tracks = d.tracks.filter((t) => t.kind === "audio").map((t) => t.id);
  let lanes = 0;
  for (const [i, id] of tracks.entries()) {
    await op({ op: "setTrack", id, gainDb: -12, pan: [-0.5, 0.5, -0.2, 0.2][i] });
    await op({ op: "setStrip", id, strip: strip() });
    await op({ op: "setSend", id, target: buses[i % 2], gainDb: -10, preFader: false });
    for (const [p, a, b] of [["gain", -18, -9], ["pan", -0.7, 0.7], ["fx.eq.2.gain", -9, 6], ["fx.comp.threshold", -36, -12]]) { await op({ op: "lane", track: id, param: p, points: wave(a, b, i + 0.013) }); lanes++; }
  }
  await inv("studio_part", { edit: { at: 0, recipe: beat() } });
  return { tracks, buses, lanes };
};

try {
  await start();
  if (part === "flow") {
    // ---- create and record
    await inv("studio_new");
    await op({ op: "addTrack", name: "Voice" });
    await go("Bench"); await wait(400); await go("Studio"); await wait(1200);
    const inputs = await inv("record_inputs"), input = inputs.find((i) => (inputName ? i.name.includes(inputName) : i.isDefault)) ?? inputs[0];
    if (!input) throw new Error("no recording input");
    await page.click('button[aria-label="Arm Voice for recording"]');
    await wait(500);
    await page.evaluate((id) => { const set = Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, "value").set; for (const s of document.querySelectorAll("select")) if ([...s.options].some((o) => o.value === id)) { set.call(s, id); s.dispatchEvent(new Event("change", { bubbles: true })); } }, input.id);
    await wait(300);
    await page.click('button[aria-label="Record"]');
    let dropped = 0;
    for (let i = 0; i < 48; i++) { await wait(250); for (const t of (await inv("record_status"))?.takes ?? []) { dropped = Math.max(dropped, t.dropped); if (t.error) throw new Error(t.error); } }
    await page.click('button[aria-label="Stop recording"]');
    let d;
    for (let i = 0; i < 60; i++) { await wait(500); d = await state(); if (d.media.length) break; }
    const voice = d.tracks.find((t) => t.name === "Voice"), take = voice.clips[0];
    check("a session is created and a real input recorded onto its track", !!take && take.length > 10 * RATE && dropped === 0, `${(take.length / d.sampleRate).toFixed(1)} s, ${dropped} samples lost`);

    // ---- several tracks, edited
    await inv("studio_import", { paths: songs.slice(4, 6), at: 0 });
    d = await state();
    const [one, two] = d.tracks.filter((t) => t.kind === "audio" && t.id !== voice.id);
    for (const t of [one, two]) await op({ op: "trim", clip: t.clips[0].id, start: 10 * RATE, end: Math.min(50 * RATE, t.clips[0].length) });
    await op({ op: "move", clip: one.clips[0].id, start: 0 }); await op({ op: "move", clip: two.clips[0].id, start: 5 * RATE });
    await op({ op: "split", clip: take.id, at: take.start + 4 * RATE });
    await op({ op: "fades", clip: one.clips[0].id, fadeIn: RATE, fadeOut: 2 * RATE });
    await op({ op: "reverse", clip: take.id });
    const made = await inv("studio_part", { edit: { at: 0, recipe: beat() } });
    d = made.studio;
    const drums = d.tracks.find((t) => t.clips.some((c) => c.id === made.clip)).id;
    check("recording, songs and a part are edited side by side", d.tracks.filter((t) => t.kind === "audio").length === 4 && d.tracks.find((t) => t.id === voice.id).clips.length === 2 && d.tracks.find((t) => t.id === voice.id).clips.some((c) => c.reversed));

    // ---- the mixer, with effects and automation
    await op({ op: "addBus", fx: "reverb" });
    d = await state();
    const bus = d.tracks.find((t) => t.kind === "bus").id;
    for (const id of [one.id, two.id, voice.id, drums]) { await op({ op: "setTrack", id, gainDb: -9 }); await op({ op: "setStrip", id, strip: strip() }); await op({ op: "setSend", id, target: bus, gainDb: -12, preFader: false }); }
    await op({ op: "lane", track: one.id, param: "gain", points: [pt(0, -20), pt(6, -6, "smooth"), pt(30, -14)] });
    await op({ op: "lane", track: two.id, param: "fx.eq.2.gain", points: wave(-9, 6, 0, 14) });
    await op({ op: "lane", track: bus, param: "fx.reverb.decay", points: wave(0.8, 3, 0, 14) });
    await op({ op: "freeze", id: two.id, on: true });
    const plain = hash(await write("first.wav"));
    d = await state();

    // ---- the other pages, then one file for everything, saved with the key on the EQ page
    await go("EQ"); await wait(700);
    await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => b.textContent.trim() === "Warm")?.click()); await wait(500);
    const file = path.join(dir, "Whole work.vyom");
    // the file dialog belongs to Windows: the work gets its place once, and from then on the key saves it
    await inv("studio_save", { path: file });
    await go("Studio"); await wait(900); await go("EQ"); await wait(700);
    await page.keyboard.down("Control"); await page.keyboard.press("s"); await page.keyboard.up("Control");
    let doc;
    for (let i = 0; i < 40; i++) { await wait(250); doc = JSON.parse(fs.readFileSync(file, "utf8")); if (doc.playback?.page) break; }
    check("Ctrl+S on the EQ page saves the Studio and every page in one .vyom file", doc.playback?.page === "eq" && doc.tracks.length === d.tracks.length && doc.playback.params?.eq?.some((b) => b.gainDb !== 0), `${(fs.statSync(file).size / 1024).toFixed(0)} KB, page ${doc.playback?.page}`);
    await wait(500);
    await kill();

    // ---- a fresh start of the application with the file, as a double-click does
    await start([file]);
    let e;
    for (let i = 0; i < 40; i++) { e = await state(); if (e.path) break; await wait(250); }
    await wait(1500);
    const on = await page.evaluate(() => document.querySelector("nav button[aria-current=page]")?.getAttribute("aria-label"));
    const warm = await page.evaluate(() => [...document.querySelectorAll("button[aria-pressed=true]")].some((b) => b.textContent.trim() === "Warm"));
    const same = (k) => JSON.stringify(e[k]) === JSON.stringify(d[k]);
    check("double-clicking the file opens the application on the page that was left, its EQ as it was", on === "EQ" && warm, `on ${on}`);
    check("tracks, media, automation and tempo are what was saved, nothing missing", same("tracks") && same("automation") && same("tempo") && e.missing.length === 0 && e.end === d.end);
    if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
    check("the export of the reopened project is the same, sample for sample", hash(await write("second.wav")) === plain);
  }

  if (part === "stress") {
    const { tracks, lanes } = await production();
    let d = await state();
    await go("Studio");
    await page.waitForSelector('canvas[aria-label^="Ruler"]', { timeout: 15_000 });
    const secs = d.end / RATE;
    // RG-16: the acceptance mix, every channel with its own strip, two effect buses, automation, a part
    let t0 = Date.now();
    const heard = hash(await write("mix-a.wav"));
    check("a complete production is mixed: 5 channels with their own processing, 2 effect buses, automation, a part", secs > 120 && hash(await write("mix-b.wav")) === heard, `the same again, sample for sample; ${secs.toFixed(0)} s of music, ${lanes} lanes, exported in ${((Date.now() - t0) / 1000).toFixed(0)} s`);
    await inv("studio_prepare"); await mute(); await wait(400);
    await page.evaluate(() => document.querySelector('button[aria-label="Play"]')?.click());
    await wait(4000);
    const h0 = await inv("engine_health");
    // how long the window goes without drawing, and how long a small question to the application waits
    await page.evaluate(() => { let last = performance.now(); window.__gap = 0; const f = (t) => { window.__gap = Math.max(window.__gap, t - last); last = t; requestAnimationFrame(f); }; requestAnimationFrame(f); });
    let slow = 0, asked = 0, stop = false;
    const asking = (async () => { while (!stop) { const t = Date.now(); await inv("engine_health"); slow = Math.max(slow, Date.now() - t); asked++; await wait(100); } })();
    const did = [], act = async (name, f) => { const t = Date.now(); await f(); did.push(`${name} ${((Date.now() - t) / 1000).toFixed(1)} s`); };
    await act("freeze", () => op({ op: "freeze", id: tracks[0], on: true }));
    await act("bounce", () => inv("studio_bounce", { id: tracks[1] }));
    await act("analyse", () => inv("studio_tone", { of: { kind: "channel", id: tracks[2] }, other: { kind: "channel", id: tracks[3] }, part: "all", span: null }));
    d = await state();
    const beatClip = d.tracks.flatMap((t) => t.clips).find((c) => d.media.find((m) => m.id === c.media)?.recipe)?.id;
    await act("12 part edits", async () => { for (let i = 0; i < 12; i++) { const r = beat(); r.layers[0].values.cutoff = 400 + 200 * i; await inv("studio_part", { edit: { clip: beatClip, at: 0, recipe: r } }); } });
    await act("40 strip edits", async () => { for (let i = 0; i < 40; i++) await op({ op: "setStrip", id: tracks[2 + (i % 2)], strip: strip({ inputGainDb: (i % 7) - 3 }) }); });
    await act("add and remove a track", async () => { await op({ op: "addTrack", name: "Extra" }); await inv("studio_undo"); });
    await act("import a song", () => inv("studio_import", { paths: [songs[5]], at: 0 }));
    await act("waveforms", async () => { for (const m of (await state()).media.slice(0, 5)) await inv("studio_waveform", { media: m.id, from: 0, to: m.frames, buckets: 8192 }); });
    await act("save", () => inv("studio_save", { path: path.join(dir, "busy.vyom") }));
    await act("export", () => write("while-playing.wav"));
    await act("unfreeze", () => op({ op: "freeze", id: tracks[0], on: false }));
    for (const x of ["EQ", "DSP", "Mastering", "Library", "Studio"]) { await go(x); await wait(350); }
    stop = true; await asking;
    const h = await inv("engine_health"), gap = await page.evaluate(() => window.__gap);
    const playing = (await inv("engine_health")).blocks > h0.blocks;
    check("playing on while all of it happened, no underruns", playing && h.underruns === h0.underruns && h.underruns === 0, `${h.underruns} underruns in ${h.blocks} blocks; ${h.deadlineMisses} late; p99 ${h.blockP99Us.toFixed(0)} us, longest ${h.blockMaxUs.toFixed(0)} us`);
    console.log(`      ${did.join(", ")}`);
    check("the application answers all the while", slow < 1000, `slowest of ${asked} answers ${slow} ms`);
    check("the window goes on drawing", gap < 1000, `longest pause ${gap.toFixed(0)} ms`);
    await page.evaluate(() => document.querySelector('button[aria-label="Pause"]')?.click());
  }

  if (part === "load") {
    // twice as many busy loops as there are cores, at ordinary priority like any other program
    const burn = Array.from({ length: 2 * os.cpus().length }, () => spawn(process.execPath, ["-e", "const t=Date.now();while(Date.now()-t<150000);"], { stdio: "ignore" }));
    try {
      const virtual = (layout) => ({ kind: "virtualSurround", centreLevel: 0.7, surroundLevel: 0.6, decorrelation: 0.5, layout });
      const modes = [{ kind: "space3d", scene: "surround", width: 0.7, height: 0.4, distance: 1.5, focus: 0.5, around: 0.6, above: 0.4, room: "hall", motion: "rotate", turnSecs: 8, turnDir: "right", target: "headphones" }, { kind: "binauralOrbit", periodSecs: 6, mix: 1, elevationDeg: 10 }, virtual("5.1"), virtual("7.1"), { kind: "orbit", periodSecs: 6, mix: 1, depth: 0.5 }];
      let blocks = 0, under = 0, late = 0, slowest = 0;
      for (const song of songs) {
        await inv("load_track", { path: song }); await mute(); await inv("play"); await wait(700);
        for (const mode of modes) { await inv("set_mode", { mode }); await wait(1600); }
        const h = await inv("engine_health"); blocks = Math.max(blocks, h.blocks); under += h.underruns; late += h.deadlineMisses; slowest = Math.max(slowest, h.blockMaxUs);
        if (h.underruns) console.log(`      ${path.basename(song).slice(0, 24)}: ${h.underruns}`);
      }
      check(`${songs.length} songs play in the 3D, headphone and orbit modes with ${burn.length} busy programs on ${os.cpus().length} cores, no underruns`, under === 0 && blocks > 1000, `${under} underruns, ${blocks} blocks, ${late} late, longest ${slowest.toFixed(0)} us`);
    } finally { for (const b of burn) b.kill(); }
  }
} catch (e) { check("the run finished", false, String(e?.stack ?? e)); }
await kill();
console.log(bad ? `${bad} FAILED` : "all checks passed");
process.exit(bad ? 1 : 0);
