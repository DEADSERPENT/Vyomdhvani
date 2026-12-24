// Regenerates docs/reference/Vyomdhvani-screens UI.pdf from the running interface.
//
//   1. npm run dev -- --port 1421        (browser preview with the simulated audio engine)
//   2. BASE=http://127.0.0.1:1421 node scripts/screens-pdf.mjs <out-dir>
//   3. python (pypdf) merges <out-dir>/pages/*.pdf, in name order, into the PDF
//
// Every screen is captured with real clicks, so the PDF shows what the interface does, not a mock-up. The splash and
// Setup screens are the real HTML of those applications (Setup with its Tauri bridge stubbed).
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import puppeteer from "puppeteer-core";

const BASE = process.env.BASE ?? "http://127.0.0.1:1421";
const CHROME = process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";
const OUT = path.resolve(process.argv[2] ?? "screens-out");
const DATE = process.env.CAPTURE_DATE ?? new Date().toLocaleDateString("en-GB", { day: "numeric", month: "long", year: "numeric" });
const W = 1440, H = 900, BAND = 84;
const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "../..");
const FONT = path.resolve(here, "../node_modules/@fontsource/instrument-serif/files/instrument-serif-latin-400-normal.woff2");

fs.mkdirSync(path.join(OUT, "shots"), { recursive: true });
fs.mkdirSync(path.join(OUT, "pages"), { recursive: true });

const browser = await puppeteer.launch({ executablePath: CHROME, headless: true, args: ["--no-sandbox", "--allow-file-access-from-files"] });
const page = await browser.newPage();
await page.setViewport({ width: W, height: H, deviceScaleFactor: 2 });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

// a click that finds nothing stops the run, so no page can show something else than its caption
const clickText = async (selector, re) => {
  const hit = await page.evaluate((selector, re) => {
    const el = [...document.querySelectorAll(selector)].find((x) => x.getClientRects().length && [x.getAttribute("aria-label"), x.textContent].some((t) => t && new RegExp(re, "i").test(t.replace(/\s+/g, " ").trim())));
    el?.click();
    return !!el;
  }, selector, re);
  if (!hit) throw new Error(`nothing to click: ${selector} ${re}`);
};
// the top bar: every section is a tab titled "NN Name"
const nav = (n) => page.evaluate((n) => [...document.querySelectorAll("nav button")].find((x) => (x.title || "").startsWith(n))?.click(), n);

// A small library so the Library page has something to show. Paths are demonstration entries.
const library = [
  ["Interview.mp3", "MP3", 44100, 1, null, 1498, 24e6],
  ["Pink Study.flac", "FLAC", 44100, 2, 24, 187, 31e6],
  ["Room tone 5.1.wav", "WAV", 48000, 6, 24, 312, 172e6],
  ["Second Take.flac", "FLAC", 48000, 2, 24, 241, 38e6],
  ["Third Take.flac", "FLAC", 48000, 2, 24, 255, 41e6],
  ["Atmos bed 7.1.wav", "WAV", 48000, 8, 24, 242, 185e6],
].map(([name, codec, sampleRate, channels, bits, durationSecs, sizeBytes]) => ({ path: `C:\\Demo\\${name}`, name, codec, sampleRate, channels, bits, durationSecs, sizeBytes }));

await page.goto(BASE, { waitUntil: "networkidle0" });
await page.evaluate((library) => {
  localStorage.clear();
  localStorage.setItem("vyomdhvani.settings.v1", JSON.stringify({ library, queue: library.slice(1, 4).map((i) => i.path) }));
}, library);
await page.reload({ waitUntil: "networkidle0" });
await wait(9000);

const shots = [];
const PAGES = {};
let n = 0;
const snap = async (title, sub) => {
  const id = String(++n).padStart(2, "0");
  await page.screenshot({ path: path.join(OUT, "shots", `${id}.jpg`), type: "jpeg", quality: 90 });
  shots.push(id);
  PAGES[id] = [title, sub];
};

