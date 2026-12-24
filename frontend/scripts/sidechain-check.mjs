// The sidechain in the preview: the key lists of a strip, choosing one, its mark in the mixer, and letting go when the key track is deleted, at one window size.
//   BASE=http://127.0.0.1:1421 SIZE=1659x960 OUT=<dir> node scripts/sidechain-check.mjs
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
const shot = (n) => process.env.OUT && page.screenshot({ path: `${process.env.OUT}/sidechain-${w}-${n}.png` });
const KEY = 'select[aria-label="Compressor key"]';
const open = async (i) => { await (await page.$$(".ms-ch[data-kind=audio]"))[i].$$eval("button", (b) => b.find((x) => /strip/i.test(x.title) || /strip/i.test(x.getAttribute("aria-label") ?? "")).click()); await page.waitForSelector(".cs-panel"); await wait(200); };
const shut = async () => { await page.keyboard.press("Escape"); await wait(200); };
const offered = (sel) => page.$eval(sel, (e) => [...e.options].map((o) => o.textContent));
try {
  await page.setViewport({ width: w, height: h });
  await page.goto(BASE, { waitUntil: "networkidle0" });
  await page.evaluate(() => { sessionStorage.removeItem("vyomdhvani.studio.view"); [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click(); });
  await wait(700);
  if (!(await page.$(".mx-fx"))) { await page.evaluate(() => [...document.querySelectorAll("main button")].find((b) => /import/i.test(b.textContent))?.click()); await wait(1200); }
  await page.keyboard.press("F3"); await page.waitForSelector(".ms"); await wait(300);
  while ((await page.$$(".ms-ch[data-kind=audio]")).length < 3) { await page.click('button[aria-label="Add a track"]'); await wait(200); }
  const names = await page.$$eval(".ms-ch[data-kind=audio]", (e) => e.map((x) => x.getAttribute("aria-label")));
  await open(1);
  const list = await offered(KEY);
  check("the list offers its own signal and every other track", list[0] === "Own signal" && list.includes(names[0]) && list.includes(names[2]) && !list.includes(names[1]) && !list.includes("Master"), list.join());
  await page.click('.cs-panel button[aria-label^="Compressor "]');
  await page.select(KEY, await page.$eval(KEY, (e) => e.options[1].value)); await wait(500);
  const fit = await page.evaluate(() => {
    const p = document.querySelector(".cs-panel"), r = p.getBoundingClientRect(), over = [];
    for (const s of p.querySelectorAll(".cs-sec")) { const q = s.getBoundingClientRect(); if (s.scrollWidth > s.clientWidth + 1 || q.right > r.right + 1) over.push(s.getAttribute("aria-label")); const c = [...s.querySelector(".cs-head").children].map((e) => e.getBoundingClientRect()).filter((e) => e.width); for (let i = 1; i < c.length; i++) if (c[i].left < c[i - 1].right - 1) over.push(`${s.getAttribute("aria-label")} head`); }
    return { over, size: `${Math.round(r.width)} x ${Math.round(r.height)}`, in: r.left >= 0 && r.right <= innerWidth && r.top >= 0 && r.bottom <= innerHeight && (innerWidth < 1240 || p.scrollHeight <= p.clientHeight + 1) };
  });
  // on a narrow window its rows wrap and it scrolls
  check("the panel still fits, with nothing over anything else", fit.in && fit.over.length === 0, JSON.stringify(fit));
  await page.evaluate(axe);
  const v = await page.evaluate(async () => (await window.axe.run(document.querySelector(".cs-panel"))).violations.map((x) => `${x.id} (${x.impact}): ${x.nodes.slice(0, 2).map((n) => n.html.slice(0, 120)).join(" | ")}`));
  check("accessibility rules, the panel", v.length === 0, v.join("; "));
  await shot("panel");
  await shut();
  const said = await page.evaluate(() => [...document.querySelectorAll(".ms-ch[data-kind=audio]")][1].querySelector('button[aria-label^="Compressor of"]').title);
  check("the mixer says what keys it", said.includes(`keyed by ${names[0]}`), said);
  // the read-out beside the name is filled only while it plays
  await page.click('button[aria-label="Play"]'); await wait(700);
  const readout = await page.evaluate(() => [...document.querySelectorAll(".ms-in-name .num")].map((e) => e.textContent).join(""));
  if (await page.$('.ms-ins[data-roomy="true"]')) check("the row shows how far it is turned down", readout.includes("dB"), readout);
  const rows = await page.evaluate(() => [...document.querySelectorAll(".ms-ch[data-kind=audio]")].map((c) => [...c.querySelectorAll(".ms-in")].map((e) => Math.round(e.getBoundingClientRect().height)).join()));
  check("and marks it, with every row in line while it works", (await page.$$(".ms-keyed")).length === 1 && new Set(rows).size === 1, rows.join(" | "));
  await shot("mixer");
  await open(0);
  check("the key itself cannot be keyed by what it keys", !(await offered(KEY)).includes(names[1]), (await offered(KEY)).join());
  await shut();
  await open(1);
  await page.select(KEY, ""); await wait(400);
  check("back to its own signal", (await page.$eval(KEY, (e) => e.value)) === "" && !(await page.$('.cs-key[data-on="true"]')));
  await shut();
  check("no errors", errors.length === 0, errors[0] ?? "");
} catch (e) { check("the run finished", false, String(e?.message ?? e)); }
await browser.close();
process.exit(bad ? 1 : 0);
