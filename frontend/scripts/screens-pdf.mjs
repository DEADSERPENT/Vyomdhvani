// Regenerates docs/reference/Vyomdhvani-screens new UI.pdf from the running interface.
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

const clickText = (selector, re) =>
  page.evaluate((selector, re) => {
    const el = [...document.querySelectorAll(selector)].find((x) => new RegExp(re, "i").test((x.getAttribute("aria-label") || x.textContent).replace(/\s+/g, " ").trim()));
    el?.click();
    return !!el;
  }, selector, re);
// the top bar: every section is a tab titled "NN Name"
const nav = (n) => page.evaluate((n) => [...document.querySelectorAll("nav button")].find((x) => (x.title || "").startsWith(n))?.click(), n);
const scrollTo = (re) => page.evaluate((re) => { [...document.querySelectorAll("h2")].find((x) => new RegExp(re, "i").test(x.textContent))?.scrollIntoView({ block: "start" }); }, re);
const scrollPanes = (to) => page.evaluate((to) => { for (const el of document.querySelectorAll("main div")) if (el.scrollHeight > el.clientHeight + 50 && /auto|scroll/.test(getComputedStyle(el).overflowY)) el.scrollTop = to < 0 ? el.scrollHeight : to; }, to);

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

// Bench: idle, then playing (the signal path is the engine graph, live)
await snap("Bench", "Idle: the first screen, before any track is loaded. Star dust drifts across the whole workspace and settles onto the still lines of a ringing tone, then re-forms into the next pattern every 2.4 seconds; it fades out on the left so the headline sits on clean ground.");
await clickText("button", "^open$");
await wait(2800);
await nav("08"); await wait(1200);
await snap("Bench", "A track playing: the programme waveform, a clickable signal path with per-stage bypass, output peak meters with compressor and limiter gain reduction, A/B original comparison at matched loudness, and source measurements.");

// Library
await nav("03"); await wait(1400);
await snap("Library", "Media pool: folder scan with a summary strip, search and sort, per-file play, queue and remove, the loaded-track inspector and the play queue.");

// Studio: empty, then eight tracks on the timeline, then the mixer with its meters running
await nav("02"); await wait(1200);
await snap("Studio", "Production timeline, before any audio: tempo and meter, snap and grid, the session summary, and the edit history with undo and redo.");
for (let i = 0; i < 4; i++) { await clickText("button", "^\s*import"); await wait(450); }
await wait(1200);
await page.mouse.click(700, 215); await wait(400);
await snap("Studio: arrange and mixer", "The workstation layout: eight tracks on 30 px lanes with the clip name over its waveform, a ruler with tempo, bars and time, and the mixer docked under the timeline with a strip per track (pan, mute, solo, level fader, live peak meter with peak hold) and a master meter. The splitter between them is draggable.");
await clickText("button,[role=radio]", "^l$"); await wait(900);
await snap("Studio: tall tracks", "The same session at the tallest lane height: the clip name sits in a bar above the waveform, and each track header has two rows with its level fader. Lane height is a three-step setting (S, M, L) that is remembered.");
await clickText("button,[role=radio]", "^s$"); await wait(500);

// Spatial lab
await nav("01"); await wait(1400);
await snap("Spatial lab", "The listening field in stereo: shaded speakers, level-driven waves, a dB reading per speaker, and the mode, array, parameter and preset panels beside it.");
await clickText("[role=radio]", "5\\.1 / 7\\.1 upmix"); await wait(2800);
await snap("Spatial lab: 5.1", "The listening field in 5.1 speaker upmix: shaded speakers, level-driven waves, a dB reading per speaker, and the output bus with a live peak per channel.");
await clickText("[role=group] button", "^head$"); await wait(1600);
await snap("Spatial lab: head", "Listener close-up: head and neck drawn from a 3D scan; the ears light with the real left and right level.");
await clickText("[role=group] button", "^3d$"); await wait(600);
await clickText("button,[role=radio]", "^array$"); await wait(600);
await clickText("[role=switch]", "custom speaker array"); await wait(1500);
await snap("Spatial lab: array", "Speaker array editor: position and routing for every speaker, with delay alignment.");
await clickText("[role=switch]", "custom speaker array"); await wait(600);
await clickText("button,[role=radio]", "^parameters$"); await wait(400);
await clickText("[role=radio]", "HRTF orbit"); await wait(3400);
await snap("Spatial lab: HRTF orbit", "HRTF orbit for headphones: the position readout shows the engine's real azimuth and elevation, the orbit period and the wet mix, beside the output bus.");
await scrollPanes(-1); await wait(700);
await snap("Spatial lab: controls", "The rotary, wet/dry and bypass controls drive the spatial modes; every value takes typed entry, fine adjustment and double-click reset.");
await scrollPanes(0);
if (await clickText("button,[role=radio]", "^3d$")) {
  await wait(1800);
  await snap("Spatial lab: objects", "3D: every source is placed in space by direction and height, and rendered to headphones with the HRTF or to 5.1 and 7.1 speakers.");
  await page.keyboard.press("Escape"); await wait(500);
}
await clickText("[role=radio]", "^original$"); await wait(500);