const MODE = "[role=radiogroup][aria-label=Mode] [role=radio]";
const strip = async (i) => { // open the channel strip of a channel of the full-size mixer
  await page.evaluate((i) => [...document.querySelectorAll(".ms-ch[data-kind=audio]")][i].querySelectorAll("button").forEach((x) => { if (/strip/i.test(x.title) || /strip/i.test(x.getAttribute("aria-label") ?? "")) x.click(); }), i);
  await page.waitForSelector(".cs-panel"); await wait(500);
};
const pick = (text) => page.evaluate((t) => [...document.querySelectorAll(".pre-use")].find((x) => x.querySelector("b")?.textContent === t).click(), text);
const nudge = async (sel, key, times) => { await page.focus(sel); for (let i = 0; i < times; i++) await page.keyboard.press(key); };

// Opening screen
await snap("Opening screen", "The first screen, before any track is loaded. Star dust drifts across the workspace and settles onto the still lines of a ringing tone, then re-forms into the next pattern. The first file opened leads to Spatial.");
await clickText("button", "^open$"); await wait(2800);

// 01 Spatial
await nav("01"); await wait(1600);
await snap("Spatial: original", "The file as it is, on the listening field: shaded speakers, level-driven waves and a dB reading per speaker, with the stereo image, phase correlation and balance measured live.");
await clickText(MODE, "^5\\.1 / 7\\.1"); await wait(2800);
await snap("Spatial: 5.1 / 7.1 upmix", "Stereo spread over 5.1 or 7.1 speakers, with centre, surround and decorrelation controls and the output bus with a live peak per channel.");
await clickText("button,[role=radio]", "^matrix lt/rt$"); await wait(1500);
await snap("Spatial: matrix decoding", "Surrounds from the Lt/Rt matrix decoder: stereo that carries encoded surround is steered back to the speakers it was mixed for.");
await clickText(MODE, "^3d"); await wait(2800);
await snap("Spatial: 3D", "3D: the parts of the music are placed around the listener. Choose a scene, then set its width, height, room and movement, for headphones or for speakers.");
await clickText("[role=group] button", "^split$"); await wait(1500);
await snap("Spatial: split view", "The 3D scene with the view from the top and from the front beside it.");
await clickText("[role=group] button", "^head$"); await wait(1600);
await snap("Spatial: head", "Listener close-up: head and neck drawn from a 3D scan; the ears light with the real left and right level.");
await clickText("[role=group] button", "^3d$");
await clickText(MODE, "^original"); await wait(900);
await clickText("button,[role=radio]", "^array$"); await wait(600);
await clickText("[role=switch]", "custom speaker array"); await wait(1500);
await snap("Spatial: speaker array", "Speaker array editor: a name, position and output for every speaker, with delay alignment and bass management.");
await clickText("[role=switch]", "custom speaker array"); await wait(600);
await clickText("button,[role=radio]", "^parameters$"); await wait(400);

// 02 Studio: the timeline
await nav("02"); await wait(1200);
await snap("Studio: empty session", "Production timeline, before any audio: tempo and meter, snap and grid, the session summary and markers.");
for (let i = 0; i < 4; i++) { await clickText("button", "^import"); await wait(450); }
await wait(1200);
await page.mouse.click(700, 215); await wait(400);
await snap("Studio: arrange", "Eight tracks with the clip name over its waveform, a ruler with tempo, bars and time, the clip inspector, and the mixer docked under the timeline.");
await clickText("button,[role=radio]", "^l$"); await wait(900);
await snap("Studio: tall tracks", "The same session at the tallest lane height: the clip name sits in a bar above the waveform. Lane height is a three-step setting that is remembered.");
await clickText("button,[role=radio]", "^s$"); await wait(500);

