// Debug: what does the transport show while the Studio plays in the real app? (app must be running with the debug port)
import puppeteer from "puppeteer-core";
const browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null });
const page = (await browser.pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash"));
console.log(await page.evaluate(() => ({ lcd: [...document.querySelectorAll(".lcdx .cell")].map((c) => c.textContent), play: !!document.querySelector('button[aria-label="Play"]'), pause: !!document.querySelector('button[aria-label="Pause"]'), disabled: document.querySelector('button[aria-label="Play"]')?.disabled })));
await browser.disconnect();
