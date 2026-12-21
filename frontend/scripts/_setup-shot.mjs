// Screenshots of the real Setup window (installed state -> Manage). node scripts/_setup-shot.mjs <exe> <outdir>
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";

const exe = path.resolve(process.argv[2]);
const out = path.resolve(process.argv[3]);
fs.mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const child = spawn(exe, [], { env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9334" }, stdio: "ignore" });
let browser, page;
for (let i = 0; i < 60 && !page; i++) {
  await wait(500);
  try {
    browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9334", defaultViewport: null });
    page = (await browser.pages()).find((p) => !p.url().includes("splash") && p.url().includes("tauri"));
  } catch { /* not up */ }
}
if (!page) { console.log("no main window"); try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"]); } catch {} process.exit(2); }
await wait(3500);
const size = await page.evaluate(() => [innerWidth, innerHeight]);
console.log("window", size.join("x"));
await page.screenshot({ path: path.join(out, "setup-1.png") });
const clipped = await page.evaluate(() => [...document.querySelectorAll("body *")].filter((e) => e.scrollWidth > e.clientWidth + 1 && getComputedStyle(e).overflow !== "visible" && e.clientWidth > 0).map((e) => e.className || e.tagName).slice(0, 8));
console.log("clipped", JSON.stringify(clipped));
console.log("text has old notes:", await page.evaluate(() => /administrator|your account only/i.test(document.body.innerText)));
try { await browser.disconnect(); } catch {}
try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch {}
