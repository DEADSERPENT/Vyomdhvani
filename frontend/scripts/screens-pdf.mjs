// Regenerates docs/Vyomdhvani-screens.pdf from the running interface.
//
//   1. npm run dev -- --port 1421        (browser preview with the simulated audio engine)
//   2. BASE=http://127.0.0.1:1421 node scripts/screens-pdf.mjs <out-dir>
//   3. python (pypdf) merges <out-dir>/pages/*.pdf into docs/Vyomdhvani-screens.pdf
//
// Every screen is captured with real clicks, so the PDF shows what the interface does, not a mock-up.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import puppeteer from "puppeteer-core";

const BASE = process.env.BASE ?? "http://127.0.0.1:1421";
const CHROME = process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";
const OUT = path.resolve(process.argv[2] ?? "screens-out");
const DATE = process.env.CAPTURE_DATE ?? "16 December 2026";
const W = 1440, H = 900, BAND = 84;
const here = path.dirname(fileURLToPath(import.meta.url));
const FONT = path.resolve(here, "../node_modules/@fontsource/instrument-serif/files/instrument-serif-latin-400-normal.woff2");

fs.mkdirSync(path.join(OUT, "shots"), { recursive: true });
fs.mkdirSync(path.join(OUT, "pages"), { recursive: true });

const browser = await puppeteer.launch({ executablePath: CHROME, headless: true, args: ["--no-sandbox"] });
const page = await browser.newPage();
await page.setViewport({ width: W, height: H, deviceScaleFactor: 2 });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

const clickText = (selector, re) =>
  page.evaluate((selector, re) => {
    const el = [...document.querySelectorAll(selector)].find((x) => new RegExp(re, "i").test(x.textContent.replace(/\s+/g, " ").trim()));
    el?.click();
    return !!el;
  }, selector, re);
const nav = (n) => page.evaluate((n) => [...document.querySelectorAll("nav button")].find((x) => x.textContent.replace(/\s/g, "").startsWith(n))?.click(), n);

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
await wait(800);

const shots = [];
const snap = async (id) => {
  const file = path.join(OUT, "shots", `${id}.jpg`);
  await page.screenshot({ path: file, type: "jpeg", quality: 90 });
  shots.push(id);
};

// 01 Bench, idle
await snap("01");
// load the demo track, then the loaded Bench
await clickText("button", "^open$");
await wait(2600);
await snap("02");

// 03 Spatial: 5.1 upmix
await nav("03"); await wait(1200);
await clickText("[role=radio]", "5\\.1 / 7\\.1 upmix"); await wait(2600);
await snap("03");
// 04 Spatial: head close-up
await clickText("[role=group] button", "^head$"); await wait(1600);
await snap("04");
await clickText("[role=group] button", "^3d$"); await wait(600);
// 05 Spatial: custom speaker array editor
await clickText("[role=switch]", "custom speaker array"); await wait(1400);
await snap("05");
await clickText("[role=switch]", "custom speaker array"); await wait(600);
// 06 Spatial: HRTF orbit with live position readout and output bus
await clickText("[role=radio]", "HRTF orbit"); await wait(3200);
await snap("06");
await clickText("[role=radio]", "^original$"); await wait(400);

for (const [id, n] of [["07", "04"], ["08", "05"], ["09", "07"], ["10", "08"]]) {
  await nav(n); await wait(1500); await snap(id);
}
// 11 Guide on the equaliser topic
await nav("09"); await wait(900);
await clickText("button", "Equaliser and output stage"); await wait(700);
await snap("11");
// 12 About
await page.evaluate(() => document.querySelector('button[aria-label="About Vyomdhvani"]')?.click());
await wait(900); await snap("12");
await page.keyboard.press("Escape"); await wait(500);
// 13 Library, 14 Mastering lab, 15 Settings
for (const [id, n] of [["13", "02"], ["14", "06"], ["15", "10"]]) {
  await nav(n); await wait(id === "14" ? 2600 : 1300); await snap(id);
}

// 16 Bench: the engine graph, with a stage opened
await nav("01"); await wait(1200);
await clickText("[role=radio]", "^graph$"); await wait(1400);
await clickText("[aria-label='Signal graph'] button", "Spatial mode"); await wait(900);
await snap("16");
// 17 Settings: engine health and threads
await nav("10"); await wait(1400);
await page.evaluate(() => {
  const h = [...document.querySelectorAll("span,h2,h3")].find((x) => x.textContent.trim().toLowerCase() === "engine");
  h?.scrollIntoView({ block: "center" });
  document.querySelector("details summary")?.click();
});
await wait(900); await snap("17");
// 18 Settings: third-party notices
await page.evaluate(() => window.scrollTo(0, 0));
await clickText("button", "third-party notices"); await wait(1000);
await snap("18");
await page.keyboard.press("Escape"); await wait(400);

// 19 DSP: the compressor with its live gain-reduction meter and the knob groups
await nav("05"); await wait(900);
await page.evaluate(() => { const b = document.querySelector('button[aria-label="Compressor bypassed"]'); b?.click(); });
await wait(900);
await page.evaluate(() => { [...document.querySelectorAll("h2")].find((x) => x.textContent.trim().toLowerCase() === "compressor")?.scrollIntoView({ block: "start" }); });
await wait(1200); await snap("19");
// 20 Equaliser: band selector and the output stage with fader, peak meter and limiter reduction
await nav("04"); await wait(1000);
await page.evaluate(() => { for (const el of document.querySelectorAll("div")) if (el.scrollHeight > el.clientHeight + 50 && /auto|scroll/.test(getComputedStyle(el).overflowY)) el.scrollTop = el.scrollHeight; });
await wait(1000); await snap("20");
// 21 Spatial lab: the knob set for the orbit
await nav("03"); await wait(900);
await clickText("[role=radio]", "HRTF orbit"); await wait(2200);
await snap("21");
await clickText("[role=radio]", "^original$"); await wait(400);

