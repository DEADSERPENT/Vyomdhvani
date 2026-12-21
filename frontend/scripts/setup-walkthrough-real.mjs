// Walk through the real Setup window with pauses so it can be watched: Welcome, Customize, Install, Finish; then Manage, Verify, Uninstall.
//   node scripts/setup-walkthrough-real.mjs <setup.exe> <shots dir>
// Needs Vyomdhvani to be uninstalled first. Removal keeps saved data. Nothing is launched at the end of the install.
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";

const exe = path.resolve(process.argv[2]);
const out = path.resolve(process.argv[3]);
fs.mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let n = 0;
let child, browser, page;

async function open() {
  child = spawn(exe, [], { env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9334" }, stdio: "ignore" });
  page = null;
  for (let i = 0; i < 80 && !page; i++) {
    await wait(500);
    try {
      browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9334", defaultViewport: null });
      page = (await browser.pages()).find((p) => p.url().includes("tauri") && !p.url().includes("splash"));
    } catch { /* not up yet */ }
  }
  if (!page) throw new Error("the Setup window did not open");
  await wait(3500);
}
const shot = async (name) => { await page.screenshot({ path: path.join(out, `${String(++n).padStart(2, "0")}-${name}.png`) }); console.log("screen:", name); };
const show = async (name, ms = 4000) => { await shot(name); await wait(ms); };
const click = (sel) => page.evaluate((s) => { const e = document.querySelector(s); if (!e) throw new Error("missing " + s); e.click(); }, sel);
const until = async (sel, ms = 120000) => { const t = Date.now(); while (Date.now() - t < ms) { if (await page.evaluate((s) => !!document.querySelector(s), sel)) return; await wait(300); } throw new Error("timed out waiting for " + sel); };
const text = () => page.evaluate(() => document.body.innerText.replace(/\s+/g, " ").slice(0, 160));
const close = async () => { try { await browser.disconnect(); } catch { /* gone */ } try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ } await wait(1500); };

// ---- install
await open();
await until("[data-act=install]");
await show("welcome", 5000);
await click("[data-act=customize]"); await wait(900);
await show("customize", 5000);
await click("[data-act=customize]"); await wait(900);
await click("[data-act=install]");
await wait(1500);
for (let i = 0; i < 14; i++) { await show(`installing-${i + 1}`, 2600); if (await page.evaluate(() => !!document.querySelector("[data-act=finish]"))) break; }
await until("[data-act=finish]");
await wait(1200);
await show("installed", 6000);
console.log("   ", await text());
await click("[data-key=launch]");                  // do not launch the app when finishing
await wait(600);
await shot("installed-launch-off");
await click("[data-act=finish]");
await wait(2500);
await close();

// ---- manage, verify, uninstall
await open();
await until("[data-act=go]");
await show("manage", 5000);
await click("[data-act=choose][data-id=verify]"); await wait(800);
await show("manage-verify-chosen", 2500);
await click("[data-act=go]");
await wait(2500);
await show("manage-verified", 5000);
console.log("   ", await text());
await click("[data-act=choose][data-id=uninstall]"); await wait(800);
await click("[data-act=go]");
await until("[data-act=remove]");
await wait(1200);
await show("uninstall", 5000);
await click("[data-act=keepchoice][data-id=complete]"); await wait(700);
await click("[data-act=remove]"); await wait(1000);
await show("uninstall-confirm-dialog", 5000);
await click("[data-act=cancelmodal]"); await wait(800);
await click("[data-act=keepchoice][data-id=keep]"); await wait(700);
await show("uninstall-keep-data", 3000);
await click("[data-act=remove]");
await wait(1200);
for (let i = 0; i < 12; i++) { await show(`removing-${i + 1}`, 2400); if (await page.evaluate(() => /removed/i.test(document.body.innerText) && !!document.querySelector("[data-act=close],[data-act=finish]"))) break; }
await wait(2500);
await show("removed", 6000);
console.log("   ", await text());
await close();
console.log("walk-through done");
