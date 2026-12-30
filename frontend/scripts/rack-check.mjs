// The effects rack in the preview, at one window size: the list, adding, settings, order, switches, keys, files, lanes.
//   BASE=http://127.0.0.1:1421 SIZE=1659x960 OUT=<dir> node scripts/rack-check.mjs
import fs from "node:fs";
import { createRequire } from "node:module";
import puppeteer from "puppeteer-core";
const axe = fs.readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");
const table = JSON.parse(fs.readFileSync(new URL("../src/lib/effects.json", import.meta.url), "utf8"));
const BASE = process.env.BASE ?? "http://127.0.0.1:1421", at = process.env.SIZE ?? "1659x960", [w, h] = at.split("x").map(Number);
const browser = await puppeteer.launch({ executablePath: process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe", headless: true, args: ["--no-sandbox"] });
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${at}: ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const page = await browser.newPage(), errors = [];
page.on("pageerror", (e) => errors.push(e.message));
const shot = (n) => process.env.OUT && page.screenshot({ path: `${process.env.OUT}/rack-${w}-${n}.png` });
const chips = () => page.$$eval(".fx-name", (e) => e.map((x) => x.textContent));
const press = (sel, text) => page.evaluate((s, t) => { const b = [...document.querySelectorAll(s)].find((x) => !t || x.textContent.includes(t)); b?.click(); return !!b; }, sel, text);
const add = async (name) => { await press(".fx-rack .btn", "Add effect"); await page.waitForSelector(".fx-find input"); await page.type(".fx-find input", name); await page.keyboard.press("Enter"); await wait(120); };
const fit = () => page.evaluate(() => {
  const p = document.querySelector(".cs-panel"), r = p.getBoundingClientRect(), out = [];
  for (const e of p.querySelectorAll(".fx-rack *")) { const q = e.getBoundingClientRect(); if (q.width && q.right > document.querySelector(".fx-rack").getBoundingClientRect().right + 1) out.push(e.className || e.tagName); }
  return { inside: r.left >= 0 && r.right <= innerWidth && r.top >= 0 && r.bottom <= innerHeight, side: p.scrollWidth <= p.clientWidth + 1, out: out.slice(0, 4) };
});
try {
  await page.setViewport({ width: w, height: h });
  await page.goto(BASE, { waitUntil: "networkidle0" });
  await press("nav button[title^='02']"); await wait(700);
  if (!(await page.$(".mx-fx"))) { await page.evaluate(() => [...document.querySelectorAll("main button")].find((b) => /import/i.test(b.textContent))?.click()); await wait(1200); }
  await (await page.$$(".mx-fx"))[0].click(); await wait(300);
  await press(".fx-rack .btn", "Add effect"); await page.waitForSelector(".fx-find input"); await wait(150);
  const listed = await page.$$eval(".grp-pop .pre-use b", (e) => e.map((x) => x.textContent));
  check("the list has every effect", listed.length === table.length, `${listed.length} of ${table.length}`);
  await shot("list");
  await page.keyboard.press("Escape"); await wait(100);
  check("Escape closes the list and leaves the strip open", !(await page.$(".fx-find")) && !!(await page.$(".cs-panel")));
  // each effect in turn: added, drawn, taken out
  const wrong = [];
  for (const e of table) {
    await add(e.name);
    const got = await chips(), f = await fit();
    const shown = await page.$$eval(".fx-set .cs-knobs [role=slider], .fx-set .fx-pick", (x) => x.length);
    const want = e.settings.length - (e.id === "drive" ? 4 : 0);
    if (got[0] !== e.name || shown !== want || !f.side || f.out.length) wrong.push(`${e.name}: ${got} ${shown}/${want} ${JSON.stringify(f)}`);
    if (["dynamicEq", "multitap", "dynamics", "curveEq"].includes(e.id)) await shot(e.id);
    await press(`.fx-bar button[aria-label='Remove ${e.name}']`); await wait(60);
  }
  check("every effect shows all its settings and fits", wrong.length === 0, wrong.slice(0, 3).join(" ; "));
  check("taken out again, the rack is empty", (await chips()).length === 0);
  for (const n of ["Tape delay", "Filter", "Vocoder", "Convolution reverb"]) await add(n);
  check("four effects in the order they were added", (await chips()).join() === "Tape delay,Filter,Vocoder,Convolution reverb", (await chips()).join());
  await press(".fx-name", "Filter"); await page.focus(".fx-name[aria-pressed=true]");
  await page.keyboard.down("Alt"); await page.keyboard.press("ArrowLeft"); await page.keyboard.up("Alt"); await wait(200);
  check("Alt and an arrow change the order", (await chips())[0] === "Filter", (await chips()).join());
  const box = async (i) => { const b = await (await page.$$(".fx-name"))[i].boundingBox(); return [b.x + b.width / 2, b.y + b.height / 2]; };
  await page.mouse.move(...(await box(0))); await page.mouse.down(); await page.mouse.move(...(await box(1)), { steps: 6 }); await page.mouse.up(); await wait(200);
  check("so does dragging", (await chips())[1] === "Filter", (await chips()).join());
  await press(".fx-name", "Tape delay"); await wait(80);
  await page.select(".fx-pre", "0"); await wait(250);
  const said = await page.$eval(".fx-set", (e) => e.textContent);
  check("the slapback preset is one short echo", /110/.test(said) && /\D0\s?%Feedback/.test(said), said.slice(0, 80));
  await press(".fx-name", "Vocoder"); await wait(80);
  const keys = await page.$$eval(".fx-bar .cs-key option", (e) => e.map((x) => x.value).filter(Boolean));
  if (keys.length) { await page.select(".fx-bar .cs-key select", keys[0]); await wait(250); }
  check("another channel can be its key", keys.length > 0 && (await page.$eval(".fx-bar .cs-key select", (e) => e.value)) === keys[0], keys.join());
  await press(".fx-name", "Convolution"); await wait(80);
  await press(".fx-bar .btn", "Load impulse"); await wait(400);
  check("an impulse response is loaded and named", await page.$eval(".fx-bar", (e) => /\.wav/.test(e.textContent)));
  await (await page.$$(".fx-lamp"))[1].click(); await wait(250);
  check("the lamp switches one off", (await page.$$eval(".fx-chip", (e) => e.map((x) => x.dataset.on).join())) === "true,false,true,true");
  const f = await fit();
  check("the strip fits the window with a full rack", f.inside && f.side && f.out.length === 0, JSON.stringify(f));
  await shot("chain");
  await press("[aria-label='Add LFO']"); await wait(150); await press("[aria-label='Add envelope']"); await wait(150); await press("[aria-label='Add step pattern']"); await wait(250);
  const mods = await page.$$eval(".mod-chain .fx-name", (e) => e.map((x) => x.textContent));
  check("an LFO, an envelope and steps move a setting of an effect", mods.length === 3 && mods.every((x) => /Tape delay/.test(x)), mods.join());
  const steps = () => page.$$eval(".mod-steps [role=slider]", (e) => e.map((x) => Number(x.getAttribute("aria-valuenow"))));
  const sb = await (await page.$(".mod-steps")).evaluate((e) => { e.scrollIntoView({ block: "center" }); const r = e.getBoundingClientRect(); return [r.x, r.y, r.width, r.height]; });
  await page.mouse.move(sb[0] + 5, sb[1] + sb[3] * 0.9); await page.mouse.down(); await page.mouse.move(sb[0] + sb[2] - 5, sb[1] + sb[3] * 0.9, { steps: 24 }); await page.mouse.up(); await wait(350);
  check("steps are drawn with the pointer", (await steps()).every((v) => v < -60), (await steps()).join());
  await page.select("select[aria-label='What it moves']", "fx.input"); await wait(250);
  check("it can move any setting of the strip", (await page.$$eval(".mod-chain .fx-name", (e) => e.at(-1).textContent)).includes("Input: gain"));
  const f2 = await fit(); check("the strip still fits with modulators", f2.inside && f2.side, JSON.stringify(f2));
  await shot("mods");
  await page.evaluate(axe);
  const v = await page.evaluate(() => window.axe.run(".cs-panel", { runOnly: ["wcag2a", "wcag2aa"] }).then((r) => r.violations.map((x) => `${x.id}: ${x.nodes.length} ${x.nodes[0].target}`)));
  check("no accessibility faults", v.length === 0, v.join(" ; "));
  await page.keyboard.press("Escape"); await wait(200);
  await (await page.$$("button[aria-label^='Automation of ']"))[0].click(); await wait(200);
  const groups = await page.$$eval("[data-lane] select[aria-label^='Automated'] optgroup", (e) => e.map((g) => g.label));
  const i = groups.findIndex((g) => g.startsWith("Compressor"));
  check("its settings are in the automation list, in the place of the rack", groups[i + 1].startsWith("Tape delay") && groups.includes("Filter (off)"), groups.join());
  for (let k = 0; k < 40 && (await page.$("button[aria-label^='Undo']:not([disabled])")); k++) { await page.click("button[aria-label^='Undo']"); await wait(20); }
} catch (e) { check("ran to the end", false, e.message); await shot("fault"); }
check("no errors on the page", errors.length === 0, errors.join(" ; "));
await browser.close();
process.exit(bad ? 1 : 0);
