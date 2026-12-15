// Drives the INSTALLED app's Devices page against real hardware.
// Start the app first:  set WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333
//   VYOM_NO_AUTOPLAY=1 VYOM_DEVICE=Realtek Vyomdhvani.exe
// then:  node scripts/hw-ui-check.mjs "<audio file>"
import puppeteer from "puppeteer-core";

const file = process.argv[2];
const browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null });
const page = (await browser.pages()).find((p) => !p.url().startsWith("devtools")) ?? (await browser.pages())[0];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const out = [];
const log = (s) => { out.push(s); console.log(s); };

await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => /devices/i.test(b.textContent))?.click());
await sleep(1200);

// Probe table
const probe = await page.evaluate(() => [...document.querySelectorAll("table.tbl")][0]?.innerText ?? "no table");
log("--- probe table ---\n" + probe);

if (file) {
  await page.evaluate((p) => window.__TAURI_INTERNALS__.invoke("load_track", { path: p }), file);
  await sleep(2500);
}

async function press(label) {
  const ok = await page.evaluate((l) => {
    const b = [...document.querySelectorAll("button")].find((x) => x.textContent.trim().toLowerCase().startsWith(l.toLowerCase()));
    if (!b) return "missing";
    if (b.disabled) return "disabled";
    b.click();
    return "clicked";
  }, label);
  return ok;
}

async function runTest(label, waitMs) {
  const r = await press(label);
  if (r !== "clicked") { log(`--- ${label}: ${r} ---`); return; }
  await sleep(waitMs);
  const text = await page.evaluate(() => {
    const h = [...document.querySelectorAll("h2")].find((x) => /hardware/i.test(x.textContent));
    const panel = h?.closest("section");
    return panel?.querySelector("[aria-live]")?.innerText ?? panel?.querySelector("[role=alert]")?.innerText ?? "(no result element)";
  });
  log(`--- ${label} ---\n${text}`);
}

await runTest("Latency", 9000);
await runTest("Polarity and routing", 9000);
await runTest("Sweep and impulse", 12000);
await runTest("Your track", 14000);
await runTest("Exclusive mode", 5000);

await page.screenshot({ path: process.env.TEMP + "\\hw-ui.png", fullPage: false });
await browser.disconnect();
