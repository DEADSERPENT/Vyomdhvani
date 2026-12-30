// Takes, comping and regions in the interface, with the simulated host: the keys, the Takes view, and nothing cut off.
//   BASE=http://127.0.0.1:1421 SIZE=1920x1080 OUT=<dir> node scripts/takes-check.mjs
import puppeteer from "puppeteer-core";

const BASE = process.env.BASE ?? "http://127.0.0.1:1421";
const at = process.env.SIZE ?? "1920x1080";
const [w, h] = at.split("x").map(Number);
const browser = await puppeteer.launch({ executablePath: process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe", headless: true, args: ["--no-sandbox"] });
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${at}: ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const page = await browser.newPage();
const errors = [];
page.on("pageerror", (e) => errors.push(String(e)));
await page.setViewport({ width: w, height: h });
const shot = async (n) => { if (process.env.OUT) await page.screenshot({ path: `${process.env.OUT}/takes-${w}-${n}.png` }); };
const click = (label) => page.evaluate((l) => {
  const b = [...document.querySelectorAll("main button")].find((x) => x.getAttribute("aria-label") === l || x.textContent.trim() === l);
  b?.click();
  return !!b;
}, label);
const OTHER = 'canvas[aria-label$="drag across the part to use"]';

try {
  await page.goto(BASE, { waitUntil: "networkidle0" });
  await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click());
  await wait(700);
  await page.evaluate(() => [...document.querySelectorAll("main button")].find((b) => /import/i.test(b.textContent))?.click());
  await wait(1200);
  const arm = await page.evaluate(() => { const b = document.querySelector('button[aria-label^="Arm "]'); b?.click(); return b?.getAttribute("aria-label"); });
  check("a track is armed", !!arm, arm);
  await page.select('select[aria-label="Record mode"]', "takes");
  await wait(400);
  // a short range, drawn with Shift along the bars
  const r = await (await page.$('canvas[aria-label^="Ruler"]')).boundingBox();
  await page.keyboard.down("Shift");
  await page.mouse.move(r.x + 40, r.y + 24);
  await page.mouse.down();
  await page.mouse.move(r.x + 50, r.y + 24, { steps: 4 });
  await page.mouse.up();
  await page.keyboard.up("Shift");
  await wait(300);
  await page.click('button[aria-label="Record"]');
  let most = 0;
  for (let i = 0; i < 300 && most < 3; i++) {
    await wait(100);
    most = await page.evaluate(() => Number(/Take (\d+)/.exec(document.querySelector('button[aria-label="Stop recording"]')?.textContent ?? "")?.[1] ?? 0));
    if (i === 12) await shot("recording");
  }
  await wait(700);
  check("the key counts the takes", most >= 3, `take ${most}`);
  await page.click('button[aria-label="Stop recording"]');
  await wait(700);
  check("the Takes view opens from the dock", await click("Takes"));
  await wait(500);
  const l = await page.evaluate(() => [...document.querySelectorAll("[data-take]")].map((e) => ({ name: e.dataset.take, playing: /Playing/.test(e.textContent) })));
  check("the one that plays is on top", l[0]?.playing === true);
  check("every time round is a lane and one plays", l.length >= 3 && l.filter((x) => x.playing).length === 1, l.map((x) => x.name + (x.playing ? "*" : "")).join(", "));
  await shot("before");
  // off the grid, as the range is short
  await page.evaluate(() => document.querySelector('button[title^="Snap to the grid"]').click());
  await wait(200);
  const lane = await page.$$(OTHER);
  const b = await lane[l.findIndex((x) => x.name === "Take 1") - 1].boundingBox();
  await page.mouse.move(b.x + b.width * 0.35, b.y + 20);
  await page.mouse.down();
  await page.mouse.move(b.x + b.width * 0.7, b.y + 20, { steps: 6 });
  await shot("swipe");
  await page.mouse.up();
  await wait(500);
  const lit = await page.evaluate((q) => [...document.querySelectorAll(q)].map((c) => {
    const d = c.getContext("2d").getImageData(0, 3, c.width, 1).data;
    let n = 0;
    for (let i = 0; i < d.length; i += 4) if (d[i] > 45) n++;
    return n / c.width;
  }), OTHER);
  const names = await page.evaluate(() => [...document.querySelectorAll("[data-take]")].map((e) => e.dataset.take + (/Playing/.test(e.textContent) ? "*" : "")));
  check("the parts go into a comp and the takes stay", names[0] === "Comp 1*" && names.length === l.length + 1, names.join(", "));
  const used = lit[names.indexOf("Take 1") - 1];
  check("the part used is lit in its take", used > 0.3 && used < 0.4, lit.map((x) => x.toFixed(2)).join(" "));
  await shot("after");
  if (!(await click("Add a region"))) { await click("Inspector"); await wait(400); await click("Add a region"); }
  await wait(300);
  check("a region is in the list and can be looped", await page.evaluate(() => !!document.querySelector('button[aria-label^="Loop Region"]')));
  await shot("region");
  const cut = await page.evaluate(() => {
    const bar = '[role=toolbar][aria-label="Studio tools"]';
    const t = document.querySelector(bar).getBoundingClientRect();
    return [...document.querySelectorAll(`${bar} button, ${bar} select`)].filter((e) => { const q = e.getBoundingClientRect(); return q.width && q.right > t.right + 1; }).length;
  });
  check("nothing in the toolbar is cut off", cut === 0, `${cut}`);
  await click("Hear the input of Second Take");
  await wait(900);
  const ear = await page.evaluate(() => { const b = document.querySelector('[aria-label="Hear the input of Second Take"]'), n = document.querySelector("[data-monitor]"); return { on: b?.getAttribute("aria-pressed"), ms: n?.textContent, cut: b ? b.parentElement.parentElement.scrollWidth - b.parentElement.parentElement.clientWidth : -1 }; });
  check("an input can be heard, and says how late it is", ear.on === "true" && /\d+ ms/.test(ear.ms ?? "") && ear.cut === 0, JSON.stringify(ear));
  await shot("hear");
  check("no errors on the page", errors.length === 0, errors[0] ?? "");
} catch (e) {
  check("the run finished", false, String(e?.message ?? e));
}
await browser.close();
process.exit(bad ? 1 : 0);