// 02 Studio: the mixer
await page.keyboard.press("F3"); await page.waitForSelector(".ms"); await wait(900);
const group = async (kind, picks, name) => {
  await page.click('button[aria-label="Group channels"]'); await page.waitForSelector(".grp-pop");
  const rows = await page.$$(".grp-pop .grp-row");
  for (const i of picks) await rows[i].click();
  await wait(300);
  if (name) await snap("Studio: grouping channels", "Pick the channels, then choose how they go together: through a group bus with its own effects, under a VCA fader, or linked so that a move on one moves all.");
  await page.evaluate((k) => [...document.querySelectorAll(".grp-kinds button")].find((x) => x.querySelector("b").textContent === k).click(), kind); await wait(400);
};
await group("Group bus", [0, 1, 2], true);
await group("VCA", [3, 4]);
await group("Link", [5, 6]);
for (const [i, preset] of [[0, "Kick"]]) {
  await strip(i); await clickText(".cs-title button", "^presets$"); await page.waitForSelector(".pre-use"); await wait(300);
  await pick(preset); await wait(500);
  await snap("Studio: channel strip", "The strip of a track, bus or the master: input, gate, compressor, equaliser, delay, reverb and limiter in one panel, with the gain reduction live.");
  await clickText(".cs-title button", "^presets$"); await page.waitForSelector(".pre-use"); await wait(300);
  await snap("Studio: channel presets", "Eleven presets come with the application, and your own are kept under a name and used in any session.");
  await page.keyboard.press("Escape"); await wait(150); await page.keyboard.press("Escape"); await wait(300);
}
await strip(1);
await page.click('.cs-panel button[aria-label^="Compressor "]');
const KEY = 'select[aria-label="Compressor key"]';
await page.select(KEY, await page.$eval(KEY, (e) => e.options[1].value)); await wait(1200);
await snap("Studio: sidechain", "A key on the gate and compressor of every strip: another track turns this one down, on time whatever the strips delay.");
await page.keyboard.press("Escape"); await wait(300);
const face = (i) => `.ms-ch[data-channel]:nth-child(${i}) .fader-face`;
await nudge(face(1), "ArrowDown", 8); await nudge(face(3), "ArrowDown", 14); await nudge(face(4), "ArrowDown", 5); await wait(700);
await page.evaluate(() => document.activeElement?.blur()); await wait(300);
await snap("Studio: mixer", "The full-size mixer: tracks, group bus, VCA and master on one set of rows, with routing, effects, sends, pan, mute, solo, faders and peak meters. Tags show the groups a channel is in.");
await page.click('button[aria-label="Mixer scenes"]'); await page.waitForSelector(".pre-keep input"); await wait(200);
const keepScene = async (name) => { await page.type(".pre-keep input", name); await page.click(".pre-keep button"); await wait(400); };
await keepScene("Verse");
await page.keyboard.press("Escape"); await wait(200);
await nudge(face(7), "ArrowDown", 6); await wait(500);
await page.click('button[aria-label="Mixer scenes"]'); await page.waitForSelector(".pre-keep input"); await wait(200);
await keepScene("Chorus");
await snap("Studio: mixer scenes", "A scene keeps the whole mixer under a name and brings it back as one step that can be undone.");
await page.keyboard.press("Escape"); await wait(300);
await page.evaluate(() => document.activeElement?.blur());
await page.keyboard.press("F4"); await wait(1200);
await snap("Studio: routing", "The routing matrix: recording inputs, tracks, buses and the master, with outputs, sends and sidechain keys set by click, drag or keyboard. Connections that would loop are not offered.");
await page.keyboard.press("F4"); await wait(400);

// 03 Library
await nav("03"); await wait(1400);
await snap("Library", "Media pool: folder scan with a summary strip, search, ratings and tags, per-file play, queue and remove, a preview with its loudness, the loaded track and the play queue.");

// 04 to 06: EQ, DSP, Mastering
await nav("04"); await wait(1000);
await clickText("main button", "^vocal presence$"); await wait(1500);
await snap("Equaliser", "Seven-band parametric EQ over the engine-measured live spectrum, with solo and bypass per band, presets, and the output stage: fader, peak meter with clip lamp and limiter gain reduction.");
await nav("05"); await wait(1000);
await page.evaluate(() => { document.querySelector('button[aria-label="Compressor bypassed"]').click(); }); await wait(1500);
await snap("DSP: dynamics", "Effects rack: the signal chain on the left can be reordered; the chosen stage opens beside it. Here the compressor with its transfer curve and measured gain reduction, and the venues underneath.");
await clickText("li", "reverb"); await wait(300);
await page.click('button[aria-label="Reverb bypassed"]'); await wait(900);
await snap("DSP: reverb", "The reverb editor: decay, damping, pre-delay, early reflections and mix, with the venues under it.");
await nav("06"); await wait(4500);
await snap("Mastering", "Loudness against a delivery target, loudness history and mastering checks, with a VU meter, peak meter, spectrum analyser, vectorscope and spectrogram.");

