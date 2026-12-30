// Parts, sounds, tone analysis, freezing, backwards clips and the EQ of single channels in the preview, at one window size.
//   BASE=http://127.0.0.1:1421 SIZE=1659x960 OUT=<dir> node scripts/parts-check.mjs
import fs from "node:fs";
import { createRequire } from "node:module";
import puppeteer from "puppeteer-core";
const axe = fs.readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");
const BASE = process.env.BASE ?? "http://127.0.0.1:1421", at = process.env.SIZE ?? "1659x960", [w, h] = at.split("x").map(Number);
const browser = await puppeteer.launch({ executablePath: process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe", headless: true, args: ["--no-sandbox"] });
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${at}: ${n}${d && !ok ? `  (${d})` : ""}`); if (!ok) bad++; };
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const page = await browser.newPage(), errors = [];
page.on("pageerror", (e) => errors.push(e.message));
page.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
const shot = (n) => process.env.OUT && page.screenshot({ path: `${process.env.OUT}/parts-${w}-${n}.png` });
const press = async (sel, text) => { const ok = await page.evaluate((s, t) => { const b = [...document.querySelectorAll(s)].find((x) => !t || x.textContent.trim() === t || (x.getAttribute("aria-label") ?? "") === t); b?.click(); return !!b; }, sel, text); if (!ok) check(`${sel} "${text}" is there`, false); await wait(120); return ok; };
const text = (sel) => page.$eval(sel, (e) => e.textContent).catch(() => "");
const audit = async (name, root) => {
  await page.evaluate(axe);
  const v = await page.evaluate(async (r) => (await window.axe.run(r, { runOnly: ["wcag2a", "wcag2aa", "wcag22aa"] })).violations.map((x) => `${x.id}: ${x.nodes.slice(0, 3).map((n) => n.target.join(" ")).join(" | ")}`), root);
  check(`${name} passes the accessibility rules`, v.length === 0, v.join(" ; "));
  const out = await page.evaluate((r) => { const p = document.querySelector(r).getBoundingClientRect(), o = []; for (const e of document.querySelectorAll(`${r} button, ${r} input, ${r} select`)) { const q = e.getBoundingClientRect(); if (q.width && (q.right > p.right + 1 || q.left < p.left - 1) && !e.closest(".pt-scroll, .overflow-x-auto")) o.push(e.getAttribute("aria-label") || e.textContent); } return o; }, root);
  check(`${name} fits across`, out.length === 0, out.slice(0, 5).join(", "));
};
try {
  await page.setViewport({ width: w, height: h });
  await page.goto(BASE, { waitUntil: "networkidle0" });
  await press("nav button[title^='02']"); await wait(700);
  await press("main button", "Import"); await wait(300);
  if (!(await page.$(".tl-row"))) { await page.evaluate(() => [...document.querySelectorAll("main button")].find((b) => /import/i.test(b.textContent))?.click()); await wait(900); }
  check("nothing of the toolbar runs off the window", await page.evaluate(() => [...document.querySelectorAll("[aria-label='Studio tools'] button")].every((b) => b.getBoundingClientRect().right <= innerWidth)));

  // a part: made, seen, edited with the pointer and the keyboard
  await press("button", "Add a part"); await shot("add");
  await press(".pre-use", undefined); await wait(500);
  check("the part opens in the editor", !!(await page.$("[data-testid=part-editor]")));
  await shot("pattern");
  const label = () => page.$eval(".pt-canvas", (e) => e.getAttribute("aria-label"));
  const box = await (await page.$(".pt-canvas")).boundingBox(), cw = await page.$eval(".pt-canvas", (e) => (e.getBoundingClientRect().width - 104) / 16);
  await page.mouse.click(box.x + 104 + cw * 1.5, box.y + 16 + 10); await wait(500);
  check("a click puts a note in", /a note 1 step/.test(await label()), await label());
  await page.mouse.move(box.x + 104 + cw * 1.3, box.y + 26); await page.mouse.down(); await page.mouse.move(box.x + 104 + cw * 3.3, box.y + 26, { steps: 5 }); await page.mouse.up(); await wait(450);
  await page.focus(".pt-canvas");
  for (const k of ["ArrowRight", "ArrowRight"]) await page.keyboard.press(k);
  check("dragging moves it", /step 4 .*a note 1 step/.test(await label()), await label());
  await page.keyboard.down("Shift"); await page.keyboard.press("ArrowRight"); await page.keyboard.press("ArrowDown"); await page.keyboard.up("Shift");
  check("Shift and arrows set its length and strength", /a note 2 steps long, strength 80%/.test(await label()), await label());
  await page.keyboard.press("Enter"); check("Enter takes it out", /empty/.test(await label()));
  await wait(450);
  await audit("The pattern editor", "[data-testid=part-editor]");
  await press("[data-seg=part-view] button", "Sound"); await wait(200); await shot("sound");
  await audit("The sound editor", "[data-testid=part-editor]");
  await press("[data-testid=part-editor] button", "Add sound"); await shot("add-sound");
  check("every instrument is offered", (await page.$$(".grp-pop .pre-use")).length === 7);
  await page.evaluate(() => [...document.querySelectorAll(".grp-pop .pre-use")].find((b) => /^Sampler/.test(b.textContent)).click()); await wait(400);
  await press("[data-testid=part-editor] button", "Add recordings"); await wait(500);
  check("recordings get keys of their own", (await page.$$(".pt-ztable tbody tr")).length === 2);
  await page.evaluate(() => { document.querySelector(".pt-sounds").scrollTop = 9999; }); await shot("sampler");
  await audit("The sampler", "[data-testid=part-editor]");
  const title = await text(".display");
  // a copy starts where the pattern is over
  await page.evaluate(() => document.activeElement?.blur()); await page.keyboard.down("Control"); await page.keyboard.press("d"); await page.keyboard.up("Control"); await wait(400);
  check("a copy shares the part", /Changes all 2 clips/.test(await text(".pt-uses")), title);

  // sounds
  await press("[data-seg=dock] button", "Sounds"); await wait(300);
  if (await page.$(".sb-rows") === null) { await press("[data-testid=sound-browser] button", "Folder"); await wait(900); }
  check("the library is listed", (await page.$$(".sb-row")).length > 0);
  await wait(900);
  await page.type(".sb-add", "Night rain"); await page.keyboard.press("Enter"); await wait(150);
  check("a tag is kept and offered as a filter", /night rain/.test(await text(".sb-tags")));
  await page.type("[aria-label='Search the sounds']", "rain"); await wait(200);
  check("a sound is found by its tag", (await page.$$(".sb-row")).length === 1);
  await page.click(".sb-wave"); await wait(300); await shot("sounds");
  check("it is listened to", (await page.$eval(".sb-wave", (e) => e.getAttribute("aria-pressed"))) === "true");
  await audit("The sound browser", "[data-testid=sound-browser]");
  const clips = () => page.evaluate(() => document.querySelectorAll(".tl-row").length);
  const rows = await clips(), from = await (await page.$(".sb-name")).boundingBox(), lane = await (await page.$(".tl-row canvas")).boundingBox(), scroll = await (await page.$("[data-testid=timeline]")).boundingBox();
  await page.mouse.move(from.x + 20, from.y + 8); await page.mouse.down(); await page.mouse.move(lane.x + 200, scroll.y + 60, { steps: 8 }); await shot("drag"); await page.mouse.up(); await wait(500);
  check("dropped on a track it goes on that track", (await clips()) === rows, `${rows} -> ${await clips()}`);
  const history = async () => (await page.evaluate(() => document.querySelector("[aria-label='Name of the clip']")?.value)) ?? "";
  void history;

  // backwards, frozen
  if (!(await page.$(".display"))) await press("button", "Show inspector");
  const reverse = await page.evaluate(() => { const b = [...document.querySelectorAll("button")].find((x) => x.textContent.trim() === "Reverse"); b?.click(); return !!b; });
  await wait(250);
  check("a clip is reversed from its panel", reverse && await page.evaluate(() => [...document.querySelectorAll("button")].find((x) => x.textContent.trim() === "Reverse").getAttribute("aria-pressed") === "true"));
  await shot("reversed");
  await page.keyboard.press("Escape"); await wait(100);
  await page.evaluate(() => document.querySelector(".tl-head button[title='Track settings']").click()); await wait(200);
  if (!(await page.evaluate(() => [...document.querySelectorAll("button")].some((x) => x.textContent.trim() === "Freeze")))) await press("button", "Show inspector");
  await press("button", "Freeze"); await wait(400); await shot("frozen");
  check("a frozen track says so", !!(await page.$(".tl-frozen")) && !!(await page.$("[data-tone=frozen]")));
  await press("button", "Unfreeze"); await wait(300);
  check("and is freed again", !(await page.$(".tl-frozen")));
  await press("button", "Bounce"); await wait(400);
  check("a bounce is a track beside it", (await clips()) === rows + 1);
  await page.keyboard.press("Escape");

  // tone
  await page.keyboard.press("F6"); await wait(900);
  check("the tone of a channel is shown", (await page.$$(".an-move")).length === 3);
  await shot("tone");
  await page.select("[aria-label='Compare with']", await page.$eval("[aria-label='Compare with']", (e) => [...e.options].find((o) => o.value && !["pick", "file", "master"].includes(o.value)).value)); await wait(900);
  await press(".an button", "Show the curve"); await press(".an-row", undefined); await wait(200);
  const plot = await (await page.$(".an-plot canvas")).boundingBox(); await page.mouse.move(plot.x + plot.width * 0.5, plot.y + 60); await wait(150); await shot("compare");
  check("the readout names the place", /Hz .*dB|kHz .*dB/.test(await text(".an-read")), await text(".an-read"));
  await audit("The analysis", "[data-testid=analyse]");
  await page.evaluate(() => document.querySelector(".an-move button").click()); await press(".an button", "Match"); await wait(400);
  await press("[data-seg=studio-view] button", "Arrange");
  check("no errors in the console", errors.length === 0, errors.slice(0, 3).join(" ; "));

  // the equaliser
  await press("nav button[title^='04']"); await wait(500);
  if (!(await page.$(".eq-chans"))) { for (const b of await page.$$("nav button")) { await b.click(); await wait(250); if (await page.$(".eq-chans")) break; } }
  check("the equaliser offers the channels", (await page.$$(".eq-chan")).length >= 3);
  await press(".eq-chan", "Left"); await page.evaluate(() => [...document.querySelectorAll(".btn")].find((b) => b.textContent.trim() === "Bright").click()); await wait(300);
  check("the first change gives it a curve of its own", !!(await page.$(".eq-chan[data-own=true]")));
  await shot("eq"); await audit("The channel curves", ".eq-chans");
  await press(".eq-chans button", "Same as the rest");
  check("and it joins the rest again", !(await page.$(".eq-chan[data-own=true]")));
} catch (e) { check("the run", false, e.stack); await shot("crash"); }
await browser.close();
console.log(bad ? `${bad} FAILED` : "all passed");
process.exit(bad ? 1 : 0);
