// Renders every image the Microsoft Store needs, all from vector so nothing is upscaled:
//   <out>/assets/*            the package's tile, logo and splash images (every scale)
//   <out>/listing/*           the Store listing images (logo, poster, box art, hero)
//   <out>/screenshots/*       four 1920 x 1080 screenshots of the interface
//
//   (preview server running)  BASE=http://127.0.0.1:1420 node tools/store-assets.mjs dist/store
//
// The screenshots come from the browser preview with the simulated engine, so levels and device names are demonstration data.
// Deadserpent Studios.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, "..");
const require = createRequire(path.join(root, "frontend", "package.json"));
const puppeteer = require("puppeteer-core");
const OUT = path.resolve(process.argv[2] ?? "dist/store");
const BASE = process.env.BASE ?? "http://127.0.0.1:1420";
const CHROME = process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";
const FONT = path.join(root, "frontend/node_modules/@fontsource/instrument-serif/files/instrument-serif-latin-400-normal.woff2");
const ITALIC = path.join(root, "frontend/node_modules/@fontsource/instrument-serif/files/instrument-serif-latin-400-italic.woff2");
// the final logo kit: every image below is built from its files, none is redrawn
const KIT = path.join(root, "Design book", "vyomdhvani logo kit");
const PNG = (...p) => `data:image/png;base64,${fs.readFileSync(path.join(KIT, ...p)).toString("base64")}`;
const ICON_ROUND = PNG("icons-full", "dark", "vyomdhvani-icon-1024.png");
const ICON_SQUARE = PNG("icons-full", "dark-square", "vyomdhvani-icon-1024.png");
const SYMBOL = PNG("symbol", "vyomdhvani-symbol-transparent-for-dark-2000.png");
const b64 = (f) => fs.readFileSync(f).toString("base64");

for (const d of ["assets", "listing", "screenshots"]) fs.mkdirSync(path.join(OUT, d), { recursive: true });

const css = `
@font-face{font-family:"Instrument Serif";src:url(data:font/woff2;base64,${b64(FONT)}) format("woff2");font-style:normal}
@font-face{font-family:"Instrument Serif";src:url(data:font/woff2;base64,${b64(ITALIC)}) format("woff2");font-style:italic}
*{box-sizing:border-box}html,body{margin:0;background:transparent}
body{font-family:"Segoe UI",system-ui,sans-serif;color:#F1E9DC}
.mono{font-family:"Cascadia Mono",Consolas,monospace;letter-spacing:.22em;color:#A49B8E}
.serif{font-family:"Instrument Serif",Georgia,serif;font-weight:400;line-height:1}
.serif em{font-style:italic}
.dark{background:#11100F}
.glow{background:radial-gradient(ellipse at 18% 0%,#F15A3A22,transparent 60%),#11100F}
`;

/** The product mark from the logo kit's app icons. `plate` is rounded (transparent corners) or square for bleed and tiles. */
const mark = (size, plate = "rounded") => `<img src="${plate === "rounded" ? ICON_ROUND : ICON_SQUARE}" width="${size}" height="${size}" style="display:block" alt="">`;

const browser = await puppeteer.launch({ executablePath: CHROME, headless: true, args: ["--no-sandbox"] });
const shot = async (file, w, h, body, { transparent = false } = {}) => {
  const p = await browser.newPage();
  await p.setViewport({ width: w, height: h, deviceScaleFactor: 1 });
  await p.setContent(`<!doctype html><meta charset="utf-8"><style>${css}</style><body style="width:${w}px;height:${h}px;overflow:hidden">${body}`, { waitUntil: "load" });
  await p.evaluate(() => document.fonts.ready);
  await p.screenshot({ path: file, omitBackground: transparent, clip: { x: 0, y: 0, width: w, height: h } });
  await p.close();
};
/** The logo kit symbol, centred in a box of w x h (it keeps its own proportions). */
const art = (w, h) => `<div style="width:${w}px;height:${h}px;display:grid;place-items:center"><img src="${SYMBOL}" style="width:${w}px;display:block" alt=""></div>`;