// 07 Export, 08 Bench
await nav("07"); await wait(1500);
await snap("Export", "Batch export: add renders of one source, each with its own format, beside the processing graph and a summary, stems per output channel, and session files. Every file is validated before it is kept.");
await nav("08"); await wait(1200);
await snap("Bench", "A track playing: the programme waveform, a clickable signal path with per-stage bypass, output meters with compressor and limiter gain reduction, comparison with the original at matched loudness, and source measurements.");

// a surround source: the downmix, and a stereo render of it (the preview's file picker only gives stereo files)
await page.evaluate(async () => {
  const m = await import("/src/lib/store.ts"), s = m.store.get();
  m.store.set({ track: { ...s.track, path: "C:\\Demo\\Room tone 5.1.wav", name: "Room tone 5.1.wav", codec: "WAV", sampleRate: 48000, bits: 24, channels: 6, layout: "5.1", outputLayout: "stereo" }, exportInputs: ["C:\\Demo\\Room tone 5.1.wav"] });
});
await nav("01"); await wait(1500);
await page.waitForSelector('[role=group][aria-label="Downmix"]');
await snap("Spatial: downmix", "A 5.1 file on stereo speakers: the centre, surrounds and LFE each have a level in the fold, with the headroom kept or not.");
await page.evaluate(async () => { const m = await import("/src/lib/store.ts"); m.actions.addRender("stereo"); });
await nav("07"); await wait(1200);
await snap("Export: stereo render", "The same 5.1 file written as a stereo render, with the downmix levels beside the format.");

// Devices, Guide, About, Settings
await nav("09"); await wait(1500);
await snap("Devices", "Render endpoints, capability probe and the channel test: click a speaker, hear its tone, confirm what you heard.");
await nav("10"); await wait(900);
await clickText("button", "^channel presets and mixer scenes"); await wait(800);
await snap("Guide", "Long-form explanations, kept out of the working screens.");
await page.evaluate(() => document.querySelector('button[aria-label="About Vyomdhvani"]').click());
await wait(1000);
await snap("About", "Product name, developer, version and copyright, with links to system information and licences.");
await page.keyboard.press("Escape"); await wait(500);
await nav("11"); await wait(1000);
await snap("Settings", "Motion, audio output, saved data, session media, backups and templates, and a redacted diagnostics report that stays on the machine.");
await page.evaluate(() => document.querySelector("details summary").click()); await wait(700);
await snap("Settings: engine", "Real-time health of the engine: block timing, late blocks, underruns and graph changes, with the threads it runs.");

// the splash (800 x 440) and Setup (960 x 600) windows, drawn from the real HTML
const STATIC = [];
const stat = async (name, title, sub, open, [w, h] = [800, 440]) => {
  const p = await browser.newPage();
  await p.setViewport({ width: w, height: h, deviceScaleFactor: 2 });
  await open(p);
  await p.evaluate(() => document.fonts.ready);
  await wait(900);
  const file = path.join(OUT, "shots", `${name}.png`);
  await p.screenshot({ path: file });
  await p.close();
  STATIC.push([title, sub, file]);
};
const fileUrl = (rel) => pathToFileURL(path.resolve(root, rel)).href;
await stat("splash", "Workstation splash", "Shown while the engine starts: a signal-orange star rising over a planet whose horizon is a waveform, with the real start-up stage and its progress. It reaches 100%, then the main window opens on its own.",
  (p) => p.goto(fileUrl("frontend/public/splash.html") + "?p=68", { waitUntil: "load" }));
await stat("setup-splash", "Setup splash", "Vyomdhvani Setup opens on the same splash language, with the sunset acoustic landscape.",
  (p) => p.goto(fileUrl("setup/ui/splash.html"), { waitUntil: "load" }));
