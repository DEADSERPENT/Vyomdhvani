// Quick look: one page of the browser preview, a screenshot and the console. BASE, W, H, PAGE (two-digit view number), OUT (png path).
import puppeteer from "puppeteer-core";

const BASE = process.env.BASE ?? "http://127.0.0.1:1421";
const W = Number(process.env.W ?? 1440), H = Number(process.env.H ?? 800);
const CHROME = process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";
const browser = await puppeteer.launch({ executablePath: CHROME, headless: true, args: ["--no-sandbox"] });
const page = await browser.newPage();
await page.setViewport({ width: W, height: H, deviceScaleFactor: 1 });
page.on("console", (m) => { if (m.type() === "error") console.log("console error:", m.text().slice(0, 200)); });
page.on("pageerror", (e) => console.log("page error:", String(e).slice(0, 300)));
await page.goto(BASE, { waitUntil: "domcontentloaded", timeout: 60000 });
await new Promise((r) => setTimeout(r, 2500));
await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /^\s*open\s*$/i.test(b.textContent))?.click());
await new Promise((r) => setTimeout(r, 1800));
if (process.env.PAGE) {
  await page.evaluate((n) => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith(n))?.click(), process.env.PAGE);
  await new Promise((r) => setTimeout(r, 1200));
}
if (process.env.CLICK) {
  await page.evaluate((t) => [...document.querySelectorAll("button")].find((b) => new RegExp(t, "i").test(b.textContent))?.click(), process.env.CLICK);
  await new Promise((r) => setTimeout(r, 2500));
}
await page.screenshot({ path: process.env.OUT ?? "shot.png" });
await browser.close();