// splash and setup screens are captured from the real applications into screenshort/
const STATIC = [
  ["22", "Workstation splash", "Shown while the engine starts: a polar spectrum, the studio mark, and the real start-up stage with its progress.", path.resolve(here, "../../screenshort/splash/workstation-splash.png")],
  ["23", "Setup splash", "Vyomdhvani Setup opens on the same splash language, with the sunset acoustic landscape.", path.resolve(here, "../../screenshort/splash/setup-splash.png")],
  ["24", "Setup", "Install, customise, update, repair, verify and uninstall from one window, per user, with no administrator rights.", path.resolve(here, "../../screenshort/setup-welcome.png")],
];

const PAGES = {
  "01": ["Bench", "Idle: the first screen, before any track is loaded."],
  "02": ["Bench", "A track playing: the programme waveform, a clickable signal path, output peak meters with clip lamps and compressor and limiter gain reduction, A/B original comparison at matched loudness, and source measurements."],
  "03": ["Spatial lab", "The listening field in 5.1 speaker upmix: shaded speakers, level-driven waves, a dB reading per speaker, and the output bus with a live peak per channel."],
  "04": ["Spatial lab", "Listener close-up: head and neck drawn from a 3D scan; the ears light with the real left and right level."],
  "05": ["Spatial lab", "Speaker array editor: two-line speaker badges, and an inspector split into position and routing with delay alignment."],
  "06": ["Spatial lab", "HRTF orbit for headphones: the position readout shows the engine's real azimuth and elevation, the orbit period and the wet mix, beside the output bus."],
  "07": ["Equaliser", "Seven-band parametric EQ with the engine-measured live spectrum (source outline, output fill), per-band solo and bypass, and auto-gain."],
  "08": ["DSP", "Effects rack: reorderable signal chain with hardware-style bypass switches, venues, and transfer curves for compressor, filters and saturation."],
  "09": ["Devices", "Render endpoints, capability probe and the channel test: click a speaker, hear its tone, confirm what you heard."],
  "10": ["Export", "Export: stems (one mono WAV per output channel plus a manifest) and session files, below the format and summary panels."],
  "11": ["Guide", "Long-form explanations, kept out of the working screens."],
  "12": ["About", "Product name, developer, version and copyright, with links to system information and licences."],
  "13": ["Library", "Media pool: folder scan with a summary strip, search and sort, per-file play, queue and remove, the loaded-track inspector and the play queue."],
  "14": ["Mastering lab", "Loudness against a delivery target, loudness history and mastering checks, with a VU meter, peak meter, spectrum analyser (hover, zoom, averaging, peak hold, freeze), vectorscope and spectrogram."],
  "15": ["Settings", "Motion preference, saved data and a redacted diagnostics report that stays on the machine."],
  "16": ["Bench: graph", "The engine's graph as it runs: each stage with channels and latency, a live peak per stage, and signal flowing down the line. Click a stage for its peak hold and a way into its editor."],
  "17": ["Settings: engine", "Real-time health from the diagnostics worker: block timing, late blocks, underruns and graph changes, with the threads the engine runs."],
  "19": ["DSP: dynamics", "The compressor with its measured gain-reduction meter, a transfer curve, and rotary controls with calibrated scales: logarithmic for time, bipolar for trims, wet/dry for every blend."],
  "20": ["Equaliser: output", "Band selector with filter glyphs and bypass lamps, and the output stage: console fader, stereo peak meter with clip lamp, and limiter gain reduction."],
  "21": ["Spatial lab: controls", "The same rotary, wet/dry and bypass controls drive the spatial modes; every value takes typed entry, fine adjustment and double-click reset."],
  "18": ["Settings: notices", "Third-party software and data licences, with the full licence text for each."],
};

const fontB64 = fs.readFileSync(FONT).toString("base64");
const css = `
@font-face{font-family:"Instrument Serif";src:url(data:font/woff2;base64,${fontB64}) format("woff2");}
*{box-sizing:border-box}html,body{margin:0;background:#11100e}
body{color:#e9e4d8;font-family:"Segoe UI",system-ui,sans-serif}
.band{height:${BAND}px;padding:14px 28px 0;position:relative;background:#11100e}
.band h1{font:400 34px/1 "Instrument Serif",serif;margin:0;display:flex;gap:14px;align-items:baseline}
.band h1 b{font-weight:400}
.band p{margin:7px 0 0;font-size:13.5px;color:#a8a293}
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
for (const id of shots) {
  const [title, sub] = PAGES[id];
  const b64 = fs.readFileSync(path.join(OUT, "shots", `${id}.jpg`)).toString("base64");
  await render(id, `<div class="band"><h1><b>${id}</b><b>${title}</b></h1><p>${sub}</p><span class="ver">VYOMDHVANI 0.1.0</span></div><img src="data:image/jpeg;base64,${b64}">`, BAND + H);
}
for (const [id, title, sub, file] of STATIC) {
  const b64 = fs.readFileSync(file).toString("base64");
  await render(id, `<div class="band"><h1><b>${id}</b><b>${title}</b></h1><p>${sub}</p><span class="ver">VYOMDHVANI 0.1.0</span></div><img class="fit" src="data:image/png;base64,${b64}">`, BAND + H);
}
await browser.close();
console.log(`captured ${shots.length} screens into ${OUT}`);
