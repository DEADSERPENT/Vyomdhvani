// Responsive layout audit: every page at every common desktop and laptop viewport. Reports page-level horizontal
// overflow, controls pushed outside the window, text clipped by its box, elements overlapping the transport bar or
// each other's headers, and canvases collapsed to nothing. Saves screenshots when OUT is set.
//
//   BASE=http://127.0.0.1:1421 OUT=<dir> node scripts/layout-audit.mjs
import puppeteer from "puppeteer-core";
import { mkdirSync } from "node:fs";

const BASE = process.env.BASE ?? "http://127.0.0.1:1421";
const OUT = process.env.OUT;
const CHROME = process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";
if (OUT) mkdirSync(OUT, { recursive: true });

// CSS pixels, i.e. after Windows display scaling.
const ALL_VIEWPORTS = [
  [1024, 600, "small netbook / 1366x768 at 125% scale"],
  [1100, 620, "app minimum"],
  [1280, 680, "1080p laptop at 150% (usable area)"],
  [1280, 800, "MacBook Air / 1280x800"],
  [1366, 700, "1366x768 laptop (usable area)"],
  [1440, 900, "MacBook / 1440x900"],
  [1536, 800, "1080p laptop at 125% (usable area)"],
  [1600, 900, "16:9 1600x900"],
  [1920, 1000, "1080p monitor (usable area)"],
  [2560, 1300, "1440p monitor"],
  [3440, 1300, "ultrawide 3440x1440"],
  [3840, 2060, "4K at 100%"],
  [5120, 1300, "super ultrawide 5120x1440"],
  [1920, 1200, "16:10 1920x1200"],
];
const MATRIX = [[1100, 620], [1280, 680], [1366, 700], [1536, 800], [1600, 900], [1920, 1000], [2560, 1300], [3440, 1300], [3840, 2060], [5120, 1300]];
const VIEWPORTS = process.env.ALLVP ? ALL_VIEWPORTS : ALL_VIEWPORTS.filter(([w, h]) => MATRIX.some(([a, b]) => a === w && b === h));
const PAGES = ["01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11", "04obj"];
const NAMES = ["bench", "library", "studio", "spatial", "eq", "dsp", "mastering", "devices", "export", "guide", "settings", "spatial-objects"];

