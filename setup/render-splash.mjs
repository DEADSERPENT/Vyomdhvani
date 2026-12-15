// Renders the two splash screens to PNG (2x) for review: node setup/render-splash.mjs <out-dir>
// Uses the same HTML the apps show, served from disk through headless Chrome.
import path from "node:path";
import fs from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";
import { createRequire } from "node:module";

const here = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(path.join(here, "../frontend/package.json"));
const puppeteer = require("puppeteer-core");
const out = path.resolve(process.argv[2] ?? "splash-out");
fs.mkdirSync(out, { recursive: true });
const CHROME = process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";

const browser = await puppeteer.launch({ executablePath: CHROME, headless: true, args: ["--no-sandbox", "--allow-file-access-from-files"] });
for (const [name, file] of [["setup-splash", "setup/ui/splash.html"], ["workstation-splash", "frontend/public/splash.html"]]) {
  const page = await browser.newPage();
  await page.setViewport({ width: 800, height: 440, deviceScaleFactor: 2 });
  await page.goto(pathToFileURL(path.resolve(here, "..", file)).href, { waitUntil: "load" });
  await page.evaluate(() => document.fonts.ready);
  await new Promise((r) => setTimeout(r, 400));
  await page.screenshot({ path: path.join(out, `${name}.png`) });
  await page.close();
}
await browser.close();
console.log("rendered into", out);
