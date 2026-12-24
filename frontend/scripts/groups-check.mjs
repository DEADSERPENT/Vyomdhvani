// Groups in the preview: making a bus group, a VCA and a link from the panel, their strips and marks, at one window size.
//   BASE=http://127.0.0.1:1421 SIZE=1659x960 OUT=<dir> node scripts/groups-check.mjs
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
const shot = (n) => process.env.OUT && page.screenshot({ path: `${process.env.OUT}/groups-${w}-${n}.png` });
const rules = async (sel, name) => {
  await page.evaluate(axe);
  const v = await page.evaluate(async (sel) => (await window.axe.run(document.querySelector(sel))).violations.map((x) => `${x.id} (${x.impact}): ${x.nodes.slice(0, 2).map((n) => n.html.slice(0, 120)).join(" | ")}`), sel);
  check(`accessibility rules, ${name}`, v.length === 0, v.join("; "));
};
try {
  await page.setViewport({ width: w, height: h });
  await page.goto(BASE, { waitUntil: "networkidle0" });
  await page.evaluate(() => { sessionStorage.removeItem("vyomdhvani.studio.view"); [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click(); });
  await wait(700);
  if (!(await page.$(".mx-fx"))) { await page.evaluate(() => [...document.querySelectorAll("main button")].find((b) => /import/i.test(b.textContent))?.click()); await wait(1200); }
  await page.keyboard.press("F3"); await page.waitForSelector(".ms"); await wait(300);
  while ((await page.$$('.ms-ch[data-kind="audio"]')).length < 3) { await page.click('button[aria-label="Add a track"]'); await wait(200); }
  const group = async (kind, picks) => {
    await page.click('button[aria-label="Group channels"]'); await page.waitForSelector(".grp-pop");
    const rows = await page.$$(".grp-pop .grp-row");
    for (const i of picks) await rows[i].click();
    await wait(120);
    const p = await page.evaluate(() => { const r = document.querySelector(".grp-pop").getBoundingClientRect(), q = document.querySelector(".grp-kinds").getBoundingClientRect(); return { in: r.left >= 0 && r.right <= innerWidth && r.top >= 0 && r.bottom <= innerHeight && q.bottom <= r.bottom + 1, off: [...document.querySelectorAll(".grp-kinds button")].map((b) => b.disabled) }; });
    if (kind === "VCA") { await shot("panel"); await rules(".grp-pop", "the panel"); }
    await page.evaluate((k) => [...document.querySelectorAll(".grp-kinds button")].find((b) => b.querySelector("b").textContent === k).click(), kind); await wait(300);
    return p;
  };
  const p = await group("Group bus", [0, 1]);
  check("the panel is whole and offers all three", p.in && p.off.every((x) => !x), JSON.stringify(p));
  const outs = () => page.evaluate(() => [...document.querySelectorAll('.ms-ch[data-kind="audio"] .mx-out')].map((e) => e.selectedOptions[0].textContent));
  check("a group bus takes the picked tracks", (await outs()).slice(0, 3).join() === "Group 1,Group 1,Master", (await outs()).join());
  await group("VCA", [0, 2]);
  await group("Link", [0, 1]);
  const look = await page.evaluate(() => {
    const R = (e) => e.getBoundingClientRect(), ch = [...document.querySelectorAll(".ms-ch")], ref = [...ch[0].children].map((e) => Math.round(R(e).top));
    const v = document.querySelector('.ms-ch[data-kind="vca"]');
    const cut = ch.flatMap((c) => [...c.querySelectorAll("button, [role=slider]")].filter((e) => { if (e.closest(".ms-sends")) return false; const q = R(e), b = R(e.closest(".ms-cell, .ms-level")); return q.width && (q.left < b.left - 1 || q.right > b.right + 1 || q.top < b.top - 2 || q.bottom > b.bottom + 1); }).map((e) => `${c.getAttribute("aria-label")}: ${e.getAttribute("aria-label") ?? e.className}`));
    return { off: ch.filter((c) => [...c.children].some((e, i) => Math.abs(Math.round(R(e).top) - ref[i]) > 1)).length, cut, tags: [...document.querySelectorAll(".ms-ch .grp-tag")].map((e) => e.textContent).join(), names: [...v.querySelectorAll(".grp-names span")].length };
  });
  check("the VCA strip sits on the rows of the others", look.off === 0 && look.names === 2);
  check("nothing is cut off", look.cut.length === 0, look.cut.slice(0, 4).join("; "));
  check("each channel shows the groups it is in", look.tags === "V1,L1,L1,V1", look.tags);
  const db = (sel) => page.evaluate((s) => Number(document.querySelector(`${s} .fader-face`).getAttribute("aria-valuenow")), sel);
  const nth = (i) => `.ms-ch[data-channel]:nth-child(${i})`;
  await page.focus('.ms-ch[data-kind="vca"] .fader-face'); for (let i = 0; i < 4; i++) await page.keyboard.press("ArrowDown"); await wait(500);
  check("the VCA fader moves and the channels' own faders stay", (await db('.ms-ch[data-kind="vca"]')) === -2 && (await db(nth(1))) === 0);
  await page.focus(`${nth(2)} .fader-face`); for (let i = 0; i < 6; i++) await page.keyboard.press("ArrowDown"); await wait(500);
  check("a linked fader takes the other with it, not the third", (await db(nth(1))) === -3 && (await db(nth(2))) === -3 && (await db(nth(3))) === 0);
  await page.click(`${nth(1)} button[aria-label^="Mute"]`); await wait(200);
  check("a linked mute too", (await page.evaluate(() => [...document.querySelectorAll('.ms-ch[data-kind="audio"]')].slice(0, 3).map((e) => e.dataset.muted).join())) === "true,true,false");
  await shot("strips");
  await rules(".ms", "the mixer");
  await page.evaluate(() => [...document.querySelectorAll(".ms-ch .grp-tag")].find((e) => e.textContent === "L1").click()); await page.waitForSelector(".grp-links"); await wait(100);
  await page.evaluate(() => [...document.querySelectorAll(".grp-links button")].find((b) => b.textContent === "Mute").click()); await wait(200);
  await shot("link");
  await rules(".grp-pop", "the link's panel");
  await page.keyboard.press("Escape"); await wait(150);
  check("Escape closes the panel", !(await page.$(".grp-pop")));
  await page.click(`${nth(1)} button[aria-label^="Mute"]`); await wait(200);
  check("with mute no longer linked, only the one changes", (await page.evaluate(() => [...document.querySelectorAll('.ms-ch[data-kind="audio"]')].slice(0, 3).map((e) => e.dataset.muted).join())) === "false,true,false");
  await page.click('.ms-ch[data-kind="vca"] button[aria-label^="Remove VCA"]'); await wait(250);
  check("removing the VCA hands its level over", !(await page.$('.ms-ch[data-kind="vca"]')) && (await db(nth(1))) === -5 && (await db(nth(3))) === -2);
  await page.keyboard.down("Control"); await page.keyboard.press("z"); await page.keyboard.up("Control"); await wait(300);
  check("one undo brings it back", !!(await page.$('.ms-ch[data-kind="vca"]')) && (await db(nth(1))) === -3);
  // the docked mixer has them as well
  await page.keyboard.press("F3"); await wait(400);
  await page.evaluate(() => [...document.querySelectorAll("button, [role=radio]")].find((b) => b.textContent.trim() === "Mixer" && b.closest('[role="radiogroup"], .seg, [data-seg]'))?.click()); await wait(400);
  const dock = await page.evaluate(() => { const s = document.querySelector(".mx-strip[data-group]"); if (!s) return null; const r = s.getBoundingClientRect(), over = [...s.querySelectorAll("button, [role=slider]")].filter((e) => { const q = e.getBoundingClientRect(); return q.left < r.left - 1 || q.right > r.right + 1; }).length; const cut = [...document.querySelectorAll(".mx-strip .grp-tag")].filter((e) => e.getBoundingClientRect().right > e.closest(".mx-strip").getBoundingClientRect().right - 2).length; const tops = new Set([...document.querySelectorAll(".mx-strip .fader-face")].map((e) => Math.round(e.getBoundingClientRect().top / 2))).size; return { tags: document.querySelectorAll(".mx-strip .grp-tag").length, over, cut, tops }; });
  check("the docked mixer shows the VCA and the marks", dock?.tags === 4 && dock.over === 0 && dock.cut === 0 && dock.tops === 1, JSON.stringify(dock));
  await shot("dock");
  check("no errors", errors.length === 0, errors[0] ?? "");
} catch (e) { check("the run finished", false, String(e?.message ?? e)); }
await browser.close();
process.exit(bad ? 1 : 0);