const browser = await puppeteer.launch({ executablePath: CHROME, headless: true, args: ["--no-sandbox"] });
const problems = [];
for (const [w, h, label] of VIEWPORTS) {
  const page = await browser.newPage();
  await page.setViewport({ width: w, height: h, deviceScaleFactor: 1 });
  await page.goto(BASE, { waitUntil: "domcontentloaded", timeout: 60000 });
  await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /^\s*open\s*$/i.test(b.textContent))?.click());
  await new Promise((r) => setTimeout(r, 1800));
  for (let i = 0; i < PAGES.length; i++) {
    await page.evaluate((n) => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith(n))?.click(), PAGES[i].slice(0, 2));
    await new Promise((r) => setTimeout(r, 650));
    if (NAMES[i] === "studio") {
      for (let k = 0; k < 4; k++) { await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /import/i.test(b.textContent))?.click()); await new Promise((r) => setTimeout(r, 300)); }
      await new Promise((r) => setTimeout(r, 900));
    }
    if (PAGES[i].endsWith("obj")) {
      await page.evaluate(() => [...document.querySelectorAll("button")].filter((b) => /^\s*3D\s*$/.test(b.textContent)).pop()?.click());
      await new Promise((r) => setTimeout(r, 900));
    } else if (i > 0 && PAGES[i - 1].endsWith("obj")) {
      // nothing: objects mode is last
    }
    const found = await page.evaluate(() => {
      const vw = window.innerWidth, vh = window.innerHeight;
      const out = [];
      const root = document.documentElement;
      if (root.scrollWidth > vw + 1) out.push(`page scrolls sideways by ${root.scrollWidth - vw}px`);
      if (root.scrollHeight > vh + 1) out.push(`page scrolls vertically by ${root.scrollHeight - vh}px`);
      const bar = document.querySelector("[data-transport]") ?? [...document.querySelectorAll("footer, div")].find((d) => d.querySelector('button[aria-label="Pause"], button[aria-label="Play"]') && d.getBoundingClientRect().bottom >= vh - 4);
      const barTop = bar ? bar.getBoundingClientRect().top : vh;
      const name = (e) => (e.getAttribute("aria-label") || e.textContent || e.tagName).replace(/\s+/g, " ").trim().slice(0, 36);
      const visible = (e) => {
        const r = e.getBoundingClientRect();
        const cs = getComputedStyle(e);
        return r.width > 0 && r.height > 0 && cs.visibility !== "hidden" && cs.display !== "none" && cs.opacity !== "0";
      };
      // is this element inside a scroll container that legitimately scrolls it?
      const scrolls = (e) => {
        for (let p = e.parentElement; p && p !== document.body; p = p.parentElement) {
          const cs = getComputedStyle(p);
          if (/(auto|scroll)/.test(cs.overflowY) && p.scrollHeight > p.clientHeight + 1) return true;
          if (/(auto|scroll)/.test(cs.overflowX) && p.scrollWidth > p.clientWidth + 1) return true;
        }
        return false;
      };
      for (const e of document.querySelectorAll("button, a, input, select, textarea, [role=slider], [role=tab]")) {
        if (!visible(e) || e.closest("[aria-hidden=true]") || e.closest("[hidden]")) continue;
        const r = e.getBoundingClientRect();
        if (r.right > vw + 1 || r.left < -1) out.push(`control off the side: "${name(e)}" (${Math.round(r.left)}..${Math.round(r.right)})`);
        else if (r.bottom > vh + 1 && !scrolls(e)) out.push(`control off the bottom: "${name(e)}" (to ${Math.round(r.bottom)} of ${vh})`);
        else if (r.bottom > barTop + 2 && r.top < barTop && !scrolls(e) && !bar?.contains(e)) out.push(`control under the transport bar: "${name(e)}"`);
        if (r.width < 22 && r.height < 22 && r.width > 2 && !/range/.test(e.type ?? "")) out.push(`tiny target: "${name(e)}" ${Math.round(r.width)}x${Math.round(r.height)}`);
      }
      // text clipped by its own box
      for (const e of document.querySelectorAll("h1,h2,h3,p,span,label,td,th,li,dt,dd,button,div")) {
        if (!e.children.length && e.textContent.trim() && visible(e)) {
          const cs = getComputedStyle(e);
          if (/(hidden|clip)/.test(cs.overflowX) && cs.textOverflow !== "ellipsis" && e.clientWidth > 4 && e.scrollWidth > e.clientWidth + 2) out.push(`text cut off: "${name(e)}" (${e.scrollWidth} > ${e.clientWidth})`);
        }
      }
      // wrapped numbers and short labels that should be on one line
      for (const e of document.querySelectorAll(".num")) {
        if (!visible(e)) continue;
        const lh = parseFloat(getComputedStyle(e).lineHeight) || 16;
        if (e.getBoundingClientRect().height > lh * 1.7 && e.textContent.trim().length < 14) out.push(`number wraps: "${name(e)}"`);
      }
      // header content taller than the header
      const head = document.querySelector("header");
      if (head) {
        const hr = head.getBoundingClientRect();
        for (const e of head.querySelectorAll("*")) {
          if (!visible(e) || e.children.length) continue;
          const r = e.getBoundingClientRect();
          if (r.top < hr.top - 1 || r.bottom > hr.bottom + 1) out.push(`header content clipped: "${name(e)}" (${Math.round(r.top)}..${Math.round(r.bottom)} in ${Math.round(hr.top)}..${Math.round(hr.bottom)})`);
        }
      }
      // two pieces of text drawn on top of each other
      const leaves = [...document.querySelectorAll("main *, header *, nav *")].filter((e) => !e.children.length && e.textContent.trim() && visible(e) && !e.closest("canvas, svg, [aria-hidden=true]"));
      for (const a of leaves) {
        const p = a.parentElement;
        if (!p) continue;
        for (const b of p.children) {
          if (b === a || !b.textContent.trim() || b.children.length || !visible(b) || a.compareDocumentPosition(b) & 2) continue;
          const x = a.getBoundingClientRect(), y = b.getBoundingClientRect();
          const w = Math.min(x.right, y.right) - Math.max(x.left, y.left), hgt = Math.min(x.bottom, y.bottom) - Math.max(x.top, y.top);
          if (w > 3 && hgt > 3 && getComputedStyle(a).position !== "absolute" && getComputedStyle(b).position !== "absolute") out.push(`text overlaps: "${name(a)}" and "${name(b)}"`);
        }
      }
      for (const c of document.querySelectorAll("canvas")) {
        if (!visible(c) || c.closest("[aria-hidden=true]")) continue;
        const r = c.getBoundingClientRect();
        if (r.width < 60 || r.height < 24) out.push(`canvas collapsed: ${c.getAttribute("aria-label") ?? "canvas"} ${Math.round(r.width)}x${Math.round(r.height)}`);
      }
      // scroll regions that are nearly empty windows into content
      const main = document.querySelector("main");
      if (main) {
        const r = main.getBoundingClientRect();
        if (r.height < 300) out.push(`workspace is only ${Math.round(r.height)}px tall`);
      }
      // a page should show everything it has: any region that scrolls is reported
      for (const e of document.querySelectorAll("main *")) {
        if (!visible(e) || e.closest("[aria-hidden=true]")) continue;
        const cs = getComputedStyle(e);
        const nm = (e.getAttribute("aria-label") || e.getAttribute("data-testid") || (typeof e.className === "string" ? e.className : "")).toString().split(" ").slice(0, 3).join(".");
        if (/(auto|scroll)/.test(cs.overflowY) && e.scrollHeight > e.clientHeight + 3) out.push(`scrolls down by ${e.scrollHeight - e.clientHeight}px: ${nm}`);
        if (/(auto|scroll)/.test(cs.overflowX) && e.scrollWidth > e.clientWidth + 3) out.push(`scrolls sideways by ${e.scrollWidth - e.clientWidth}px: ${nm}`);
      }
      // half shown: drawn partly outside the box that clips it
      const clipper = (e) => { for (let p = e.parentElement; p && p !== document.body; p = p.parentElement) { const c = getComputedStyle(p); if (/(hidden|clip)/.test(c.overflowX + c.overflowY)) return p; } return null; };
      for (const e of document.querySelectorAll("main button, main input, main select, main h2, main label, main canvas, header button, header input, nav button")) {
        if (!visible(e) || e.closest("[aria-hidden=true]")) continue;
        const p = clipper(e);
        if (!p || /(auto|scroll)/.test(getComputedStyle(p).overflowX + getComputedStyle(p).overflowY)) continue;
        let inScroller = false;
        for (let q = e.parentElement; q && q !== p; q = q.parentElement) { const c = getComputedStyle(q); if (/(auto|scroll)/.test(c.overflowX + c.overflowY) && (q.scrollHeight > q.clientHeight + 1 || q.scrollWidth > q.clientWidth + 1)) inScroller = true; }
        if (inScroller) continue;
        const r = e.getBoundingClientRect(), q = p.getBoundingClientRect();
        if (r.right > q.right + 2 || r.bottom > q.bottom + 2 || r.left < q.left - 2 || r.top < q.top - 2) out.push(`half shown: "${name(e)}" is cut by its panel`);
      }
      // controls drawn on top of one another
      for (const parent of document.querySelectorAll("main *, header, nav")) {
        const kids = [...parent.children].filter((k) => /^(BUTTON|INPUT|SELECT)$/.test(k.tagName) && visible(k));
        for (let a = 0; a < kids.length; a++) for (let b = a + 1; b < kids.length; b++) {
          const x = kids[a].getBoundingClientRect(), y = kids[b].getBoundingClientRect();
          const w = Math.min(x.right, y.right) - Math.max(x.left, y.left), hh = Math.min(x.bottom, y.bottom) - Math.max(x.top, y.top);
          if (w > 3 && hh > 3 && getComputedStyle(kids[a]).position !== "absolute" && getComputedStyle(kids[b]).position !== "absolute") out.push(`controls overlap: "${name(kids[a])}" and "${name(kids[b])}"`);
        }
      }
      return [...new Set(out)].slice(0, 40);
    });
    for (const f of found.filter((x) => !(NAMES[i] === "guide" && /^scrolls/.test(x)))) problems.push({ viewport: `${w}x${h}`, label, page: NAMES[i], issue: f });
    if (OUT && (process.env.ALL || (w === 1280 && h === 680) || (w === 1100) || (w === 1920 && h === 1000) || w === 3840)) {
      await page.screenshot({ path: `${OUT}/${w}x${h}_${NAMES[i]}.png` });
    }
  }
  await page.close();
}
await browser.close();

const byViewport = new Map();
for (const p of problems) {
  const k = `${p.viewport}  ${p.label}`;
  if (!byViewport.has(k)) byViewport.set(k, []);
  byViewport.get(k).push(p);
}
for (const [k, list] of byViewport) {
  console.log(`\n${k}: ${list.length} issue(s)`);
  for (const p of list.slice(0, 14)) console.log(`  [${p.page}] ${p.issue}`);
  if (list.length > 14) console.log(`  ... and ${list.length - 14} more`);
}
if (process.env.JSON) (await import("node:fs")).writeFileSync(process.env.JSON, JSON.stringify(problems, null, 1));
console.log(`\n${VIEWPORTS.length} viewports x ${PAGES.length} pages: ${problems.length} issue(s) in ${byViewport.size} viewport(s)`);
process.exit(problems.length ? 1 : 0);
