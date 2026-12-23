// Probe: on one view at one size, list the scrolling containers and the widest/tallest children that cause it. BASE, W, H, PAGE.
import puppeteer from "puppeteer-core";

const BASE = process.env.BASE ?? "http://127.0.0.1:1421";
const W = Number(process.env.W ?? 1280), H = Number(process.env.H ?? 680);
const CHROME = process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";
const browser = await puppeteer.launch({ executablePath: CHROME, headless: true, args: ["--no-sandbox"] });
const page = await browser.newPage();
await page.setViewport({ width: W, height: H, deviceScaleFactor: 1 });
await page.goto(BASE, { waitUntil: "domcontentloaded", timeout: 60000 });
await new Promise((r) => setTimeout(r, 2500));
await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /^\s*open\s*$/i.test(b.textContent))?.click());
await new Promise((r) => setTimeout(r, 1800));
await page.evaluate((n) => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith(n))?.click(), process.env.PAGE ?? "08");
await new Promise((r) => setTimeout(r, 1200));
if (process.env.OBJ) { await page.evaluate(() => [...document.querySelectorAll("button")].filter((b) => /^\s*3D\s*$/.test(b.textContent)).pop()?.click()); await new Promise((r) => setTimeout(r, 1500)); }
const out = await page.evaluate(() => {
  const res = [];
  const label = (e) => `${e.tagName.toLowerCase()}.${String(e.className).split(/\s+/).slice(0, 4).join(".")}${e.getAttribute("aria-label") ? `[${e.getAttribute("aria-label")}]` : ""} "${(e.textContent || "").trim().slice(0, 30)}"`;
  for (const e of document.querySelectorAll("main *")) {
    const dx = e.scrollWidth - e.clientWidth, dy = e.scrollHeight - e.clientHeight;
    if ((dx > 2 || dy > 2) && e.clientWidth > 40) {
      const kb = [...e.children].map((c) => `${c.className.toString().slice(0,30)}:${Math.round(c.getBoundingClientRect().height)}`).join(" | "); res.push("  kids "+kb);
      const kids = [...e.children].map((c) => ({ c, r: c.getBoundingClientRect() })).sort((a, b) => (b.r.right - a.r.right));
      const er = e.getBoundingClientRect();
      res.push(`${label(e)} dx=${dx} dy=${dy} box=${Math.round(er.width)}x${Math.round(er.height)} widest-child=${kids[0] ? label(kids[0].c) + " right=" + Math.round(kids[0].r.right - er.left) : "-"}`);
    }
  }
  return res.slice(0, 20);
});
console.log(out.join("\n"));
await browser.close();