// ---- package images, at every scale Windows asks for
const scales = [[100, 1], [125, 1.25], [150, 1.5], [200, 2], [400, 4]];
const A = (n) => path.join(OUT, "assets", n);
const square = (n, base, plate) => (s, f) => shot(A(`${n}.scale-${s}.png`), Math.round(base * f), Math.round(base * f), `<div class="dark" style="width:100%;height:100%;display:grid;place-items:center">${mark(Math.round(base * f * 0.8), "square")}</div>`);
const wide = (w, h, name, splash) => (s, f) => {
  const W = Math.round(w * f), H = Math.round(h * f);
  return shot(A(`${name}.scale-${s}.png`), W, H, `<div class="glow" style="width:100%;height:100%;display:flex;align-items:center;justify-content:center;gap:${H * 0.07}px">${mark(Math.round(H * (splash ? 0.34 : 0.56)), "square")}<div><div class="serif" style="font-size:${H * (splash ? 0.2 : 0.27)}px">Vyom<em>dhvani</em></div><div class="mono" style="font-size:${H * 0.05}px;margin-top:${H * 0.05}px">SPATIAL AUDIO WORKSTATION</div></div></div>`);
};
const makers = [
  ["Square44x44Logo", (s, f) => shot(A(`Square44x44Logo.scale-${s}.png`), Math.round(44 * f), Math.round(44 * f), `<div style="width:100%;height:100%">${mark(Math.round(44 * f), "rounded")}</div>`, { transparent: true })],
  ["Square71x71Logo", square("Square71x71Logo", 71)],
  ["Square150x150Logo", (s, f) => shot(A(`Square150x150Logo.scale-${s}.png`), Math.round(150 * f), Math.round(150 * f), `<div class="dark" style="width:100%;height:100%;display:grid;place-items:center">${mark(Math.round(150 * f * 0.62), "square")}</div>`)],
  ["Square310x310Logo", square("Square310x310Logo", 310)],
  ["Wide310x150Logo", wide(310, 150, "Wide310x150Logo", false)],
  ["SplashScreen", wide(620, 300, "SplashScreen", true)],
  ["StoreLogo", (s, f) => shot(A(`StoreLogo.scale-${s}.png`), Math.round(50 * f), Math.round(50 * f), `<div style="width:100%;height:100%">${mark(Math.round(50 * f), "rounded")}</div>`, { transparent: true })],
];
for (const [, make] of makers) for (const [s, f] of scales) await make(s, f);
// the taskbar, the title bar and the Start list ask for exact sizes
for (const t of [16, 24, 32, 48, 256]) {
  for (const suffix of [`targetsize-${t}`, `targetsize-${t}_altform-unplated`]) {
    await shot(A(`Square44x44Logo.${suffix}.png`), t, t, `<div style="width:100%;height:100%">${mark(t, "rounded")}</div>`, { transparent: true });
  }
}

// ---- listing images
const L = (n) => path.join(OUT, "listing", n);
await shot(L("Logo_1x1_300.png"), 300, 300, mark(300, "rounded"), { transparent: true });
await shot(L("Logo_1x1_1080.png"), 1080, 1080, mark(1080, "rounded"), { transparent: true });
await shot(L("Poster_2x3_720x1080.png"), 720, 1080, `<div class="glow" style="width:100%;height:100%;position:relative">
  <div style="position:absolute;left:0;top:40px">${art(720, 648)}</div>
  <div style="position:absolute;left:60px;right:60px;bottom:96px"><div class="serif" style="font-size:118px">Vyom<em>dhvani</em></div><div class="mono" style="font-size:19px;margin-top:22px">SPATIAL AUDIO WORKSTATION</div></div>
  <div class="mono" style="position:absolute;left:60px;bottom:40px;font-size:14px;letter-spacing:.2em;color:#766E63">DEADSERPENT STUDIOS</div></div>`);
await shot(L("BoxArt_1x1_1080.png"), 1080, 1080, `<div class="glow" style="width:100%;height:100%;position:relative">
  <div style="position:absolute;left:127px;top:40px">${art(826, 745)}</div>
  <div style="position:absolute;left:0;right:0;bottom:78px;text-align:center"><div class="serif" style="font-size:132px">Vyom<em>dhvani</em></div><div class="mono" style="font-size:20px;margin-top:20px">SPATIAL AUDIO WORKSTATION</div></div></div>`);
await shot(L("Hero_16x9_1920x1080.png"), 1920, 1080, `<div class="glow" style="width:100%;height:100%;position:relative">
  <div style="position:absolute;right:10px;top:90px">${art(960, 865)}</div>
  <div style="position:absolute;left:130px;top:0;bottom:0;display:flex;flex-direction:column;justify-content:center"><div class="mono" style="font-size:20px;margin-bottom:40px">DEADSERPENT STUDIOS</div><div class="serif" style="font-size:158px">Vyom<em>dhvani</em></div><div class="mono" style="font-size:24px;margin-top:30px">SPATIAL AUDIO WORKSTATION</div></div></div>`);

// ---- screenshots of the interface
const page = await browser.newPage();
await page.setViewport({ width: 1920, height: 1080, deviceScaleFactor: 1 });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const click = (sel, re) => page.evaluate((sel, re) => [...document.querySelectorAll(sel)].find((x) => new RegExp(re, "i").test(x.textContent.replace(/\s+/g, " ").trim()))?.click(), sel, re);
const nav = (n) => page.evaluate((n) => [...document.querySelectorAll("nav button")].find((x) => x.textContent.replace(/\s/g, "").startsWith(n))?.click(), n);
await page.goto(BASE, { waitUntil: "networkidle0" });
await page.evaluate(() => { localStorage.clear(); });
await page.reload({ waitUntil: "networkidle0" });
await wait(800);
await click("button", "^open$"); await wait(3000);
const S = (n) => path.join(OUT, "screenshots", n);
await click("[role=radio]", "^graph$"); await wait(1500);
await page.screenshot({ path: S("Screenshot_1_Bench_and_graph.png") });
await nav("03"); await wait(1200);
await click("[role=radio]", "5\\.1 / 7\\.1 upmix"); await wait(2800);
await page.screenshot({ path: S("Screenshot_2_Spatial_lab.png") });
await nav("04"); await wait(1800);
await page.screenshot({ path: S("Screenshot_3_Equaliser.png") });
await nav("06"); await wait(2800);
await page.screenshot({ path: S("Screenshot_4_Mastering_lab.png") });
await browser.close();
console.log("store images written to", OUT);
