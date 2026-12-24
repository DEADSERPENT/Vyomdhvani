// The last of the mixing engine in the real application: channel presets, scenes, pan, mute and solo, the downmix, layout
// conversion, matrix decoding, speaker names and the LFE, measured in exported files.
//   node scripts/finish-real.mjs <exe> <folder for the test tones and exports>
// The application runs in a profile of its own inside that folder, so it neither reads nor writes the user's data. What it plays is muted.
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";
const [exe, dir] = process.argv.slice(2).map((p) => path.resolve(p));
const PORT = process.env.PORT ?? "9344";
const profile = path.join(dir, "profile"), roaming = path.join(profile, "AppData", "Roaming"), local = path.join(profile, "AppData", "Local");
for (const d of [roaming, local]) fs.mkdirSync(d, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const child = spawn(exe, [], { env: { ...process.env, USERPROFILE: profile, APPDATA: roaming, LOCALAPPDATA: local, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`, VYOM_NO_AUTOPLAY: "1" }, stdio: "ignore" });
const ff = (...a) => execFileSync("ffmpeg", ["-v", "error", "-y", ...a], { maxBuffer: 1 << 28 });
const make = (exprs, layout, out, secs = 4) => ff("-f", "lavfi", "-i", `aevalsrc='${exprs.join("|")}':s=48000:d=${secs}:c=${layout}`, "-c:a", "pcm_f32le", out);
const tone = (f, a = 0.2) => `${a}*sin(2*PI*${f}*t)`;
/** Peak level of a tone on every channel of a file, over its second second. */
const read = (file) => {
  const ch = Number(execFileSync("ffprobe", ["-v", "error", "-show_entries", "stream=channels", "-of", "csv=p=0", file]).toString().trim().replace(/\D/g, ""));
  const raw = ff("-i", file, "-f", "f32le", "-c:a", "pcm_f32le", "-");
  return { ch, at: (c, f, from = 48000) => { let a = 0, b = 0; for (let i = from; i < from + 48000; i++) { const v = raw.readFloatLE((i * ch + c) * 4), w = (2 * Math.PI * f * i) / 48000; a += v * Math.cos(w); b += v * Math.sin(w); } return Math.hypot(a, b) / 24000; }, raw };
};
const dB = (v) => 20 * Math.log10(v + 1e-9), near = (a, b, e = 0.002) => Math.abs(a - b) < e;
try {
  let page;
  for (let i = 0; i < 80 && !page; i++) {
    await wait(500);
    try { page = (await (await puppeteer.connect({ browserURL: `http://127.0.0.1:${PORT}`, defaultViewport: null })).pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash")); } catch { /* not up yet */ }
  }
  for (let i = 0; i < 60 && !(await page.evaluate(() => window.__TAURI__.window.getCurrentWindow().isVisible())); i++) await wait(250);
  await wait(1200);
  const mark = path.join(roaming, "dev.vyomdhvani.studio", "recovery-studio", "open.json");
  if (!fs.existsSync(mark) || JSON.parse(fs.readFileSync(mark, "utf8")).pid !== child.pid) throw new Error("the application did not take the profile it was given; stopped before doing anything");
  const inv = (c, a) => page.evaluate((c, a) => window.__TAURI_INTERNALS__.invoke(c, a), c, a ?? {});
  const op = (o) => inv("studio_do", { op: o });
  const P = { gainDb: 0, eq: [], limiterEnabled: false, limiterCeilingDb: -1, bassManagement: false };
  await page.evaluate(() => { window.__ex = null; void window.__TAURI__.event.listen("export-progress", (e) => { window.__ex = e.payload; }); });
  let k = 0;
  const render = async (input, mode = { kind: "bypass" }, params = {}, more = {}) => {
    const out = path.join(dir, `finish-${++k}.wav`);
    await page.evaluate(() => { window.__ex = null; });
    await inv("export_batch", { inputs: [input], outputDir: null, outputFile: out, mode, params: { ...P, ...params }, format: "float32", rate: null, overwrite: true, layout: null, layoutBassManagement: false, ...more });
    let p;
    for (let i = 0; i < 400; i++) { p = await page.evaluate(() => window.__ex); if (p && p.state !== "running") break; await wait(40); }
    if (p?.state !== "done" || !p.results?.[0]?.ok) throw new Error(`the export failed: ${p?.results?.[0]?.error}`);
    return read(out);
  };

  // ---- pan, mute and solo in the exported mix
  const A = path.join(dir, "a.wav"), B = path.join(dir, "b.wav");
  make([tone(400), tone(400)], "stereo", A); make([tone(900), tone(900)], "stereo", B);
  await inv("studio_new"); await inv("studio_import", { paths: [A, B], at: 0 });
  let d = await inv("studio_state");
  const [a, b] = d.tracks.map((t) => t.id), mix = () => render("studio:mix");
  const law = [];
  for (const pan of [-1, -0.5, 0, 0.5, 1]) { await op({ op: "setTrack", id: a, pan }); const m = await mix(); law.push([pan, m.at(0, 400) / 0.2, m.at(1, 400) / 0.2]); }
  check("pan moves a track at constant power, the centre untouched", law.every(([p, l, r]) => near(l, Math.SQRT2 * Math.cos((p + 1) * Math.PI / 4)) && near(r, Math.SQRT2 * Math.sin((p + 1) * Math.PI / 4))), law.map((x) => x.map((v) => v.toFixed(3)).join("/")).join("  "));
  await op({ op: "setTrack", id: a, pan: 0 });
  const both = async () => { const m = await mix(); return [m.at(0, 400) / 0.2, m.at(0, 900) / 0.2].map((v) => Math.round(v * 1000) / 1000).join(); };
  const ms = [await both()];
  for (const [id, v] of [[a, { mute: true }], [a, { mute: false, solo: true }], [b, { solo: true }], [a, { mute: true }]]) { await op({ op: "setTrack", id, ...v }); ms.push(await both()); }
  check("mute silences, solo leaves the soloed ones, mute wins", ms.join(" ") === "1,1 0,1 1,0 1,1 0,1", ms.join(" "));
  await op({ op: "setTrack", id: a, mute: false, solo: false }); await op({ op: "setTrack", id: b, solo: false });

  // ---- channel presets, by hand in the strip
  await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click()); await wait(900);
  // the session was changed behind the page: opening the page again shows it
  await page.reload(); await page.waitForSelector("nav button"); await wait(1500);
  await page.evaluate(() => { window.__ex = null; void window.__TAURI__.event.listen("export-progress", (e) => { window.__ex = e.payload; }); });
  await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click()); await wait(1200);
  if (!(await page.$(".ms"))) await page.keyboard.press("F3");
  await page.waitForSelector(".ms-ch[data-kind=audio]"); await wait(400);
  const press = (sel, text) => page.evaluate((s, t) => [...document.querySelectorAll(s)].find((x) => (x.querySelector("b")?.textContent ?? x.textContent).trim() === t)?.click(), sel, text);
  await page.evaluate(() => [...document.querySelector(".ms-ch[data-kind=audio]").querySelectorAll("button")].find((x) => /strip/i.test(x.title) || /strip/i.test(x.getAttribute("aria-label") ?? "")).click()); await page.waitForSelector(".cs-panel"); await wait(200);
  const open = async () => { await press(".cs-title button", "Presets"); await page.waitForSelector(".grp-pop"); await wait(250); };
  await open();
  const names = await page.$$eval(".pre-use b", (e) => e.map((x) => x.textContent));
  const seen = new Set(), dry = JSON.stringify(d.tracks[0].strip ?? null);
  for (const n of names) { if (!(await page.$(".grp-pop"))) await open(); await press(".pre-use", n); await wait(350); seen.add(JSON.stringify((await inv("studio_state")).tracks[0].strip)); }
  check("each preset that comes with it goes on the channel", names.length === 11 && seen.size === 11 && !seen.has(dry), `${names.length} names, ${seen.size} different strips in the session`);
  await open(); await press(".pre-use", "Bass"); await wait(350);
  const bass = (await inv("studio_state")).tracks[0].strip, wet = await mix();
  await open(); await page.type(".pre-keep input", "My bass"); await page.click(".pre-keep button"); await wait(500);
  const file = path.join(roaming, "dev.vyomdhvani.studio", "channel-presets", "My bass.vyomstrip.json");
  check("your own is kept as a file", fs.existsSync(file) && (await inv("list_strip_presets")).length === 1);
  await page.keyboard.press("Escape"); await wait(200); await page.keyboard.press("Escape"); await wait(200);
  await inv("studio_do", { op: { op: "setStrip", id: b, strip: (await inv("list_strip_presets"))[0].strip } });
  await inv("studio_do", { op: { op: "setTrack", id: a, mute: true } });
  d = await inv("studio_state");
  check("and goes on another channel as it was", JSON.stringify(d.tracks[1].strip) === JSON.stringify(bass) && wet.at(0, 400) !== 0.2);
  await inv("delete_strip_preset", { name: "My bass" });
  check("deleted, its file is gone", !fs.existsSync(file));

  // ---- scenes: the exported mix before and after is the same file, sample for sample
  await op({ op: "addBus", fx: "reverb" }); d = await inv("studio_state");
  const bus = d.tracks.find((t) => t.kind === "bus").id;
  await op({ op: "setSend", id: b, target: bus, gainDb: -8 }); await op({ op: "groupNew", kind: "vca", tracks: [b] });
  await op({ op: "sceneSave", name: "Verse" }); const verse = await mix();
  for (const o of [{ op: "setTrack", id: a, mute: false, gainDb: -9, pan: 0.7 }, { op: "removeSend", id: b, target: bus }, { op: "setTrack", id: bus, gainDb: -20 }, { op: "setStrip", id: b, strip: { ...bass, comp: { ...bass.comp, enabled: false } } }]) await op(o);
  d = await op({ op: "sceneSave", name: "Chorus" }); const chorus = await mix(), [s1, s2] = d.scenes;
  d = await op({ op: "sceneRecall", id: s1.id }); const again = await mix();
  check("a scene brings the mix back sample for sample", again.raw.equals(verse.raw) && !chorus.raw.equals(verse.raw) && d.scenes[0].current && !d.scenes[1].current, `${verse.raw.length / 8} frames`);
  await inv("studio_undo"); check("one undo takes it away again", (await mix()).raw.equals(chorus.raw));
  const save = path.join(dir, "finish.vydsession"); await inv("studio_save", { path: save }); await inv("studio_new");
  await inv("studio_open", { path: save }); await op({ op: "sceneRecall", id: s1.id });
  check("scenes are saved with the session", (await mix()).raw.equals(verse.raw));
  // recalled while it plays, with the master muted
  await page.reload(); await page.waitForSelector("nav button"); await wait(1500);
  await page.evaluate(() => { window.__ex = null; void window.__TAURI__.event.listen("export-progress", (e) => { window.__ex = e.payload; }); });
  const under = () => page.evaluate(() => Number([...document.querySelectorAll("span")].find((e) => e.childElementCount === 0 && e.textContent.trim() === "Underruns")?.nextElementSibling?.textContent));
  await op({ op: "setTrack", id: "master", mute: true }); await op({ op: "sceneSave", id: s1.id });
  await op({ op: "sceneRecall", id: s2.id }); await op({ op: "setTrack", id: "master", mute: true }); await op({ op: "sceneSave", id: s2.id });
  await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click()); await wait(900);
  await inv("studio_prepare"); await page.evaluate(() => document.querySelector('button[aria-label="Play"]')?.click()); await wait(500);
  for (let i = 0; i < 20; i++) { await op({ op: "sceneRecall", id: i % 2 ? s2.id : s1.id }); await wait(100); }
  const u = await under();
  check("twenty scenes in two seconds while it plays, no underruns", u === 0, `${u}`);
  await page.evaluate(() => (document.querySelector('button[aria-label="Pause"]') ?? document.querySelector('button[aria-label="Stop"]'))?.click()); await wait(200);

  // ---- the downmix and the layouts: a tone of its own on every channel
  const F = [300, 500, 700, 60, 1100, 1300], five = path.join(dir, "five.wav"), H = Math.SQRT1_2;
  make(F.map((f) => tone(f)), "5.1", five);
  const up = (layout, more = {}) => ({ kind: "upmix", centreLevel: 1, surroundLevel: 1, decorrelation: 0, rearDelayMs: 0, rearHighCutHz: 20000, frontWidth: 1, lfe: false, layout, ...more });
  const row = (m, c) => F.map((f) => m.at(c, f) / 0.2);
  const same = (x, y) => x.every((v, i) => near(v, y[i]));
  let m = await render(five, up("stereo"), { downmix: { headroom: false } });
  check("5.1 to stereo at the ITU levels, the LFE left out", m.ch === 2 && same(row(m, 0), [1, 0, H, 0, H, 0]) && same(row(m, 1), [0, 1, H, 0, 0, H]), row(m, 0).map((v) => v.toFixed(3)).join());
  m = await render(five, up("stereo"), { downmix: { centreDb: -6, surroundDb: -60, lfeDb: -10, headroom: false } });
  check("each level as it is set", same(row(m, 0), [1, 0, 0.5012, 0.3162, 0, 0]), row(m, 0).map((v) => v.toFixed(3)).join());
  m = await render(five, up("7.1"));
  check("5.1 to 7.1: every channel on its own speaker", m.ch === 8 && [0, 1, 2, 3, 6, 7].every((c, i) => near(m.at(c, F[i]) / 0.2, 1)) && same(row(m, 4), [0, 0, 0, 0, 0, 0]));
  const seven = path.join(dir, `finish-${k}.wav`), src = read(five);
  const half = await render(seven, up("5.1"));
  check("7.1 to 5.1 with the headroom kept is 6 dB down, where sides and backs could add up", near(half.at(0, F[0]) / 0.2, 0.5) && near(half.at(4, F[4]) / 0.2, 0.5));
  m = await render(seven, up("5.1"), { downmix: { headroom: false } });
  check("and back to 5.1: the same samples", m.ch === 6 && m.raw.equals(src.raw), `${m.raw.length / 24} frames`);
  // the LFE
  const low = path.join(dir, "low.wav"); make([`${tone(40)}+${tone(1000)}`, `${tone(40)}+${tone(1000)}`], "stereo", low);
  const off = await render(low, up("5.1")), on = await render(low, up("5.1", { lfe: true })), man = await render(low, up("5.1"), { bassManagement: true });
  check("the LFE is silent until it is asked for, then holds only the low end", off.at(3, 40) < 1e-5 && on.at(3, 40) > 0.1 && dB(on.at(3, 1000) / on.at(3, 40)) < -60, `40 Hz ${dB(on.at(3, 40)).toFixed(1)} dB, 1 kHz ${dB(on.at(3, 1000)).toFixed(1)} dB`);
  check("bass management moves the lows there and out of the mains", man.at(3, 40) > 0.1 && dB(man.at(2, 40) / off.at(2, 40)) < -20 && near(man.at(2, 1000), off.at(2, 1000), 0.004), `centre 40 Hz ${dB(man.at(2, 40) / off.at(2, 40)).toFixed(1)} dB`);

  // ---- matrix decoding: one sound encoded to the back, one to the centre
  const back = path.join(dir, "back.wav"), mid = path.join(dir, "mid.wav");
  make([tone(1000, 0.2 * H), tone(1000, -0.2 * H)], "stereo", back); make([tone(1000, 0.2 * H), tone(1000, 0.2 * H)], "stereo", mid);
  const lv = (m) => [0, 1, 2, 3, 4, 5].map((c) => m.at(c, 1000, 96000) / 0.2);
  const mb = lv(await render(back, up("5.1", { decode: "matrix" }))), mm = lv(await render(mid, up("5.1", { decode: "matrix" }))), am = lv(await render(back, up("5.1")));
  const gap = (v, home) => Math.min(...v.flatMap((x, i) => (home.includes(i) ? [] : [dB(Math.hypot(...home.map((h) => v[h]))) - dB(x)])));
  check("a sound encoded to the back comes from the surrounds", Math.abs(dB(Math.hypot(mb[4], mb[5]))) < 0.5 && gap(mb, [4, 5]) > 30, `${dB(Math.hypot(mb[4], mb[5])).toFixed(2)} dB, ${gap(mb, [4, 5]).toFixed(0)} dB over the rest`);
  check("one encoded to the centre from the centre", Math.abs(dB(mm[2])) < 0.5 && gap(mm, [2]) > 30, `${dB(mm[2]).toFixed(2)} dB, ${gap(mm, [2]).toFixed(0)} dB over the rest`);
  check("Ambience stays what it was: it keeps out-of-phase sound in front", am[4] < 0.01 && am[0] > 0.5);

  // ---- pan over several speakers
  const mono = path.join(dir, "mono.wav"); make([tone(1000)], "mono", mono);
  const placed = [];
  for (const azimuth of [-30, 30, 0, -110, 110, -70]) { const v = lv(await render(mono, { kind: "objects", target: "5.1", listenerYaw: 0, objects: [{ azimuth, elevation: 0, gainDb: 0, mute: false, lfe: false }] })); placed.push({ azimuth, v, power: Math.hypot(...v), on: v.map((x, i) => (x > 0.02 ? i : -1)).filter((i) => i >= 0).join("+") }); }
  check("a source panned over 5.1 comes from the speakers beside it", placed.map((p) => p.on).join(" ") === "0 1 2 4 5 0+4", placed.map((p) => `${p.azimuth}°: ${p.on}`).join(", "));
  check("at one power all the way round", placed.every((p) => Math.abs(dB(p.power / placed[0].power)) < 0.3), placed.map((p) => p.power.toFixed(3)).join());

  // ---- speaker names: typed in the array, there after a restart of the page, and in the stems
  await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("01"))?.click()); await wait(900);
  await inv("studio_new");
  const find = (t) => page.evaluate((t) => { const e = [...document.querySelectorAll("main button, main [role=radio], main [role=switch]")].find((b) => b.textContent.trim().startsWith(t) || b.getAttribute("aria-label") === t); e?.click(); return !!e; }, t);
  await find("Array"); await wait(400);
  if (!(await page.$('select[aria-label="Load a preset layout"]'))) { await find("Custom speaker array"); await wait(400); }
  await page.select('select[aria-label="Load a preset layout"]', "5.1"); await wait(300);
  await page.evaluate(() => document.querySelector('table[aria-label="Speakers"] tbody tr').click()); await wait(200);
  await page.focus('input[aria-label="Speaker name"]'); await page.keyboard.down("Control"); await page.keyboard.press("a"); await page.keyboard.up("Control"); await page.keyboard.type("Balcony links"); await wait(400);
  await page.reload(); await page.waitForSelector("nav button"); await wait(1500);
  const doc = await page.evaluate(() => { for (const k of Object.keys(localStorage)) { try { const v = JSON.parse(localStorage[k]); const l = v.layout ?? v; if (l?.speakers) return l; } catch { /* not this one */ } } return null; });
  check("a speaker keeps the name it was given", doc?.speakers[0].name === "Balcony links", doc?.speakers.map((s) => s.name).join());
  const set = await inv("export_stems", { input: five, outputDir: dir, mode: { kind: "bypass" }, params: P, bits: "float32", rate: null, overwrite: true, layout: JSON.stringify({ format: "vyomdhvani-speaker-layout", version: 1, layout: doc }), layoutBassManagement: false });
  const first = set.stems[0], text = fs.readFileSync(path.isAbsolute(set.manifest) ? set.manifest : path.join(set.directory, set.manifest), "utf8");
  check("the name is on its stem and in the manifest", /Balcony links/.test(first.name) && /Balcony/.test(first.file) && /Balcony links/.test(text), first.file);
  const stem = read(path.isAbsolute(first.file) ? first.file : path.join(set.directory, first.file));
  check("and the stem holds that speaker", stem.ch === 1 && stem.at(0, 300) > 0.1);
} catch (e) { check("the run finished", false, String(e?.stack ?? e).slice(0, 500)); }
try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
console.log(bad ? `${bad} FAILED` : "all checks passed");
process.exit(bad ? 1 : 0);
