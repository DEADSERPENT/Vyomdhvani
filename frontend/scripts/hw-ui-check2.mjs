import puppeteer from "puppeteer-core";
const browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null });
const page = (await browser.pages())[0];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const panel = () => page.evaluate(() => {
  const h = [...document.querySelectorAll("h2")].find((x) => /hardware/i.test(x.textContent));
  return h.closest("section").innerText.split("\n").filter(Boolean).slice(8).join(" | ");
});
const click = (l) => page.evaluate((l) => { const b = [...document.querySelectorAll("button")].find((x) => x.textContent.trim().toLowerCase().startsWith(l)); if (!b || b.disabled) return false; b.click(); return true; }, l);

console.log("exclusive clicked:", await click("exclusive mode"));
await sleep(5000);
console.log(await panel());
console.log("resume start:", await click("start sleep"));
await sleep(3500);
console.log(await panel());
console.log("resume stop:", await click("stop watching"));
await sleep(1500);
console.log(await panel());
await browser.disconnect();
