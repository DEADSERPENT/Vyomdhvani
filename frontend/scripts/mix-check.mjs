// The full-size mixer in the preview: rows line up, nothing is cut off, the master stays in sight, every control reaches the session.
//   BASE=http://127.0.0.1:1421 OUT=<dir> node scripts/mix-check.mjs   (SIZE=1659 runs one window width, so the four can run at once)
import fs from "node:fs";
import { createRequire } from "node:module";
import puppeteer from "puppeteer-core";
const axe = fs.readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");
const BASE = process.env.BASE ?? "http://127.0.0.1:1421";
const browser = await puppeteer.launch({ executablePath: process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe", headless: true, args: ["--no-sandbox"] });
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
for (const [w, h] of [[1100, 620], [1280, 680], [1659, 960], [2560, 1300]].filter((x) => !process.env.SIZE || String(x[0]) === process.env.SIZE)) {
  const page = await browser.newPage();
  const errors = [], at = `${w}x${h}`;
  page.on("pageerror", (e) => errors.push(e.message));
  await page.setViewport({ width: w, height: h });
  await page.goto(BASE, { waitUntil: "networkidle0" });
  await page.evaluate(() => { sessionStorage.removeItem("vyomdhvani.studio.view"); [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click(); });
  await wait(700);
  if (!(await page.$(".mx-fx"))) { await page.evaluate(() => [...document.querySelectorAll("main button")].find((b) => /import/i.test(b.textContent))?.click()); await wait(1200); }
  await page.keyboard.press("F3"); await page.waitForSelector(".ms", { timeout: 5000 }).catch(() => {}); await wait(300);
  await page.click('button[aria-label="Add a bus"]'); await wait(150);
  const menu = await page.evaluate(() => { const m = document.querySelector(".bus-menu"), r = m.getBoundingClientRect(); return { n: m.querySelectorAll("[role=menuitem]").length, in: r.left >= 0 && r.right <= innerWidth && r.bottom <= innerHeight, top: m.contains(document.elementFromPoint(r.left + 20, r.bottom - 20)) }; });
  check(`${at}: the bus menu is whole and on top`, menu.n === 4 && menu.in && menu.top, JSON.stringify(menu));
  if (process.env.OUT && w === 1659) await page.screenshot({ path: `${process.env.OUT}/bus-menu.png` });
  await page.keyboard.press("ArrowDown"); await page.keyboard.press("Enter"); await wait(250);
  check(`${at}: F3 opens the mixer`, !!(await page.$(".ms")));
  const look = await page.evaluate(() => {
    const R = (e) => e.getBoundingClientRect();
    const ch = [...document.querySelectorAll(".ms-ch")], ref = [...ch[0].children].map((e) => Math.round(R(e).top));
    const off = ch.filter((c) => [...c.children].some((e, i) => Math.abs(Math.round(R(e).top) - ref[i]) > 1)).length;
    const cut = [];
    for (const c of ch) for (const e of c.querySelectorAll("button, select, [role=slider], .ms-send, .mx-meter")) { const q = R(e), p = R(e.closest(".ms-cell, .ms-level")); if (e.closest(".ms-sends") && e.closest(".ms-sends").scrollHeight > e.closest(".ms-sends").clientHeight) continue; if (q.width && (q.left < p.left - 1 || q.right > p.right + 1 || q.top < p.top - 2 || q.bottom > p.bottom + 1)) cut.push(`${c.getAttribute("aria-label")}: ${e.getAttribute("aria-label") ?? e.className} ${Math.round(q.left - p.left)},${Math.round(q.top - p.top)},${Math.round(q.right - p.right)},${Math.round(q.bottom - p.bottom)}`); }
    const m = R(document.querySelector('.ms-ch[data-kind="master"]')), b = document.querySelector(".ms-body");
    return { n: ch.length, off, cut, master: m.right <= innerWidth && m.left > 0, scrollY: b.scrollHeight - b.clientHeight, bridge: document.querySelectorAll(".ms-bcell").length, visible: Math.round(R(document.querySelector('.ms-ch[data-kind="master"] .ms-max')).bottom) <= innerHeight, fader: Math.round(R(document.querySelector(".ms-ch .fader-face")).height) };
  });
  const ret = await page.evaluate(() => { const c = document.querySelector('.ms-ch[data-kind="bus"]'); return [c.getAttribute("aria-label"), [...c.querySelectorAll('.ms-ins [data-on="true"]')].length > 0]; });
  check(`${at}: the menu gives a reverb return, working at once`, ret[0] === "Reverb" && ret[1], ret.join(" "));
  check(`${at}: the rows of every channel line up`, look.off === 0, `${look.n} channels`);
  check(`${at}: nothing is cut off in a strip`, look.cut.length === 0, look.cut.slice(0, 4).join("; ") || `faders ${look.fader} px, scrolls ${look.scrollY}`);
  check(`${at}: the master is in sight, its whole fader with it`, look.master && (look.visible || h < 640), `scrolls ${look.scrollY}`);
  check(`${at}: the bridge has every channel`, look.bridge === look.n);
  // controls
  const first = '.ms-ch[data-kind="audio"]';
  for (const n of ["Gate", "EQ", "Compressor", "Limiter"]) { await page.click(`${first} button[aria-label^="${n} of"]`); await wait(120); }
  await page.click(`${first} button[aria-label^="Mute"]`); await wait(150);
  await page.focus(`${first} .fader-face`); await page.keyboard.press("ArrowDown"); await page.keyboard.press("ArrowDown"); await wait(500);
  const roomy = await page.evaluate(() => document.querySelector(".ms").dataset.roomy === "true");
  if (roomy) { await page.focus(`${first} .ms-send input`); for (let i = 0; i < 4; i++) await page.keyboard.press("PageUp"); await wait(500); }
  const got = await page.evaluate((f) => { const c = document.querySelector(f); return { ins: c.querySelectorAll('.ms-ins [aria-pressed="true"]').length, mute: c.dataset.muted, db: c.querySelector(".fader-face").getAttribute("aria-valuenow"), send: c.querySelector(".ms-send")?.dataset.on }; }, first);
  check(`${at}: inserts, mute, fader${roomy ? " and send" : ""} reach the session`, got.ins === 4 && got.mute === "true" && got.db === "-1" && (!roomy || got.send === "true"), JSON.stringify(got));
  await page.click(`${first} button[aria-label^="Mute"]`); await wait(150);
  // meters move while it plays
  await page.evaluate(() => document.querySelector('button[aria-label="Play"]')?.click()); await wait(900);
  const lit = await page.evaluate(() => [...document.querySelectorAll(".ms-bcell .mx-meter")].filter((e) => parseFloat(e.style.getPropertyValue("--lvl")) > 1).length);
  check(`${at}: the bridge moves while it plays`, lit > 2, `${lit} ladders lit`);
  if (process.env.OUT) await page.screenshot({ path: `${process.env.OUT}/mix-${w}.png` });
  if (w === 1100 || w === 1659) {
    await page.evaluate(() => document.querySelector('button[aria-label="Pause"]')?.click());
    await page.evaluate(axe);
    const v = await page.evaluate(async () => (await window.axe.run(document.querySelector(".ms"))).violations.map((x) => `${x.id} (${x.impact}): ${x.nodes.slice(0, 2).map((n) => n.html.slice(0, 120)).join(" | ")}`));
    check(`${at}: accessibility rules`, v.length === 0, v.join("; "));
  }
  await page.keyboard.press("F3"); await wait(300);
  check(`${at}: F3 goes back to the timeline`, !!(await page.$("[data-testid=timeline]")) && !(await page.$(".ms")));
  check(`${at}: no errors`, errors.length === 0, errors[0] ?? "");
  await page.close();
}
await browser.close();
process.exit(bad ? 1 : 0);
