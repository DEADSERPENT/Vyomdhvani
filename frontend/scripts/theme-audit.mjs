// Theme audit: every page, every element. Anything whose colour, font, corner radius or shadow is not part of the
// software's theme is reported. The palette, fonts and shape rules are read from the stylesheet's own tokens, so the
// audit follows the theme rather than a copy of it.
//
//   BASE=http://127.0.0.1:1421 node scripts/theme-audit.mjs
import puppeteer from "puppeteer-core";

const BASE = process.env.BASE ?? "http://127.0.0.1:1421";
const CHROME = process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";
const PAGES = ["01", "02", "03", "04", "05", "06", "07", "08", "09", "10", "11", "04obj"];
const NAMES = ["bench", "library", "spatial", "eq", "dsp", "mastering", "devices", "export", "guide", "settings", "spatial-objects"];

const browser = await puppeteer.launch({ executablePath: CHROME, headless: true, args: ["--no-sandbox"] });
const page = await browser.newPage();
await page.setViewport({ width: 1440, height: 900, deviceScaleFactor: 1 });
await page.goto(BASE, { waitUntil: "networkidle0" });
await page.evaluate(() => localStorage.clear());
await page.reload({ waitUntil: "networkidle0" });
await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /^\s*open\s*$/i.test(b.textContent))?.click());
await new Promise((r) => setTimeout(r, 1800));

const theme = await page.evaluate(() => {
  const cs = getComputedStyle(document.documentElement);
  const colors = {};
  for (const n of ["well", "ink", "bg", "panel", "panel-2", "panel-3", "rule", "rule-2", "rule-strong", "bone", "bone-dim", "mute", "faint", "signal", "signal-dim", "signal-deep", "signal-tint", "signal-edge", "amber", "amber-dim", "amber-tint", "oxide", "oxide-dim", "oxide-tint", "field-edge", "on-signal", "on-bone"]) colors[n] = cs.getPropertyValue(`--color-${n}`).trim();
  const fonts = ["display", "sans", "mono"].map((n) => cs.getPropertyValue(`--font-${n}`).trim()).filter(Boolean);
  return { colors, fonts };
});
const hex = (h) => { const v = h.replace("#", ""); return [0, 2, 4].map((i) => parseInt(v.slice(i, i + 2), 16)); };
const PALETTE = Object.entries(theme.colors).map(([name, h]) => ({ name, rgb: hex(h) }));
console.log("theme palette:", PALETTE.map((p) => `${p.name} ${theme.colors[p.name]}`).join(", "));
console.log("theme fonts:", theme.fonts.join(" | "));

const found = new Map(); // key -> {count, pages, sample}
const note = (kind, key, pageName, sample) => {
  const k = `${kind}|${key}`;
  const e = found.get(k) ?? { kind, key, count: 0, pages: new Set(), sample };
  e.count++;
  e.pages.add(pageName);
  found.set(k, e);
};

