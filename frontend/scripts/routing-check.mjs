// The routing matrix in the preview: connecting by click, by drag and by keyboard, sends, sidechain keys, inputs, and loops that cannot be made, at one window size.
//   BASE=http://127.0.0.1:1421 SIZE=1659x960 OUT=<dir> node scripts/routing-check.mjs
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
const shot = (n) => process.env.OUT && page.screenshot({ path: `${process.env.OUT}/routing-${w}-${n}.png` });
const spot = (label) => `.rt-spot[aria-label^="${label}"]`;
const on = (label) => page.$eval(spot(label), (e) => e.getAttribute("aria-pressed") === "true");
const click = async (label) => { await page.$eval(spot(label), (e) => { e.scrollIntoView({ block: "nearest", inline: "center" }); e.click(); }); await wait(250); };
const path = () => page.$eval('[data-testid="path"]', (e) => e.textContent);
const rows = () => page.$$eval(".rt-row .rt-name", (e) => e.map((x) => x.textContent));
/** Drag a row's name onto a column's head; `during` runs with the button still down. */
const drag = async (name, onto, during) => {
  const find = (sel, n) => page.evaluate((sel, n) => { const e = [...document.querySelectorAll(sel)].find((x) => x.querySelector(".rt-name")?.textContent === n); e.scrollIntoView({ block: "nearest", inline: "nearest" }); const r = e.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; }, sel, n);
  const b = await find(".rt-col", onto), a = await find(".rt-row", name);
  await page.mouse.move(...a); await page.mouse.down(); await page.mouse.move((a[0] + b[0]) / 2, (a[1] + b[1]) / 2, { steps: 4 }); await page.mouse.move(...b, { steps: 4 }); await wait(80);
  await during?.();
  await page.mouse.up(); await wait(300);
};
const access = async (n) => {
  const v = await page.evaluate(async () => (await window.axe.run(document.querySelector(".rt"))).violations.map((x) => `${x.id} (${x.impact}): ${x.nodes.slice(0, 2).map((y) => y.html.slice(0, 140)).join(" | ")}`));
  check(`accessibility rules, ${n}`, v.length === 0, v.join("; "));
};
try {
  await page.setViewport({ width: w, height: h });
  await page.goto(BASE, { waitUntil: "networkidle0" });
  await page.evaluate(() => { sessionStorage.removeItem("vyomdhvani.studio.view"); [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click(); });
  await wait(700);
  if (!(await page.$(".mx-fx"))) { await page.evaluate(() => [...document.querySelectorAll("main button")].find((b) => /import/i.test(b.textContent))?.click()); await wait(1200); }
  await page.keyboard.press("F4"); await page.waitForSelector(".rt"); await wait(300);
  while ((await rows()).length < 3) { await page.click('button[aria-label="Add a track"]'); await wait(200); }
  // three buses beside whatever is there, by the button a user would press
  const before = await rows();
  for (let i = 0; i < 3; i++) {
    await page.evaluate(() => [...document.querySelectorAll('[role="toolbar"] button')].find((b) => /bus/i.test(`${b.title} ${b.getAttribute("aria-label")} ${b.textContent}`))?.click()); await wait(200);
    await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /^(empty )?bus|^group bus/i.test(b.textContent.trim()) && b.closest('[role="menu"],[role="dialog"],.fx-menu,.sends'))?.click()); await wait(250);
  }
  const names = await rows(), made = names.filter((n) => !before.includes(n)), [t1, t2] = names;
  check("three buses were added", made.length === 3, names.join());
  const [a, b, c] = made;
  check("every track starts at the master", await on(`Out: ${t1} to Master`));

  await click(`Out: ${t1} to ${a}`);
  check("a click routes a track to a bus, and it leaves the master", (await on(`Out: ${t1} to ${a}`)) && !(await on(`Out: ${t1} to Master`)));
  await drag(t2, a, async () => { check("a wire follows the drag", !!(await page.$(".rt-wire path"))); await shot("drag"); });
  check("a drag onto a bus routes the track there", await on(`Out: ${t2} to ${a}`));
  await drag(t2, a);
  check("dragging it there again changes nothing", await on(`Out: ${t2} to ${a}`));
  await drag(a, b);
  await click(`Send ${b} to ${c}`);
  check("a bus can send to a bus, and the send is open to edit", (await on(`Send ${b} to ${c}`)) && !!(await page.$(`input[aria-label="Send level from ${b} to ${c}"]`)));
  await page.focus(`input[aria-label="Send level from ${b} to ${c}"]`); for (let i = 0; i < 4; i++) await page.keyboard.press("ArrowRight"); await wait(700);
  const level = await page.$eval(spot(`Send ${b} to ${c}`), (e) => e.textContent);
  check("its level moves", level === "−4.0", level);
  await page.evaluate(() => [...document.querySelectorAll(".rt-foot button")].find((x) => x.textContent === "Before the fader").click()); await wait(250);
  check("it can be taken before the fader", (await page.$eval(spot(`Send ${b} to ${c}`), (e) => e.dataset.pre)) === "true");

  const blocked = (row, col) => page.evaluate((row, col) => { const cols = [...document.querySelectorAll(".rt-col .rt-name")].map((e) => e.textContent); const tr = [...document.querySelectorAll(".rt tbody tr")].find((r) => r.querySelector(".rt-name").textContent === row); return tr.querySelectorAll(".rt-cell")[cols.indexOf(col)].dataset.blocked === "true"; }, row, col);
  check("cells that would loop are not offered, through any path", (await blocked(b, a)) && (await blocked(c, a)) && (await blocked(c, b)) && !(await blocked(a, c)));
  await drag(c, a);
  const said = await page.evaluate(() => document.body.innerText.includes("would be a loop"));
  check("dropping on one says why and changes nothing", said && (await on(`Out: ${c} to Master`)));
  await page.hover(".rt tbody tr .rt-row"); await wait(100);
  if (!(await page.$('[data-testid="path"]'))) await click(`Out: ${t1} to ${a}`), await click(`Out: ${t1} to ${a}`);
  const line = await path();
  check("the whole way out is spelled out", line.replace(/\s+/g, " ") === `${t1} → ${a} → ${b} → Master → Speakers`, line);
  await shot("audio");

  // Escape lets go of a drag
  await drag(t1, c, async () => { await page.keyboard.press("Escape"); await wait(80); });
  check("Escape calls a drag off", (await on(`Out: ${t1} to ${a}`)) && !(await page.$(".rt-wire")));

  // the keyboard alone
  check("the grid is one stop for the Tab key", (await page.$$('.rt-spot[tabindex="0"]')).length === 1);
  await page.focus(spot(`Out: ${t1} to ${a}`)); await page.keyboard.press("ArrowRight");
  const here = () => page.evaluate(() => document.activeElement.getAttribute("aria-label"));
  check("the arrows move along the row", (await here()) === `Send ${t1} to ${a}`, await here());
  await page.keyboard.press("ArrowDown");
  check("and down the column", (await here()) === `Send ${t2} to ${a}`, await here());
  await page.keyboard.press("Enter"); await wait(250);
  const sent = await on(`Send ${t2} to ${a}`);
  await page.focus(spot(`Send ${t2} to ${a}`)); await page.keyboard.press("Delete"); await wait(250);
  check("Enter makes a send and Delete takes it away", sent && !(await on(`Send ${t2} to ${a}`)));

  // choosing an input arms the track
  const IN = `select[aria-label="Input of ${t1}"]`;
  await page.select(IN, await page.$eval(IN, (e) => e.options[1].value)); await wait(200);
  const armed = await page.$eval(IN, (e) => e.dataset.on);
  await page.select(IN, ""); await wait(200);
  check("choosing an input arms the track, and none disarms it", armed === "true" && (await page.$eval(IN, (e) => e.dataset.on)) === "false");

  const fit = await page.evaluate(() => { const r = document.querySelector(".rt").getBoundingClientRect(), f = document.querySelector(".rt-foot").getBoundingClientRect(); const cut = [...document.querySelectorAll(".rt-spot")].filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.getAttribute("aria-label")); return { in: r.right <= innerWidth && f.bottom <= innerHeight && document.documentElement.scrollWidth <= innerWidth, cut }; });
  check("it fits the window and no cell is cut", fit.in && fit.cut.length === 0, JSON.stringify(fit));
  await page.evaluate(axe);
  await access("outputs and sends");

  await page.evaluate(() => [...document.querySelectorAll('[data-seg="routing-layer"] button')].find((x) => x.textContent === "Sidechain").click()); await wait(250);
  await click(`Comp: ${t1} keys the compressor of ${t2}`);
  check("a key is made and its section is on", (await on(`Comp: ${t1} keys the compressor of ${t2}`)) && !(await page.$(`${spot(`Comp: ${t1} keys the compressor of ${t2}`)}[data-off]`)));
  check("what it keys can no longer key it", await blocked(t2, t1));
  await access("sidechain"); await shot("keys");
  await click(`Comp: ${t1} keys the compressor of ${t2}`);
  check("and it is taken away again", !(await on(`Comp: ${t1} keys the compressor of ${t2}`)));

  // the mixer offers the same destinations
  await page.keyboard.press("F3"); await page.waitForSelector(".ms"); await wait(300);
  const offers = await page.evaluate((a) => [...[...document.querySelectorAll(".ms-ch")].find((x) => x.getAttribute("aria-label") === a).querySelectorAll('select[aria-label^="Output"] option')].map((o) => o.textContent), c);
  check("the mixer offers only destinations that do not loop", !offers.includes(a) && !offers.includes(b), offers.join());
  await page.keyboard.press("F4"); await page.waitForSelector(".rt"); await page.keyboard.press("F4"); await wait(300);
  check("F4 goes there and back", !(await page.$(".rt")));
  check("no errors", errors.length === 0, errors[0] ?? "");
} catch (e) { check("the run finished", false, String(e?.message ?? e)); await shot("failed"); }
await browser.close();
process.exit(bad ? 1 : 0);
