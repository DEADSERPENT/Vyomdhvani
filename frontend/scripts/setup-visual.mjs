// Screenshots the real Setup window (WebView2 on :9334) without installing: the welcome screen, then the progress screen
// driven by synthetic progress events through the window's own handlers.   node scripts/setup-visual.mjs <outDir>
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";

const OUT = process.argv[2] ?? "setup-shots";
fs.mkdirSync(OUT, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9334", defaultViewport: null });
let page;
for (let i = 0; i < 30 && !page; i++) { page = (await browser.pages()).find((p) => /index\.html|tauri\.localhost\/?$/.test(p.url()) || (p.url().includes("tauri.localhost") && !p.url().includes("splash"))); if (!page) await wait(500); }
console.log("pages:", (await browser.pages()).map((p) => p.url()));
const shot = (n) => page.screenshot({ path: path.join(OUT, n + ".png") });
await wait(1500);
await shot("setup-welcome");
const r = await page.evaluate(async () => {
  // progress() and onProgress() are top-level functions of the Setup UI; feed them what the installer emits.
  S.info = { ...(S.info ?? {}), payload_mb: 84 };
  progress("INSTALLING", "Installing Vyomdhvani", INSTALL_STEPS);
  S.t0 = performance.now() - 14000;
  onProgress({ percent: 37, stage: "resources", message: "Installing resources and documentation: licenses/third-party-notices.md" });
  onProgress({ percent: 37, stage: "resources", message: "Installing resources and documentation: NOTICE.md" });
  return { cur: document.querySelector("#cur").textContent, size: document.querySelector("#m-size").textContent, time: document.querySelector("#m-time").textContent, details: !!document.querySelector("[data-act=details], #log") };
});
console.log(JSON.stringify(r, null, 1));
await wait(600);
await shot("setup-progress");

await wait(600);
await shot("setup-progress-details");
await browser.disconnect();
