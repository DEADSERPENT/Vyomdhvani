import puppeteer from "puppeteer-core";
const browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null });
const page = (await browser.pages())[0];
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const q = (fn, ...a) => page.evaluate(fn, ...a);
const engine = () => q(() => document.querySelector("banner, header")?.innerText.replace(/\n/g, " ").slice(0, 160));
await q(() => document.querySelector('button[aria-label="Play"]')?.click());
await sleep(3500);
console.log("while playing:", await engine());
console.log(await q(() => {
  const h = [...document.querySelectorAll("h2")].find((x) => /hardware/i.test(x.textContent));
  const s = h.closest("section");
  const btn = [...s.querySelectorAll("button")].filter((b) => /latency|polarity|sweep|track|exclusive/i.test(b.textContent));
  return { note: s.querySelector("[role=status]")?.innerText, buttonsDisabled: btn.map((b) => b.textContent.trim().split("\n")[0] + ":" + b.disabled) };
}));
await q(() => (document.querySelector('button[aria-label="Pause"]') ?? document.querySelector('button[aria-label="Play"]'))?.click());
await sleep(1500);
console.log("after pause:", await engine());
await browser.disconnect();