// Setup answers for itself when it is opened outside its own window, one address per screen
for (const [screen, title, sub] of [
  ["welcome", "Setup: welcome", "Install, customise, update, repair, verify and uninstall from one window."],
  ["installing&p=62", "Setup: installing", "Each step ticks off with its own time while the backdrop re-forms."],
  ["installed", "Setup: finished", "Installed and ready to open."],
  ["manage", "Setup: manage", "Run again, Setup offers update, repair, modify, verify and uninstall."],
]) await stat(`setup-${screen.split("&")[0]}`, title, sub, (p) => p.goto(`${fileUrl("setup/ui/index.html")}?screen=${screen}&still=1`, { waitUntil: "load" }).then(() => p.evaluate((n) => { if (n) { S.t0 = -1e9; P.target = P.shown = n; } }, Number(screen.split("p=")[1] ?? 0))), [960, 600]);

const fontB64 = fs.readFileSync(FONT).toString("base64");
const css = `
@font-face{font-family:"Instrument Serif";src:url(data:font/woff2;base64,${fontB64}) format("woff2");}
*{box-sizing:border-box}html,body{margin:0;background:#11100e}
body{color:#e9e4d8;font-family:"Segoe UI",system-ui,sans-serif}
.band{height:${BAND}px;padding:14px 28px 0;position:relative;background:#11100e}
.band h1{font:400 34px/1 "Instrument Serif",serif;margin:0;display:flex;gap:14px;align-items:baseline}
.band h1 b{font-weight:400}
.band p{margin:7px 0 0;font-size:13.5px;color:#a8a293;max-width:1180px}
.band .ver{position:absolute;right:30px;top:20px;font-size:14px;letter-spacing:.04em;color:#ff5a36}
img{display:block;width:${W}px;height:${H}px}img.fit{object-fit:contain;background:#11100e}
.cover{width:${W}px;height:709px;padding:150px 80px;background:#11100e}
.cover h1{font:400 108px/1 "Instrument Serif",serif;margin:0 0 22px;color:#e9e4d8}
.cover .a{font-size:26px;color:#ff5a36}.cover .b{font-size:20px;margin:22px 0 34px}
.cover .c{font-size:16.5px;line-height:1.6;color:#a8a293;max-width:880px;margin:0 0 24px}
.cover .d{font-size:16.5px;color:#a8a293}`;

const render = async (name, html, height) => {
  const p = await browser.newPage();
  await p.setContent(`<!doctype html><meta charset="utf-8"><style>${css}</style>${html}`, { waitUntil: "load" });
  await p.evaluate(() => document.fonts.ready);
  await p.pdf({ path: path.join(OUT, "pages", `${name}.pdf`), width: `${W}px`, height: `${height}px`, printBackground: true, pageRanges: "1" });
  await p.close();
};

await render("00", `<div class="cover"><h1>Vyomdhvani</h1><div class="a">Spatial audio workstation &nbsp;·&nbsp; Version 0.1.0</div><div class="b">Interface screens</div>
<p class="c">Interface screens, captured ${DATE}.</p><div class="d">Deadserpent Studios</div></div>`, 709);
let no = 0;
for (const id of shots) {
  const [title, sub] = PAGES[id];
  const b64 = fs.readFileSync(path.join(OUT, "shots", `${id}.jpg`)).toString("base64");
  await render(id, `<div class="band"><h1><b>${id}</b><b>${title}</b></h1><p>${sub}</p><span class="ver">VYOMDHVANI 0.1.0</span></div><img src="data:image/jpeg;base64,${b64}">`, BAND + H);
  no = Number(id);
}
for (const [title, sub, file] of STATIC) {
  const id = String(++no).padStart(2, "0");
  const b64 = fs.readFileSync(file).toString("base64");
  await render(id, `<div class="band"><h1><b>${id}</b><b>${title}</b></h1><p>${sub}</p><span class="ver">VYOMDHVANI 0.1.0</span></div><img class="fit" src="data:image/png;base64,${b64}">`, BAND + H);
}
await browser.close();
console.log(`captured ${shots.length} screens and ${STATIC.length} application windows into ${OUT}`);
