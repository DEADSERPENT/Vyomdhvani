// The effects rack, the modulators and live automation recording on real music in the real application, the speakers muted.
//   node scripts/rack-music.mjs <exe> <music folder> <folder for the exports>      PART=fx | ride runs one part, about a minute each
// KIND=deEsser,curveEq runs those effects alone.
// The songs are only read. Exports are measured here and removed; nothing of the music is kept.
import { spawn, execFileSync, spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";
const [exe, music, dir] = process.argv.slice(2).map((p) => path.resolve(p));
const part = (p) => !process.env.PART || process.env.PART === p;
const RATE = 48_000, wait = (ms) => new Promise((r) => setTimeout(r, ms));
const table = JSON.parse(fs.readFileSync(new URL("../src/lib/effects.json", import.meta.url), "utf8")).filter((e) => !process.env.KIND || process.env.KIND.split(",").includes(e.id));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const recovery = path.join(process.env.APPDATA ?? "", "dev.vyomdhvani.studio", "recovery-studio");
const kept = () => (fs.existsSync(recovery) ? fs.readdirSync(recovery) : []);
if (kept().length) { console.log("unsaved work is waiting; nothing was started"); process.exit(3); }
const songs = fs.readdirSync(music).filter((f) => /\.(mp3|m4a|flac|wav)$/i.test(f)).map((f) => path.join(music, f));
const child = spawn(exe, [], { env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9333", VYOM_NO_AUTOPLAY: "1" }, stdio: "ignore" });
let page;
try {
  for (let i = 0; i < 80 && !page; i++) {
    await wait(500);
    try { page = (await (await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null })).pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash")); } catch { /* not up yet */ }
  }
  for (let i = 0; i < 60 && !(await page.evaluate(() => window.__TAURI__.window.getCurrentWindow().isVisible())); i++) await wait(250);
  await wait(1200);
  const inv = (c, a) => page.evaluate((c, a) => window.__TAURI_INTERNALS__.invoke(c, a), c, a ?? {});
  const state = () => inv("studio_state"), op = (o) => inv("studio_do", { op: o });
  await page.evaluate(() => { window.__ex = null; void window.__TAURI__.event.listen("export-progress", (e) => { window.__ex = e.payload; }); });
  await page.evaluate(() => { void window.__TAURI__.event.listen("engine-status", (e) => { window.__st = e.payload; }); });
  let k = 0;
  const mix = async (measure) => {
    const out = path.join(dir, `rack-${process.env.PART ?? "all"}-${++k}.wav`);
    await page.evaluate(() => { window.__ex = null; });
    await inv("export_batch", { inputs: ["studio:mix"], outputDir: null, outputFile: out, mode: { kind: "bypass" }, params: { gainDb: 0, eq: [], limiterEnabled: false, limiterCeilingDb: -1, bassManagement: false }, format: "float32", rate: null, overwrite: true, layout: null, layoutBassManagement: false });
    let p;
    for (let i = 0; i < 6000; i++) { p = await page.evaluate(() => window.__ex); if (p && p.state !== "running") break; await wait(20); }
    if (p?.state !== "done" || !p.results?.[0]?.ok) throw new Error(`the export failed: ${p?.results?.[0]?.error}`);
    const raw = execFileSync("ffmpeg", ["-v", "error", "-i", out, "-f", "f32le", "-"], { maxBuffer: 1 << 30 });
    const more = measure?.(out);
    fs.unlinkSync(out);
    return [new Float32Array(raw.buffer.slice(raw.byteOffset, raw.byteOffset + raw.length)), more];
  };
  /** What is left of `a` once `b` is taken away, against the level of `b`, dB. */
  const left = (a, b, from = 0, to = 1e9) => { let e = 0, s = 0; for (let i = Math.round(from * RATE) * 2; i < Math.min(a.length, b.length, Math.round(to * RATE) * 2); i++) { e += (a[i] - b[i]) ** 2; s += b[i] ** 2; } return 10 * Math.log10((e + 1e-30) / (s + 1e-30)); };
  const level = (a) => { let e = 0; for (const v of a) e += v * v; return 10 * Math.log10(e / a.length + 1e-30); };
  const truePeak = (f) => Number([...spawnSync("ffmpeg", ["-hide_banner", "-nostats", "-i", f, "-af", "ebur128=peak=true", "-f", "null", "-"], { encoding: "utf8" }).stderr.matchAll(/Peak:\s+(-?[\d.]+|-inf) dBFS/g)].at(-1)[1]);
  const empty = { inputGainDb: 0, balance: 0 };
  /** One song on the first track, `secs` from its middle, starting at 0. */
  const open = async (song, secs) => {
    await inv("studio_new"); await inv("studio_import", { paths: [song], at: 0 });
    const t = (await state()).tracks[0], c = t.clips[0], mid = Math.floor(c.length / 2);
    await op({ op: "trim", clip: c.id, start: mid, end: mid + secs * RATE }); await op({ op: "move", clip: c.id, start: 0 });
    return t.id;
  };

  if (part("fx")) {
    // settings at which an effect that starts neutral does something
    const strong = { graphicEq: { b4: 9 }, dynamicEq: { t3: -50, r3: -12 }, linearEq: { g3: 9 }, curveEq: { b12: 9 }, sidesEq: { ag2: 9 }, transient: { attack: 12 }, clipper: { drive: 12 }, maximizer: { gain: 12 }, pitch: { shift: 3 }, denoise: { amount: 24, sense: 12 }, deEsser: { threshold: -50 }, dynamics: { threshold: -40 }, multiband: { t2: -45 }, declip: { level: -12 } };
    // where an effect must leave the music as it is, on its beat: the proof that its delay is made up for
    const none = { graphicEq: {}, linearEq: {}, curveEq: {}, sidesEq: {}, dynamicEq: {}, transient: {}, maximizer: { ceiling: 0 }, deEsser: { range: 0 }, dynamics: { mix: 0 }, denoise: { amount: 0 }, octaver: { down1: 0 }, harmonizer: { l1: 0, l2: 0 }, exciter: { amount: 0 }, vibrato: { depth: 0 }, tremolo: { depth: 0 } };
    const quiet = [], odd = [], late = [], times = [];
    const PER = Math.ceil(table.length / songs.length);
    for (const [i, song] of songs.entries()) {
      const id = await open(song, 8), set = (rack, mods = []) => op({ op: "setStrip", id, strip: { ...empty, rack, mods } });
      // under full scale, so a ceiling has nothing to do
      await op({ op: "gain", clip: (await state()).tracks[0].clips[0].id, db: -8 });
      const [plain] = await mix();
      for (const e of table.slice(i * PER, (i + 1) * PER)) {
        const ins = (values) => { const x = { id: "e-1", kind: e.id, enabled: true, values }; return x; };
        await set([ins(strong[e.id] ?? {})]);
        if (e.file) await inv("studio_load_into", { track: id, insert: "e-1", path: songs[(i + 1) % songs.length] });
        const began = Date.now(), [y, peak] = await mix(e.id === "maximizer" ? truePeak : undefined);
        times.push([e.name, Date.now() - began]);
        const change = left(y, plain, 0, 8), lv = level(y) - level(plain);
        if (!y.every(Number.isFinite) || lv > 20 || lv < -45) odd.push(`${e.name} ${lv.toFixed(0)} dB`);
        // clicks, crackle and clipping are rare in a finished song: finding nothing is right there
        if (change < -50 && !["declick", "decrackle", "declip"].includes(e.id)) quiet.push(`${e.name} ${change.toFixed(0)}`);
        if (peak !== undefined) check("a maximizer driven by 12 dB keeps true peaks under -1", peak <= -0.95 && lv > 5, `${peak} dBTP, ${lv.toFixed(1)} dB louder`);
        const rest = none[e.id] ?? (e.settings.some((s) => s.id === "mix") ? { mix: 0 } : null);
        if (rest) { await set([ins(rest)]); const [z] = await mix(), r = left(z, plain, 0.2, 7.8); if (r > -60) late.push(`${e.name} ${r.toFixed(0)}`); }
      }
    }
    check(`all ${table.length} effects play on the songs, finite and at a sound level`, odd.length === 0, odd.join(", "));
    check("each of them is heard", quiet.length === 0, quiet.join(", "));
    check("each at rest leaves the song as it is and on its beat", late.length === 0, late.join(", "));
    const slow = times.sort((a, b) => b[1] - a[1])[0];
    console.log(`      slowest: ${slow[0]}, 8 s of music in ${slow[1]} ms, reading the file back included`);

    const id = await open(songs[0], 12);
    const rack = [{ id: "e-1", kind: "pitch", enabled: true, values: { shift: 2 } }, { id: "e-2", kind: "filter", enabled: true, values: { freq: 1200, res: 0.4 } }, { id: "e-3", kind: "tapeDelay", enabled: true }];
    const mod = (n, shape, target, amount) => ({ id: `m-${n}`, enabled: true, shape, target, amount, sync: true, hz: 1, beats: 2, phase: 0, steps: [1, -1, 0.5, 0], glide: 0.2, attackMs: 10, decayMs: 200, sustain: 0.5, releaseMs: 300, hold: 0.5 });
    await op({ op: "setStrip", id, strip: { ...empty, rack } });
    const [still] = await mix();
    await op({ op: "setStrip", id, strip: { ...empty, rack, mods: [mod(1, "sine", "rack.e-2.freq", 0.3), mod(2, "steps", "fx.input", 0.1), mod(3, "envelope", "rack.e-3.mix", 0.5)] } });
    const [moved] = await mix(), file = path.join(dir, "rack.vydsession");
    await inv("studio_save", { path: file }); await inv("studio_new"); await inv("studio_open", { path: file });
    const [again] = await mix();
    fs.unlinkSync(file);
    check("an LFO, steps and an envelope move the effects", left(moved, still) > -20, `${left(moved, still).toFixed(0)} dB of change`);
    check("saved, reopened and exported again, every sample is the same", again.length === moved.length && again.every((v, i) => v === moved[i]));
  }

  if (part("ride")) {
    const id = await open(songs[1], 40);
    await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click());
    await page.waitForSelector('canvas[aria-label^="Ruler"]', { timeout: 15_000 });
    await page.evaluate(() => [...document.querySelectorAll("[role=toolbar] button, [role=toolbar] [role=radio]")].find((b) => b.textContent.trim() === "Mix")?.click());
    await wait(600);
    await inv("studio_prepare"); await inv("set_monitor", { check: "off", solo: 0, mute: 0xffff });
    await wait(400);
    const lane = async (p) => (await state()).automation.find((l) => l.target.track === id && l.target.param === p)?.points ?? [];
    const value = (pts, f) => { let i = pts.findIndex((p) => p.frame > f); if (i === 0) return pts[0].value; if (i < 0) return pts.at(-1).value; const a = pts[i - 1], b = pts[i]; return a.curve === "step" ? a.value : a.value + ((b.value - a.value) * (f - a.frame)) / (b.frame - a.frame); };
    const fader = (await page.$$(`[data-channel="${id}"] .ms-fader [role=slider]`))[0];
    const shown = () => fader.evaluate((e) => Number(e.getAttribute("aria-valuenow")));
    const box = await fader.boundingBox(), x = box.x + box.width / 2;
    const cap = async () => { const q = await fader.$$eval("*", (all) => { const c = all.find((e) => /cap/.test(e.className?.baseVal ?? e.className ?? "")); const r = c?.getBoundingClientRect(); return r ? r.y + r.height / 2 : null; }); return q ?? box.y + box.height * 0.2; };
    const at = async () => page.evaluate(() => window.__st?.positionSecs);
    await page.select("select[aria-label='Automation mode']", "touch");
    await page.evaluate(() => document.querySelector('button[aria-label="Play"]')?.click());
    await wait(3000);
    const y0 = await cap(), from = await at();
    await page.mouse.move(x, y0); await page.mouse.down();
    for (let i = 1; i <= 40; i++) { await page.mouse.move(x, y0 + i * 2); await wait(50); }
    const low = await shown(), writing = await page.$eval(".auto-mode", (e) => e.dataset.writing);
    if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
    await page.mouse.up(); const until = await at();
    await wait(1200);
    const after = await shown(), pts = await lane("gain");
    check("Touch records the move of the fader", writing === "true" && pts.length >= 4 && low < -5, `${pts.length} points, down to ${low} dB`);
    check("in the place where it was made", value(pts, (from - 0.3) * RATE) === 0 && Math.abs(value(pts, (until - 0.15) * RATE) - low) < 1.5, `${from.toFixed(1)} to ${until.toFixed(1)} s`);
    check("let go, the fader goes back to where it was", Math.abs(after) < 0.2 && value(pts, (until + 1) * RATE) === 0, `${after} dB`);
    // latch on the pan, to the stop
    await page.select("select[aria-label='Automation mode']", "latch");
    const pan = (await page.$$(`[data-channel="${id}"] .ms-centre [role=slider], [data-channel="${id}"] [role=slider][aria-label^=Pan]`))[0], pb = await pan.boundingBox();
    await page.mouse.move(pb.x + pb.width / 2, pb.y + pb.height / 2); await page.mouse.down(); await page.mouse.move(pb.x + pb.width / 2, pb.y + pb.height / 2 - 60, { steps: 10 }); await page.mouse.up();
    await wait(1500);
    const held = await page.$eval(".auto-mode", (e) => e.dataset.writing), panned = await pan.evaluate((e) => Number(e.getAttribute("aria-valuenow")));
    await page.evaluate(() => document.querySelector('button[aria-label="Pause"]')?.click());
    const stop = await at();
    await wait(700);
    const pp = await lane("pan");
    check("Latch writes on until the stop", held === "true" && pp.length > 1 && Math.abs(value(pp, (stop - 0.3) * RATE) - panned) < 0.05 && panned > 0.1, `pan ${panned}, to ${stop.toFixed(1)} s`);
    await inv("studio_undo");
    check("a pass is one step back", (await lane("pan")).length === 0 && (await lane("gain")).length === pts.length);
    await page.select("select[aria-label='Automation mode']", "read");
    // the export is the song with the recorded curve, worked out here
    const [ridden] = await mix();
    await op({ op: "lane", track: id, param: "gain", points: [] });
    const [plain] = await mix(), want = plain.map((v, i) => v * 10 ** (value(pts, i >> 1) / 20));
    check("the export follows what was recorded", left(ridden, want) < -100, `${left(ridden, want).toFixed(0)} dB left over`);
    const under = await page.evaluate(() => window.__st?.underruns);
    check("no underruns while recording moves", under === 0, `${under}`);
  }
} catch (e) { check("ran to the end", false, e.stack?.split("\n").slice(0, 3).join(" ") ?? e); if (process.env.SHOT) await page?.screenshot({ path: process.env.SHOT }).catch(() => {}); }
await page?.evaluate(() => window.__TAURI_INTERNALS__.invoke("studio_new")).catch(() => {});
try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
await wait(800);
// the marker of a run that was ended from outside is this run's own: there was nothing before it started
for (const f of kept()) if (f === "open.json") fs.unlinkSync(path.join(recovery, f));
if (kept().length) console.log(`left in the recovery folder: ${kept().join(", ")}`);
process.exit(bad ? 1 : 0);
