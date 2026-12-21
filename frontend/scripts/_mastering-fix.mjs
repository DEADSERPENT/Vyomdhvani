// Browser-preview check of the Mastering fix: choose a target the programme misses, press the fix, see it applied. OUT for a screenshot.
import puppeteer from "puppeteer-core";

const BASE = process.env.BASE ?? "http://127.0.0.1:1421";
const CHROME = process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const browser = await puppeteer.launch({ executablePath: CHROME, headless: true, args: ["--no-sandbox"] });
const page = await browser.newPage();
await page.setViewport({ width: 1600, height: 900, deviceScaleFactor: 1 });
await page.goto(BASE, { waitUntil: "domcontentloaded", timeout: 60000 });
await wait(2500);
await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /^\s*open\s*$/i.test(b.textContent))?.click());
await wait(1800);
await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("07"))?.click());
await wait(2500);
await page.select("#target", "apple");
await wait(500);
const before = await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /^\s*Set gain to/.test(b.textContent))?.textContent ?? null);
console.log("fix offered:", before);
await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /^\s*Set gain to/.test(b.textContent))?.click());
await wait(600);
const after = await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /Applied/.test(b.textContent))?.textContent ?? null);
console.log("after:", after);
await page.screenshot({ path: process.env.OUT ?? "mastering-fix.png" });
await browser.close();
process.exit(before && after ? 0 : 1);
