// Real-app check that reverb/delay tails ring out after Pause. Launch pinned to a quiet output (VYOM_DEVICE=Realtek,
// VYOM_NO_AUTOPLAY=1) with --remote-debugging-port=9333, then: node scripts/pause-tail.mjs
import puppeteer from "puppeteer-core";
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null });
const page = (await browser.pages()).find((p) => p.url().includes("tauri.localhost"));
const nav = (n) => page.evaluate((n) => [...document.querySelectorAll("nav button")].find((b) => b.textContent.replace(/\s/g, "").startsWith(n))?.click(), n);
const clickText = (t) => page.evaluate((t) => [...document.querySelectorAll("button")].find((b) => b.textContent.trim().toLowerCase().startsWith(t))?.click(), t);
const transport = (label) => page.evaluate((l) => document.querySelector(`button[aria-label='${l}']`)?.click(), label);
const outPeak = () => page.evaluate(() => {
  const el = [...document.querySelectorAll("*")].find((e) => e.children.length === 0 && /^output peak$/i.test(e.textContent.trim()));
  const box = el?.parentElement?.textContent ?? "";
  const m = box.replace("−", "-").match(/(-?\d+(?:\.\d+)?|-∞|-∞)\s*dBFS/);
  return m ? (m[1].includes("∞") ? -120 : parseFloat(m[1])) : null;
});

const SYS = "[title*='Windows volume'] [role=slider]";
const sysNow = () => page.evaluate((q) => Number(document.querySelector(q)?.getAttribute("aria-valuenow")), SYS);
const setSys = async (target) => { await page.focus(SYS); for (let i = 0; i < 120; i++) { const v = await sysNow(); if (Math.abs(v - target) < 0.006) return; await page.keyboard.press(v < target ? "ArrowUp" : "ArrowDown"); await wait(25); } };
const originalVol = await sysNow();
console.log("pinned output volume was", originalVol, "-> setting 0.06 for the test");
await setSys(0.06);

async function run(name, setup) {
  await transport("Stop"); await wait(500);
  await nav("05"); await wait(400);
  await clickText("all effects off"); await wait(300);
  await setup(); await wait(500);
  await nav("04"); await wait(500);
  await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => b.textContent.trim().toLowerCase() === "flat")?.click());
  await transport("Play"); await wait(3500);
  const playing = await outPeak();
  await transport("Pause");
  const t0 = Date.now(), samples = [];
  while (Date.now() - t0 < 6000) { samples.push([Date.now() - t0, await outPeak()]); await wait(150); }
  await transport("Stop"); await wait(300);
  const at = (ms) => samples.find(([t]) => t >= ms)?.[1];
  const after = { "0.3s": at(300), "1s": at(1000), "2s": at(2000), "4s": at(4000), "6s": at(5800) };
  console.log(name.padEnd(24), "while playing:", playing, "dBFS | after pause:", JSON.stringify(after));
  return { playing, after };
}

const dry = await run("no effects", async () => {});
const verb = await run("Cathedral venue (reverb)", async () => { await clickText("cathedral"); });
const delay = await run("Delay on", async () => { await page.evaluate(() => document.querySelector("button[role=switch][aria-label^='Delay']")?.click()); });
const ok = (r) => r.after["0.3s"] > -90 && r.after["0.3s"] > r.after["6s"];
console.log("dry rings out:", ok(dry), "| reverb rings out:", ok(verb), "| delay rings out:", ok(delay));
await setSys(originalVol);
console.log("pinned output volume restored to", await sysNow());
await browser.disconnect();
