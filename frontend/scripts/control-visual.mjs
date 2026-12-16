// Visual regression of the audio controls. Captures the static controls (knob groups, switches, band selector, fader)
// from the running interface and compares them, pixel by pixel, with the baselines in scripts/baselines/.
// Live meters are not captured: their content is the signal, not the design.
//
//   npm run dev -- --port 1421                      (browser preview)
//   node scripts/control-visual.mjs [url]           compare, exit 1 on a difference
//   node scripts/control-visual.mjs [url] --update  write the baselines
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import puppeteer from "puppeteer-core";

const BASE = process.argv.find((a) => a.startsWith("http")) ?? process.env.BASE ?? "http://127.0.0.1:1421";
const UPDATE = process.argv.includes("--update");
const CHROME = process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";
const here = path.dirname(fileURLToPath(import.meta.url));
const DIR = path.join(here, "baselines");
const TOLERANCE = 0.002; // fraction of pixels allowed to differ
const CHANNEL_DELTA = 24; // per-channel difference that counts as a changed pixel

fs.mkdirSync(DIR, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const browser = await puppeteer.launch({ executablePath: CHROME, headless: true, args: ["--no-sandbox", "--font-render-hinting=none"] });
const page = await browser.newPage();
await page.setViewport({ width: 1600, height: 1000, deviceScaleFactor: 2 });
await page.goto(BASE, { waitUntil: "networkidle0" });
await page.evaluate(() => localStorage.clear());
await page.reload({ waitUntil: "networkidle0" });
await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /^\s*open\s*$/i.test(b.textContent))?.click());
await wait(1800);
const nav = (n) => page.evaluate((n) => [...document.querySelectorAll("nav button")].find((b) => b.textContent.replace(/\s/g, "").startsWith(n))?.click(), n);
if (process.env.INJECT_CSS) await page.addStyleTag({ content: process.env.INJECT_CSS }); // used to prove the check fails on a visual change
// no motion: the capture is of the design, not of a frame in a transition
await page.addStyleTag({ content: "*,*::before,*::after{animation:none!important;transition:none!important;caret-color:transparent!important}" });

const targets = [
  { name: "dsp-compressor-knobs", nav: "05", css: ".param-group", index: 0 },
  { name: "dsp-saturation-knobs", nav: "05", css: ".param-group", index: 2 },
  { name: "dsp-reverb-knobs", nav: "05", css: ".param-group", index: 7 },
  { name: "dsp-signal-chain-switches", nav: "05", css: "ol[aria-label='Effect order']", index: 0 },
  { name: "eq-band-selector", nav: "04", css: "[role=radiogroup][aria-label='EQ band']", index: 0 },
  { name: "eq-output-fader", nav: "04", css: ".fader", index: 0 },
  { name: "spatial-orbit-knobs", nav: "03", css: ".param-group", index: 0, before: async () => { await page.evaluate(() => [...document.querySelectorAll("[role=radio]")].find((x) => /HRTF orbit/i.test(x.textContent))?.click()); await wait(900); } },
];

const compare = (a, b) =>
  page.evaluate(async (a, b, delta) => {
    const load = (src) => new Promise((res, rej) => { const i = new Image(); i.onload = () => res(i); i.onerror = rej; i.src = src; });
    const [ia, ib] = await Promise.all([load(a), load(b)]);
    if (ia.width !== ib.width || ia.height !== ib.height) return { size: [ia.width, ia.height, ib.width, ib.height], diff: 1 };
    const px = (i) => { const c = document.createElement("canvas"); c.width = i.width; c.height = i.height; const g = c.getContext("2d"); g.drawImage(i, 0, 0); return g.getImageData(0, 0, i.width, i.height).data; };
    const [da, db] = [px(ia), px(ib)];
    let n = 0;
    for (let k = 0; k < da.length; k += 4) if (Math.abs(da[k] - db[k]) > delta || Math.abs(da[k + 1] - db[k + 1]) > delta || Math.abs(da[k + 2] - db[k + 2]) > delta) n++;
    return { diff: n / (da.length / 4) };
  }, a, b, CHANNEL_DELTA);

let failed = 0;
let current = "";
for (const t of targets) {
  if (t.nav !== current) { await nav(t.nav); await wait(1100); current = t.nav; }
  await t.before?.();
  const handle = (await page.$$(t.css))[t.index];
  if (!handle) { console.log(`MISSING   ${t.name}  (${t.css} #${t.index})`); failed++; continue; }
  await handle.scrollIntoView();
  await wait(250);
  const buf = await handle.screenshot({ type: "png" });
  const file = path.join(DIR, `${t.name}.png`);
  if (UPDATE || !fs.existsSync(file)) { fs.writeFileSync(file, buf); console.log(`WROTE     ${t.name}`); continue; }
  const r = await compare("data:image/png;base64," + fs.readFileSync(file).toString("base64"), "data:image/png;base64," + buf.toString("base64"));
  const ok = r.diff <= TOLERANCE;
  if (!ok) { fs.writeFileSync(path.join(DIR, `${t.name}.actual.png`), buf); failed++; }
  console.log(`${ok ? "OK       " : "DIFFERS  "} ${t.name}  ${(r.diff * 100).toFixed(3)} % of pixels${r.size ? ` (size ${r.size.join("x")})` : ""}`);
}
await browser.close();
console.log(failed ? `\n${failed} control image(s) differ from the baseline` : "\nAll control images match their baselines");
process.exit(failed ? 1 : 0);
