// The room of the Studio in the preview: putting channels in it, dragging, keys, orbits, drawn paths, the listener, and the 3D view.
//   BASE=http://127.0.0.1:1421 SIZE=1659x960 OUT=<dir> node scripts/room-check.mjs
import fs from "node:fs";
import { createRequire } from "node:module";
import puppeteer from "puppeteer-core";
const axe = fs.readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");
const BASE = process.env.BASE ?? "http://127.0.0.1:1421", at = process.env.SIZE ?? "1659x960", [w, h] = at.split("x").map(Number);
const browser = await puppeteer.launch({ executablePath: process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe", headless: true, args: ["--no-sandbox", "--enable-unsafe-swiftshader"] });
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${at}: ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const page = await browser.newPage(), errors = [];
page.on("pageerror", (e) => errors.push(e.message));
const shot = (n) => process.env.OUT && page.screenshot({ path: `${process.env.OUT}/room-${w}-${n}.png` });
const press = async (re, root = "main") => { await page.evaluate((re, root) => [...document.querySelectorAll(`${root} button`)].find((b) => new RegExp(re, "i").test(b.textContent.trim()) && !b.disabled)?.click(), re, root); await wait(350); };
/** Where the plan from above says something is, in metres. */
const where = (n = 0) => page.$$eval(".rm-plan:first-child .rm-obj", (e, n) => (e[n]?.getAttribute("aria-label").match(/−?[\d.]+(?= m)/g) ?? []).map((v) => Number(v.replace("−", "-"))), n);
const centre = (sel, n = 0) => page.$$eval(sel, (e, n) => { const r = e[n].getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; }, n);
const middle = (plan) => page.$$eval(`.rm-plan:nth-child(${plan}) .rm-axis`, (e) => [e[0].getBoundingClientRect().left, e[1].getBoundingClientRect().top]);
const access = async (n) => {
  const v = await page.evaluate(async () => (await window.axe.run(document.querySelector(".rm"))).violations.map((x) => `${x.id} (${x.impact}): ${x.nodes.slice(0, 2).map((y) => y.html.slice(0, 140)).join(" | ")}`));
  check(`accessibility rules, ${n}`, v.length === 0, v.join("; "));
};
try {
  await page.setViewport({ width: w, height: h });
  await page.goto(BASE, { waitUntil: "networkidle0" });
  await page.evaluate(() => { sessionStorage.removeItem("vyomdhvani.studio.view"); [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click(); });
  await wait(700);
  if (!(await page.$(".mx-fx"))) { await page.evaluate(() => [...document.querySelectorAll("main button")].find((b) => /import/i.test(b.textContent))?.click()); await wait(1200); }
  await page.keyboard.press("F7"); await page.waitForSelector(".rm"); await wait(300);
  await page.evaluate(axe);
  check("nothing is in the room, and nothing is chosen", !(await page.$(".rm-obj")) && !(await page.$('.rm [data-picked="true"]')));
  await shot("empty"); await access("empty");
  const switches = await page.$$('.rm-list button[role="switch"]');
  for (const s of switches.slice(0, 2)) { await s.click(); await wait(300); }
  check("two channels stand in the room", (await page.$$(".rm-plan:first-child .rm-obj")).length === 2);

  const from = await centre(".rm-plan:first-child .rm-obj > circle:last-of-type"), [mx, my] = await middle(1);
  const px = await page.$eval(".rm-plan:first-child .rm-ring:last-of-type", () => 0) || (await page.$$eval(".rm-plan:first-child circle.rm-ring", (e) => Number(e[e.length - 1].getAttribute("r")))) / 5;
  await page.mouse.move(...from); await page.mouse.down(); await page.mouse.move(mx + 2 * px, my - 1 * px, { steps: 8 }); await page.mouse.up(); await wait(400);
  let p = await where();
  check("it is dragged to where the pointer goes", Math.abs(p[0] - 2) < 0.15 && Math.abs(p[1] - 1) < 0.15, p.join());
  const f = await centre(".rm-plan:nth-child(2) .rm-obj > circle:last-of-type");
  await page.mouse.move(...f); await page.mouse.down(); await page.mouse.move(f[0], f[1] - 40, { steps: 5 }); await page.mouse.up(); await wait(400);
  const up = await where();
  check("the strip below lifts it and leaves the rest", up[2] > 0.3 && Math.abs(up[1] - p[1]) < 0.05, up.join());
  await page.evaluate(() => document.querySelector(".rm-plan .rm-obj").focus());
  await page.keyboard.press("ArrowRight"); await page.keyboard.press("ArrowRight"); await wait(900);
  check("the arrow keys move it too", Math.abs((await where())[0] - up[0] - 0.2) < 0.06, String((await where())[0]));
  await page.keyboard.down("Control"); await page.keyboard.press("z"); await page.keyboard.up("Control"); await wait(400);
  check("and it can be undone in one step", Math.abs((await where())[0] - up[0]) < 0.02);
  await shot("placed"); await access("with a channel chosen");

  await press("^Orbit", ".rm-panel");
  check("an orbit is drawn", (await page.$$eval(".rm-plan:first-child .rm-way", (e) => e[0]?.getAttribute("points").split(" ").length ?? 0)) > 40);
  await shot("orbit");
  await press("^Clear", ".rm-panel");
  check("and can be taken away", !(await page.$(".rm-way")));
  await press("^Draw", ".rm-panel");
  await page.mouse.move(mx - 2 * px, my); await page.mouse.down();
  for (let i = 0; i <= 30; i++) { await page.mouse.move(mx + (-2 + (4 * i) / 30) * px, my - Math.sin((i / 30) * Math.PI) * 2 * px); await wait(12); }
  await page.mouse.up(); await wait(500);
  p = await where();
  check("a path drawn by hand is the path", !!(await page.$(".rm-way")) && Math.abs(p[0] + 2) < 0.2, p.join());
  await shot("drawn");

  const you = await centre(".rm-plan:first-child .rm-you");
  await page.mouse.move(you[0], you[1]); await page.mouse.down(); await page.mouse.move(you[0], you[1] + 50, { steps: 5 }); await page.mouse.up(); await wait(400);
  check("the listener walks", /−0\.\d m ahead|−1\.\d m ahead/.test(await page.$eval(".rm-you", (e) => e.getAttribute("aria-label"))), await page.$eval(".rm-you", (e) => e.getAttribute("aria-label")));
  await shot("listener"); await access("with the listener chosen");
  const list = () => page.$$eval(".rm-kept .pre-use b", (e) => e.map((x) => x.textContent));
  await press("^Keep listener", ".rm-kept"); await press("^Keep room", ".rm-kept");
  check("a place to listen from and the whole room are kept", (await list()).join() === "Listener 1,Room 1", (await list()).join());
  await press("^Back to the middle", ".rm-panel");
  const you2 = () => page.$eval(".rm-you", (e) => e.getAttribute("aria-label"));
  check("  the listener goes back to the middle", / 0\.0 m ahead/.test(await you2()), await you2());
  await press("^Listener 1", ".rm-kept");
  check("  and to the kept place with a click", /−\d\.\d m ahead/.test(await you2()), await you2());
  await press("^Turn$", ".rm-panel");
  check("the room is turned in the listener's lane", await page.$$eval(".rm-panel button", (e) => e.filter((b) => b.textContent.trim() === "Clear").every((b) => !b.disabled)));
  await shot("positions"); await access("with positions kept");
  await press("^Clear", ".rm-panel");
  await press("^3D$", ".rm-bar"); await wait(3500); await shot("3d");
  check("the 3D view draws", !!(await page.$(".rm-scene canvas")));
  const over = await page.evaluate(() => [...document.querySelectorAll(".rm-panel, .rm-list, .rm-bar")].filter((e) => e.scrollWidth > e.clientWidth + 1).map((e) => e.className));
  check("nothing is cut off sideways", over.length === 0, over.join());
  check("no errors", errors.length === 0, errors.join("; "));
} catch (e) { check("the check ran to its end", false, e.message); await shot("error"); }
await browser.close();
process.exit(bad ? 1 : 0);
