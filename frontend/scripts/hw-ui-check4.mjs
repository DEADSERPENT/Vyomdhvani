import puppeteer from "puppeteer-core";
const browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null });
const page = (await browser.pages())[0];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const q = (fn, ...a) => page.evaluate(fn, ...a);
const state = () => q(() => (document.body.innerText.match(/ENGINE\s*\n?\s*(\w+)/i) ?? [])[1]);
const aria = (l) => q((l) => { const b = document.querySelector(`button[aria-label="${l}"]`); if (b && !b.disabled) { b.click(); return true; } return false; }, l);
const go = (re) => q((re) => [...document.querySelectorAll("nav button")].find((b) => new RegExp(re, "i").test(b.textContent))?.click(), re);
const press = (l) => q((l) => { const b = [...document.querySelectorAll("button")].find((x) => x.textContent.trim().toLowerCase().startsWith(l)); if (!b || b.disabled) return false; b.click(); return true; }, l);

async function playCheck(label) {
  await go("bench");
  await sleep(500);
  await aria("Play");
  await sleep(3000);
  console.log(label, "-> engine:", await state());
  await aria("Pause");
  await sleep(800);
  console.log(label, "-> after pause:", await state());
}

await aria("Pause");
await sleep(800);
console.log("start:", await state());
for (const [name, wait] of [["latency", 9000], ["polarity", 9000], ["exclusive mode", 5000]]) {
  await go("devices");
  await sleep(600);
  console.log(name, "pressed:", await press(name));
  await sleep(wait);
  await playCheck("after " + name);
}
await browser.disconnect();
