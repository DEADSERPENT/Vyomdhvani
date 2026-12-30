// Automation on real music in the real application, the speakers muted: every song in a folder, then four of them mixed at full length.
//   node scripts/automation-music.mjs <exe> <music folder> <folder for the exports>
// PART=songs, mix or play runs one part of it, about a minute each; without it all of it runs.
// The songs are only read. Exports are measured here and with ffmpeg, then removed; nothing of the music is kept.
import { spawn, execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";
const [exe, music, dir] = process.argv.slice(2).map((p) => path.resolve(p));
const part = (p) => !process.env.PART || process.env.PART === p;
const RATE = 48_000, wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const recovery = path.join(process.env.APPDATA ?? "", "dev.vyomdhvani.studio", "recovery-studio");
const kept = () => (fs.existsSync(recovery) ? fs.readdirSync(recovery) : []);
if (kept().length) { console.log("unsaved work is waiting; nothing was started"); process.exit(3); }
const songs = fs.readdirSync(music).filter((f) => /\.(mp3|m4a|flac|wav)$/i.test(f)).map((f) => path.join(music, f));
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
  const state = () => inv("studio_state"), op = (o) => inv("studio_do", { op: o });
  await page.evaluate(() => { window.__ex = null; void window.__TAURI__.event.listen("export-progress", (e) => { window.__ex = e.payload; }); });
  let k = 0;
  const write = async () => {
    const out = path.join(dir, `music-${++k}.wav`);
    await page.evaluate(() => { window.__ex = null; });
    await inv("export_batch", { inputs: ["studio:mix"], outputDir: null, outputFile: out, mode: { kind: "bypass" }, params: { gainDb: 0, eq: [], limiterEnabled: false, limiterCeilingDb: -1, bassManagement: false }, format: "float32", rate: null, overwrite: true, layout: null, layoutBassManagement: false });
    let p;
    for (let i = 0; i < 6000; i++) { p = await page.evaluate(() => window.__ex); if (p && p.state !== "running") break; await wait(50); }
    if (p?.state !== "done" || !p.results?.[0]?.ok) throw new Error(`the export failed: ${p?.results?.[0]?.error}`);
    return out;
  };
  const read = (f) => { const raw = execFileSync("ffmpeg", ["-v", "error", "-i", f, "-f", "f32le", "-"], { maxBuffer: 1 << 30 }); return new Float32Array(raw.buffer.slice(raw.byteOffset, raw.byteOffset + raw.length)); };
  const mix = async () => { const f = await write(), x = read(f); fs.unlinkSync(f); return x; };
  /** What is left of `a` once `b` is taken away, against the level of `b`, dB, over a span in seconds. */
  const left = (a, b, from, to) => { let e = 0, s = 0; for (let i = Math.round(from * RATE) * 2; i < Math.min(a.length, b.length, Math.round(to * RATE) * 2); i++) { e += (a[i] - b[i]) ** 2; s += b[i] ** 2; } return 10 * Math.log10((e + 1e-30) / (s + 1e-30)); };
  const first = (a, b) => { for (let i = 0; i < Math.min(a.length, b.length); i++) if (a[i] !== b[i]) return i >> 1; return -1; };
  const ff = (f, filter) => spawnSync("ffmpeg", ["-hide_banner", "-nostats", "-i", f, "-af", filter, "-f", "null", "-"], { encoding: "utf8" }).stderr;
  /** True peak of a span, by ffmpeg, dBTP; and the level under 60 Hz. */
  const truePeak = (f, a, b) => Number([...ff(f, `atrim=${a}:${b},ebur128=peak=true`).matchAll(/Peak:\s+(-?[\d.]+|-inf) dBFS/g)].at(-1)[1]);
  const lows = (f, a, b) => Number(/mean_volume: (-?[\d.]+)/.exec(ff(f, `atrim=${a}:${b},lowpass=f=60,lowpass=f=60,volumedetect`))[1]);
  const strip = (over = {}) => ({ inputGainDb: 0, balance: 0, eq: { enabled: true, lowCut: false, lowCutHz: 80, bands: [{ shape: "lowShelf", freq: 100, gainDb: 0, q: 0.7 }, { shape: "bell", freq: 400, gainDb: 0, q: 1 }, { shape: "bell", freq: 2500, gainDb: 0, q: 1 }, { shape: "highShelf", freq: 8000, gainDb: 0, q: 0.7 }] }, ...over });
  const pt = (secs, value, curve = "linear") => ({ frame: Math.round(secs * RATE), value, curve });

  for (const song of part("songs") ? songs : []) {
    const name = path.basename(song).slice(0, 26);
    await inv("studio_new");
    await inv("studio_import", { paths: [song], at: 0 });
    let t = (await state()).tracks[0];
    const id = t.id, clip = t.clips[0], mid = Math.floor(clip.length / 2) - 20 * RATE;
    await op({ op: "trim", clip: clip.id, start: mid, end: mid + 40 * RATE });
    await op({ op: "move", clip: clip.id, start: 0 });
    const lane = (param, points) => op({ op: "lane", track: id, param, points }), set = (s) => op({ op: "setStrip", id, strip: s });
    const plain = await mix();

    // a fader ride, against the same ride worked out here from the untouched export
    await lane("gain", [pt(2, 0), pt(8, -18, "smooth"), pt(20, 3), pt(35, -6)]);
    const ridden = await mix(), want = new Float32Array(plain.length);
    const db = (s) => (s <= 2 ? 0 : s < 8 ? -18 * ((s - 2) / 6) : s < 20 ? -18 + 21 * (((s - 8) / 12) ** 2 * (3 - 2 * ((s - 8) / 12))) : s < 35 ? 3 - 9 * ((s - 20) / 15) : -6);
    for (let i = 0; i < plain.length; i++) want[i] = plain[i] * 10 ** (db((i >> 1) / RATE) / 20);
    const ride = left(ridden, want, 0, 40);
    await lane("gain", []);

    // an EQ move in the middle of the song: on its sample, and from there the same as the knob set by hand
    const AT = 20 * RATE + 3;
    await set(strip());
    await lane("fx.eq.3.gain", [{ frame: 0, value: 0, curve: "step" }, { frame: AT, value: 6, curve: "step" }]);
    const moved = await mix(), at = first(moved, plain);
    await lane("fx.eq.3.gain", []);
    const by = strip(); by.eq.bands[2].gainDb = 6;
    await set(by);
    const hand = left(moved, await mix(), 21, 40);

    // a limiter whose ceiling comes down, and a low cut that sweeps up
    await set(strip({ inputGainDb: 6, limiter: { enabled: true, ceilingDb: -1, releaseMs: 100 }, eq: { ...strip().eq, lowCut: true, lowCutHz: 20 } }));
    await lane("fx.limiter.ceiling", [pt(0, -1, "step"), pt(15, -8, "step")]);
    await lane("fx.eq.lowCut", [pt(24, 20), pt(32, 600)]);
    const f = await write();
    const peaks = [truePeak(f, 0, 14.9), truePeak(f, 15.1, 40)], low = [lows(f, 16, 24), lows(f, 33, 40)];
    fs.unlinkSync(f);
    check(`${name}: the ride is the one drawn`, ride < -120, `${ride.toFixed(0)} dB left over`);
    // a sample that is silent, or rounds to the same value, shows a frame or two later
    check(`${name}: the EQ moves on its sample and sounds as if set by hand`, at >= AT && at <= AT + 4 && hand < -100, `frame ${at}, drawn at ${AT}; ${hand.toFixed(0)} dB left over`);
    check(`${name}: true peaks follow the ceiling`, peaks[0] <= -0.95 && peaks[1] <= -7.95, `${peaks.join(" / ")} dBTP for -1 / -8`);
    check(`${name}: the sweep takes the bass away`, low[1] < low[0] - 20, `${low.join(" to ")} dB under 60 Hz`);
  }

  // four whole songs together, through a reverb, with a great deal moving
  if (part("mix") || part("play")) {
  await inv("studio_new");
  const four = songs.slice(0, 4);
  await inv("studio_import", { paths: four, at: 0 });
  await op({ op: "addBus", fx: "reverb" });
  let d = await state();
  const bus = d.tracks.find((t) => t.kind === "bus").id, tracks = d.tracks.filter((t) => t.kind === "audio");
  const full = strip({ gate: { enabled: true, thresholdDb: -50, rangeDb: -40, attackMs: 1, holdMs: 50, releaseMs: 150, key: null }, comp: { enabled: true, thresholdDb: -18, ratio: 3, attackMs: 10, releaseMs: 120, kneeDb: 6, makeupDb: 0, mix: 1, key: null }, limiter: { enabled: true, ceilingDb: -3, releaseMs: 100 } });
  const wave = (a, b, off) => Array.from({ length: 60 }, (_, i) => pt(i * 4 + off, i % 2 ? b : a, i % 3 ? "smooth" : "linear"));
  let lanes = 0;
  for (const [i, t] of tracks.entries()) {
    await op({ op: "setTrack", id: t.id, gainDb: -12 });
    await op({ op: "setStrip", id: t.id, strip: full });
    await op({ op: "setSend", id: t.id, target: bus, gainDb: -12, preFader: false });
    for (const [p, a, b] of [["gain", -18, -9], ["pan", -0.7, 0.7], [`send.${bus}`, -40, -6], ["fx.eq.2.freq", 200, 1200], ["fx.eq.2.gain", -9, 6], ["fx.eq.4.gain", -6, 6], ["fx.comp.threshold", -36, -12], ["fx.comp.makeup", 0, 6]]) { await op({ op: "lane", track: t.id, param: p, points: wave(a, b, i + 0.013) }); lanes++; }
  }
  for (const [p, a, b] of [["fx.reverb.decay", 0.8, 4], ["fx.reverb.damping", 0.1, 0.9]]) { await op({ op: "lane", track: bus, param: p, points: wave(a, b, 0) }); lanes++; }
  if (part("mix")) {
  const once = await mix();
  const seconds = once.length / 2 / RATE;
  check(`${tracks.length} whole songs mix with ${lanes} lanes moving`, once.every(Number.isFinite) && once.some((v) => Math.abs(v) > 0.05), `${seconds.toFixed(0)} s of music`);
  const file = path.join(dir, "music.vydsession");
  await inv("studio_save", { path: file }); await inv("studio_new"); await inv("studio_open", { path: file });
  const again = first(await mix(), once);
  check("saved, reopened and exported again, every sample is the same", again === -1, `${again}`);
  fs.unlinkSync(file);
  }

  // played for real, with jumps; only the speakers are muted. The page reads the session as it opens
  if (part("play")) {
  await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click());
  await page.waitForSelector('canvas[aria-label^="Ruler"]', { timeout: 15_000 });
  await inv("studio_prepare");
  await inv("set_monitor", { check: "off", solo: 0, mute: 0xffff });
  await wait(500);
  const under = () => page.evaluate(() => Number([...document.querySelectorAll("span")].find((e) => e.childElementCount === 0 && e.textContent.trim() === "Underruns")?.nextElementSibling?.textContent));
  const clock = () => page.evaluate(() => /\d\d:(\d\d):?(\d\d\.\d+)?/.exec([...document.querySelectorAll("header, div")].map((e) => (e.childElementCount === 0 ? e.textContent : "")).join(" "))?.[0]);
  await page.evaluate(() => document.querySelector('button[aria-label="Play"]')?.click());
  await wait(20_000);
  const ruler = await (await page.$('canvas[aria-label^="Ruler"]')).boundingBox();
  for (const x of [0.5, 0.25]) { await page.mouse.click(ruler.x + ruler.width * x, ruler.y + ruler.height - 5); await wait(8_000); }
  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
  const playing = await page.evaluate(() => !!document.querySelector('button[aria-label="Pause"]')), n = await under();
  check("36 s of playing with two jumps, no underruns", playing && n === 0, `${n}, ${await clock() ?? ""}`);
  await page.evaluate(() => document.querySelector('button[aria-label="Pause"]')?.click());
  }
  }
  await inv("studio_new"); await wait(500);
} catch (e) { check("the run finished", false, String(e?.stack ?? e)); }
try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
if (kept().length) console.log(`left in ${recovery}: ${kept().join(", ")}`);
console.log(bad ? `${bad} FAILED` : "all checks passed");
process.exit(bad ? 1 : 0);
