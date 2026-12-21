// Leaves the running real app clean: discards a recovery prompt left by an earlier test run, then closes the window normally.
import puppeteer from "puppeteer-core";

const browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null });
const [page] = await browser.pages();
const clicked = await page.evaluate(() => {
  const b = [...document.querySelectorAll("button")].find((x) => /^\s*discard\s*$/i.test(x.textContent));
  b?.click();
  return !!b;
});
console.log("discard clicked:", clicked);
await new Promise((r) => setTimeout(r, 1000));
await page.evaluate(() => window.__TAURI_INTERNALS__.invoke("plugin:window|close", { label: "main" })).catch(() => {});
await browser.disconnect();