for (let i = 0; i < PAGES.length; i++) {
  await page.evaluate((n) => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith(n))?.click(), PAGES[i].slice(0, 2));
  await new Promise((r) => setTimeout(r, 700));
  if (PAGES[i].endsWith("obj")) {
    await page.evaluate(() => [...document.querySelectorAll("button")].filter((b) => /^\s*3D\s*$/.test(b.textContent)).pop()?.click());
    await new Promise((r) => setTimeout(r, 1500));
  }
  const rows = await page.evaluate(() => {
    const out = [];
    const sel = (e) => { const c = e.getAttribute("class"); return `${e.tagName.toLowerCase()}${c ? "." + c.trim().split(/\s+/).slice(0, 3).join(".") : ""}${e.closest("svg") && e.tagName.toLowerCase() !== "svg" ? ` in svg[${(e.closest("svg").getAttribute("aria-label") || e.closest("svg").getAttribute("class") || "").slice(0, 30)}]` : ""}`; };
    for (const e of document.querySelectorAll("body *")) {
      const r = e.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) continue;
      const cs = getComputedStyle(e);
      if (cs.visibility === "hidden" || cs.display === "none") continue;
      const isSvg = e instanceof SVGElement;
      const hasText = [...e.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim());
      const item = { sel: sel(e), text: (e.textContent || "").trim().slice(0, 24) };
      if (hasText || e.tagName === "INPUT" || e.tagName === "SELECT") { item.color = cs.color; item.font = cs.fontFamily; }
      if (cs.backgroundColor !== "rgba(0, 0, 0, 0)") item.bg = cs.backgroundColor;
      for (const side of ["Top", "Right", "Bottom", "Left"]) {
        if (parseFloat(cs[`border${side}Width`]) > 0 && cs[`border${side}Style`] !== "none") { item.border = cs[`border${side}Color`]; break; }
      }
      if (isSvg) {
        if (cs.fill && cs.fill !== "none" && !cs.fill.startsWith("url")) item.fill = cs.fill;
        if (cs.stroke && cs.stroke !== "none" && !cs.stroke.startsWith("url")) item.stroke = cs.stroke;
      }
      if (!isSvg) {
        const rad = ["TopLeft", "TopRight", "BottomLeft", "BottomRight"].map((c) => parseFloat(cs[`border${c}Radius`]));
        const maxRad = Math.max(...rad);
        if (maxRad > 3 && !(maxRad >= Math.min(r.width, r.height) / 2 && Math.max(r.width, r.height) <= 64)) item.radius = `${maxRad}px`;
      }
      if (cs.boxShadow !== "none") item.shadow = cs.boxShadow;
      if (cs.outlineStyle !== "none" && parseFloat(cs.outlineWidth) > 0) item.outline = cs.outlineColor;
      out.push(item);
    }
    return out;
  });
  const name = NAMES[i];
  for (const r of rows) {
    for (const prop of ["color", "bg", "border", "fill", "stroke", "outline"]) {
      if (!r[prop]) continue;
      if ((prop === "fill" || prop === "stroke") && /^(svg|g)(\.|$| )/.test(r.sel)) continue;
      if (prop === "fill" && /^line(\.|$| )/.test(r.sel)) continue; // a line has no area to fill // an svg root or group carries the default fill but paints nothing
      r[prop] = r[prop].replace(/oklab\(([-\d.e]+) ([-\d.e]+) ([-\d.e]+)(?: \/ ([\d.]+))?\)/, (_, L, A, B, al) => {
        const [l, a2, b2] = [+L, +A, +B];
        const l_ = (l + 0.3963377774 * a2 + 0.2158037573 * b2) ** 3, m_ = (l - 0.1055613458 * a2 - 0.0638541728 * b2) ** 3, s_ = (l - 0.0894841775 * a2 - 1.291485548 * b2) ** 3;
        const lin = [4.0767416621 * l_ - 3.3077115913 * m_ + 0.2309699292 * s_, -1.2684380046 * l_ + 2.6097574011 * m_ - 0.3413193965 * s_, -0.0041960863 * l_ - 0.7034186147 * m_ + 1.707614701 * s_];
        const g = lin.map((c) => Math.round(255 * (c <= 0.0031308 ? 12.92 * c : 1.055 * Math.max(c, 0) ** (1 / 2.4) - 0.055)));
        return `rgba(${g.map((c) => Math.min(255, Math.max(0, c))).join(", ")}, ${al ?? 1})`;
      });
      const m = r[prop].match(/rgba?\(([\d.]+)[, ]+([\d.]+)[, ]+([\d.]+)(?:[,/ ]+([\d.]+))?\)/);
      if (!m) { note("colour-format", `${prop} ${r[prop]}`, name, r.sel); continue; }
      const rgb = [+m[1], +m[2], +m[3]];
      const alpha = m[4] === undefined ? 1 : +m[4];
      if (alpha < 0.02) continue;
      const near = PALETTE.some((p) => p.rgb.every((c, k) => Math.abs(c - rgb[k]) <= 3));
      // black and white are allowed only as faint shading over the theme (shadows, sheens), never as a solid colour
      const shading = (rgb.every((c) => c <= 3) || rgb.every((c) => c >= 252)) && alpha < 0.3;
      // a theme colour blended into the background by Tailwind opacity is a mix of palette colours: allow a blend of two palette colours
      const blend = PALETTE.some((a) => PALETTE.some((b) => [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9].some((t) => a.rgb.every((c, k) => Math.abs(c * t + b.rgb[k] * (1 - t) - rgb[k]) <= 3))));
      if (!near && !shading && !blend) note("off-palette colour", `${prop} rgb(${rgb.join(",")})${alpha < 1 ? ` a${alpha}` : ""}`, name, `${r.sel} "${r.text}"`);
    }
    if (r.font && !theme.fonts.some((f) => f.split(",")[0].replace(/["']/g, "").trim() && r.font.includes(f.split(",")[0].replace(/["']/g, "").trim()))) note("font", r.font.slice(0, 70), name, `${r.sel} "${r.text}"`);
    if (r.radius) note("rounded corner", r.radius, name, `${r.sel} "${r.text}"`);
    if (r.shadow && !/^rgba?\(0, 0, 0/.test(r.shadow) && !/inset/.test(r.shadow)) note("shadow", r.shadow.slice(0, 60), name, `${r.sel}`);
  }
  // pixels the page paints on canvases: sample for hues that are not the theme's
  const canvases = await page.evaluate(() => [...document.querySelectorAll("canvas")].filter((c) => c.width > 0 && c.getBoundingClientRect().width > 0).map((c) => ({ label: c.getAttribute("aria-label") ?? "canvas", webgl: !!(c.getContext && !c.getContext("2d")) })));
  for (const c of canvases) {
    if (c.webgl) continue;
    const off = await page.evaluate((label) => {
      const cv = [...document.querySelectorAll("canvas")].find((x) => (x.getAttribute("aria-label") ?? "canvas") === label);
      if (!cv) return []; // the canvas went away with a page change between the two steps
      const ctx = cv.getContext("2d");
      const d = ctx.getImageData(0, 0, cv.width, cv.height).data;
      const bad = new Map();
      for (let p = 0; p < d.length; p += 4 * 7) {
        if (d[p + 3] < 40) continue;
        const [r, g, b] = [d[p], d[p + 1], d[p + 2]];
        // hue of the pixel: the theme is warm greys, orange and teal. Blue, purple, green and pink are not part of it.
        const mx = Math.max(r, g, b), mn = Math.min(r, g, b);
        if (mx - mn < 40) continue; // grey, or a pale tint of bone
        const h = mx === r ? (((g - b) / (mx - mn)) * 60 + 360) % 360 : mx === g ? ((b - r) / (mx - mn)) * 60 + 120 : ((r - g) / (mx - mn)) * 60 + 240;
        const ok = (h >= 0 && h <= 50) || (h >= 150 && h <= 185) || h >= 350; // orange / amber / bone, teal (anti-aliased teal over warm graphite reads a little greener)
        if (!ok) { const k = `h${Math.round(h / 10) * 10}`; bad.set(k, (bad.get(k) ?? 0) + 1); }
      }
      return [...bad.entries()];
    }, c.label);
    for (const [hue, n] of off) if (n > 12) note("canvas hue", `${c.label} ${hue}`, name, `${n} sampled pixels`); // a few edge pixels are anti-aliasing
  }
}
await browser.close();

const list = [...found.values()].sort((a, b) => a.kind.localeCompare(b.kind) || b.count - a.count);
if (!list.length) console.log("\nNo off-theme colour, font, corner radius or shadow found on 11 pages.");
for (const e of list) console.log(`\n[${e.kind}] ${e.key}  x${e.count}  on ${[...e.pages].join(", ")}\n   e.g. ${e.sample}`);
console.log(`\n${list.length} kind(s) of off-theme styling`);
process.exit(list.length ? 1 : 0);
