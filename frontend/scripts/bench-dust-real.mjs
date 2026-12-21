// The Bench's star dust in the real application: how fast it draws and what it costs. The Bench is idle (no track), nothing is played.
//   node scripts/bench-dust-real.mjs <exe> <screenshot.png>
import { spawn, execFileSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";
import puppeteer from "puppeteer-core";

const exe = path.resolve(process.argv[2]);
const shot = path.resolve(process.argv[3] ?? "bench-dust-real.png");
const here = path.dirname(fileURLToPath(import.meta.url));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const child = spawn(exe, [], { env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9333", VYOM_NO_AUTOPLAY: "1", VYOM_VOLUME: "0.05" }, stdio: "ignore" });
let browser, page;
for (let i = 0; i < 80 && !page; i++) { await wait(500); try { browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null }); page = (await browser.pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash")); } catch { /* not up yet */ } }
if (!page) throw new Error("the application did not start");
await wait(3000);
const cdp = await page.createCDPSession();
const { windowId } = await cdp.send("Browser.getWindowForTarget");
await cdp.send("Browser.setWindowBounds", { windowId, bounds: { windowState: "normal", width: 1440, height: 900 } });
await wait(1500);
await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("01"))?.click());
await wait(Number(process.env.WAIT ?? 2500));
const has = await page.evaluate(() => !!document.querySelector("main canvas"));
await page.screenshot({ path: shot });
// frame times seen by the page over six seconds, while the process tree's CPU is sampled from outside
const cpu = new Promise((res) => {
  const p = spawn("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", path.join(here, "_cpu.ps1"), String(child.pid), "6"], { stdio: ["ignore", "pipe", "ignore"] });
  let out = ""; p.stdout.on("data", (d) => (out += d)); p.on("close", () => res(out.trim()));
});
const frames = await page.evaluate(() => new Promise((res) => {
  const t = []; let last = performance.now(); const end = last + 6000;
  const f = (now) => { t.push(now - last); last = now; if (now < end) requestAnimationFrame(f); else res(t); };
  requestAnimationFrame(f);
}));
const sorted = [...frames].sort((a, b) => a - b);
const avg = frames.reduce((a, b) => a + b, 0) / frames.length;
console.log(`canvas on the empty Bench: ${has}`);
console.log(`frames: ${frames.length} in 6 s (${(frames.length / 6).toFixed(1)} per second); average ${avg.toFixed(1)} ms, 95th percentile ${sorted[Math.floor(sorted.length * 0.95)].toFixed(1)} ms, slowest ${sorted.at(-1).toFixed(1)} ms`);
console.log(`cpu: ${await cpu}`);
await browser.disconnect();
try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
