// Automation lanes in the preview: every kind of setting, points and shapes, several lanes, buses and the master, at one window size.
//   BASE=http://127.0.0.1:1421 SIZE=1659x960 OUT=<dir> node scripts/automation-check.mjs
import fs from "node:fs";
import { createRequire } from "node:module";
import puppeteer from "puppeteer-core";
const axe = fs.readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");
const BASE = process.env.BASE ?? "http://127.0.0.1:1421", at = process.env.SIZE ?? "1659x960", [w, h] = at.split("x").map(Number);
const browser = await puppeteer.launch({ executablePath: process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe", headless: true, args: ["--no-sandbox"] });
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${at}: ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const page = await browser.newPage(), errors = [];
page.on("pageerror", (e) => errors.push(e.message));
const shot = (n) => process.env.OUT && page.screenshot({ path: `${process.env.OUT}/automation-${w}-${n}.png` });
const lanes = () => page.$$eval("[data-lane]", (e) => e.map((x) => x.dataset.lane));
const said = (i) => page.$$eval("[data-lane] .tl-head .num", (e, k) => e[k].textContent.trim(), i);
const pick = "[data-lane] select[aria-label^='Automated']", shape = "[data-lane] select[aria-label^='Shape']";
const spot = async (i, x, y) => { const c = (await page.$$("[data-lane] canvas"))[i]; await c.evaluate((e) => e.scrollIntoView({ block: "nearest" })); const b = await c.boundingBox(); return [b.x + b.width * x, b.y + b.height * y]; };
try {
  await page.setViewport({ width: w, height: h });
  await page.goto(BASE, { waitUntil: "networkidle0" });
  await page.evaluate(() => { sessionStorage.removeItem("vyomdhvani.studio.view"); [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click(); });
  await wait(700);
  if (!(await page.$("[data-testid=timeline]"))) { await page.evaluate(() => [...document.querySelectorAll("main button")].find((b) => /import/i.test(b.textContent))?.click()); await wait(1200); }
  await page.waitForSelector("[data-testid=timeline]");
  const A = (await page.$$("button[aria-label^='Automation of ']"))[0];
  await A.click(); await wait(150);
  check("A opens the level of the track", (await lanes()).length === 1 && (await lanes())[0].endsWith(":gain"), (await lanes()).join());
  const all = await page.$eval(pick, (e) => [...e.querySelectorAll("optgroup")].map((g) => `${g.label}:${g.children.length}`));
  check("the list has the channel and every section of the strip", ["Channel", "Input", "Gate", "EQ", "Compressor", "Delay", "Reverb", "Limiter"].every((n) => all.some((g) => g.startsWith(n))), all.join(" "));
  check("a section that is off says so", all.some((g) => g.startsWith("EQ (off)")));
  await page.select(pick, "fx.eq.2.freq"); await wait(200);
  check("the lane takes the setting chosen", (await lanes())[0].endsWith(":fx.eq.2.freq") && (await said(0)) === "400 Hz", await said(0));
  await page.mouse.click(...(await spot(0, 0.2, 0.8))); await wait(200);
  await page.mouse.click(...(await spot(0, 0.6, 0.2))); await wait(200);
  await page.mouse.move(...(await spot(0, 0.9, 0.95))); await wait(150);
  check("two clicks, two points, and the last is selected", !(await page.$eval(shape, (e) => e.disabled)) && /kHz/.test(await said(0)), await said(0));
  await page.select(shape, "smooth"); await wait(250);
  check("the shape of the selected point changes", (await page.$eval(shape, (e) => e.value)) === "smooth");
  await page.click("button[aria-label^='Open another automation lane']"); await wait(200);
  check("another lane opens under it, for something else", (await lanes()).length === 2 && new Set(await lanes()).size === 2, (await lanes()).join());
  const others = await page.$$eval(".tl-other", (e) => e.map((x) => x.textContent));
  check("the buses and the master have theirs", others.includes("Master"), others.join());
  const before = (await lanes()).length;
  await page.evaluate(() => [...document.querySelectorAll(".tl-other")].find((b) => b.textContent === "Master").click()); await wait(200);
  const master = await page.$$eval(pick, (e) => [...e.at(-1).querySelectorAll("optgroup")[0].children].map((o) => o.value));
  check("the master opens with its level alone in its channel", (await lanes()).length === before + 1 && master.join() === "gain", master.join());
  const fit = await page.evaluate(() => {
    const over = [];
    for (const l of document.querySelectorAll("[data-lane] .tl-head")) {
      const r = l.getBoundingClientRect();
      for (const row of l.querySelectorAll(".flex.items-center")) {
        const c = [...row.children].map((e) => e.getBoundingClientRect());
        c.forEach((q, i) => { if (q.right > r.right + 1 || (i && q.left < c[i - 1].right - 0.5)) over.push(row.textContent.slice(0, 20)); });
      }
    }
    const last = [...document.querySelectorAll("[data-lane]")].at(-1).getBoundingClientRect(), inner = document.querySelector(".tl-inner").getBoundingClientRect();
    return { over, end: last.bottom <= inner.bottom + 1, body: document.documentElement.scrollWidth <= innerWidth };
  });
  check("everything fits, and the last lane can be scrolled to", fit.over.length === 0 && fit.end && fit.body, JSON.stringify(fit));
  await page.evaluate(axe);
  const v = await page.evaluate(async () => (await window.axe.run(document.querySelector("[data-testid=timeline]"))).violations.map((x) => `${x.id} (${x.impact}): ${x.nodes.slice(0, 2).map((n) => n.html.slice(0, 140)).join(" | ")}`));
  check("accessibility rules", v.length === 0, v.join("; "));
  await page.evaluate(() => { document.querySelector("[data-testid=timeline]").scrollTop = 0; }); await wait(150);
  await shot("lanes");
  await page.click("[data-lane] button[aria-label^='Close the']"); await wait(200);
  const again = await page.$$("button[aria-label^='Automation of ']");
  await again[0].click(); await wait(150); await again[0].click(); await wait(200);
  check("closed and opened again, the automation is still there", (await lanes())[0].endsWith(":fx.eq.2.freq") && (await said(0)) === "2 points", `${(await lanes())[0]} ${await said(0)}`);
  await page.mouse.click(...(await spot(0, 0.6, 0.2)), { count: 2 }); await wait(250);
  await page.mouse.move(...(await spot(0, 0.9, 0.95))); await wait(150);
  check("a double click removes a point", (await said(0)) === "1 point", await said(0));
  await page.click("[data-lane] button[aria-label^='Clear the']"); await wait(250);
  check("Clear takes it all away", (await said(0)) === "400 Hz", await said(0));
  check("no errors on the page", errors.length === 0, errors.join("; "));
} catch (e) { check("the run", false, e.stack); await shot("error"); }
await browser.close();
process.exit(bad ? 1 : 0);
