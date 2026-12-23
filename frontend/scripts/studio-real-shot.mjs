// Screenshots the real Studio with every file of Test Audio/ on its own track, from the installed application.
//   launch: WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333 VYOM_NO_AUTOPLAY=1 VYOM_VOLUME=0.05 Vyomdhvani.exe
//   node scripts/studio-real-shot.mjs <out.png> [width height]
// The files go through the same host command the open dialog uses (the OS dialog is not driven).
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import puppeteer from "puppeteer-core";

const out = path.resolve(process.argv[2] ?? "studio-real.png");
const [W, H] = [Number(process.argv[3] ?? 1440), Number(process.argv[4] ?? 900)];
const dir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../Test Audio");
const files = fs.readdirSync(dir).filter((f) => /\.(mp3|m4a|flac|wav|ogg)$/i.test(f)).sort().map((f) => path.join(dir, f));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

const browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null });
const page = (await browser.pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash"));
const cdp = await page.createCDPSession();
const { windowId } = await cdp.send("Browser.getWindowForTarget");
await cdp.send("Browser.setWindowBounds", { windowId, bounds: { windowState: "normal", width: W, height: H } });
await wait(800);
const nav = (n) => page.evaluate((n) => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith(n))?.click(), n);

await nav("02"); await wait(800);
if (process.env.SKIP_IMPORT) { await wait(1500); await page.screenshot({ path: out }); console.log("->", out); await browser.disconnect(); process.exit(0); }
console.log("importing", files.length, "files");
const t0 = Date.now();
await page.evaluate((paths) => window.__TAURI_INTERNALS__.invoke("studio_import", { paths, at: null }), files);
console.log("imported in", Date.now() - t0, "ms");
await nav("08"); await wait(600); await nav("02"); await wait(2500);
await page.screenshot({ path: out });
console.log("tracks drawn:", await page.evaluate(() => document.querySelectorAll("canvas").length), "->", out);
await browser.disconnect();