// EQ, DSP, Mastering, Devices, Export
await nav("04"); await wait(1500);
await snap("Equaliser", "Seven-band parametric EQ with the engine-measured live spectrum (source outline, output fill), per-band solo and bypass, and auto-gain.");
await scrollPanes(-1); await wait(1000);
await snap("Equaliser: output", "Band selector with filter glyphs and bypass lamps, and the output stage: console fader, stereo peak meter with clip lamp, and limiter gain reduction.");
await nav("05"); await wait(1500);
await snap("DSP", "Effects rack: the reorderable signal chain stays pinned on the left; choose a stage and its editor opens beside it, with venues underneath.");
await page.evaluate(() => { document.querySelector('button[aria-label="Compressor bypassed"]')?.click(); });
await wait(700);
await wait(1000);
await snap("DSP: dynamics", "The compressor editor: transfer curve, measured gain-reduction meter and rotary controls with calibrated scales: logarithmic for time, bipolar for trims, wet/dry for every blend.");
await clickText("li", "reverb"); await wait(900);
await snap("DSP: reverb", "Choosing another stage in the chain opens its editor: the reverb with its decay, damping, pre-delay, early reflections and wet/dry knobs, and the venues under it.");
await nav("06"); await wait(2800);
await snap("Mastering lab", "Loudness against a delivery target, loudness history and mastering checks, with a VU meter, peak meter, spectrum analyser, vectorscope and spectrogram.");
await nav("09"); await wait(1500);
await snap("Devices", "Render endpoints, capability probe and the channel test: click a speaker, hear its tone, confirm what you heard.");
await nav("07"); await wait(1500);
await snap("Export", "Export: stems (one mono WAV per output channel plus a manifest) and session files, below the format and summary panels.");

// Guide, About
await nav("10"); await wait(900);
await clickText("button", "Equaliser and output stage"); await wait(800);
await snap("Guide", "Long-form explanations, kept out of the working screens.");
await page.evaluate(() => document.querySelector('button[aria-label="About Vyomdhvani"]')?.click());
await wait(1000);
await snap("About", "Product name, developer, version and copyright, with links to system information and licences.");
await page.keyboard.press("Escape"); await wait(500);

// Settings: top, engine health, notices
await nav("11"); await wait(1400);
await snap("Settings", "Motion preference, saved data, project safety and a redacted diagnostics report that stays on the machine.");
await page.evaluate(() => {
  const h = [...document.querySelectorAll("span,h2,h3")].find((x) => x.textContent.trim().toLowerCase() === "engine");
  h?.scrollIntoView({ block: "center" });
  document.querySelector("details summary")?.click();
});
await wait(1000);
await snap("Settings: engine", "Real-time health from the diagnostics worker: block timing, late blocks, underruns and graph changes, with the threads the engine runs.");
await page.evaluate(() => { for (const el of document.querySelectorAll("main div")) el.scrollTop = 0; window.scrollTo(0, 0); });

// the splash (800 x 440) and Setup (1080 x 680) windows, drawn from the real HTML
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
// Setup: its UI talks to the Tauri shell, so a stand-in answers with what a fresh machine reports
const setupBridge = () => {
  const info = { installed: false, version: "", dir: "", size_mb: 0, desktop: true, start_menu: true, assoc: true, payload_version: "0.1.0", compare: 1, default_dir: "C:\\Users\\You\\AppData\\Local\\Programs\\Vyomdhvani", payload_mb: 84, has_payload: true, webview2: true };
  const none = () => Promise.resolve(null);
  window.__TAURI__ = {
    core: { invoke: (cmd) => (cmd === "get_info" ? Promise.resolve(info) : cmd === "launch_mode" ? Promise.resolve("install") : cmd === "check_running" ? Promise.resolve(false) : none()) },
    event: { listen: () => Promise.resolve(() => {}) },
  };
};
await stat("setup-welcome", "Setup", "Install, customise, update, repair, verify and uninstall from one window, per user, with no administrator rights.", async (p) => {
  await p.evaluateOnNewDocument(setupBridge);
  await p.goto(fileUrl("setup/ui/index.html"), { waitUntil: "load" });
  await wait(1200);
}, [1080, 680]);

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
