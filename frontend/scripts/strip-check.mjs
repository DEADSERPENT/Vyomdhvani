// The channel strip in the preview: opens from the mixer, every control fits, a change reaches the session as one edit, Escape closes it.
//   BASE=http://127.0.0.1:1421 OUT=<dir> node scripts/strip-check.mjs   (SIZE=1659 runs one window width, so the three can run at once)
import puppeteer from "puppeteer-core";
const BASE = process.env.BASE ?? "http://127.0.0.1:1421";
const browser = await puppeteer.launch({ executablePath: process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe", headless: true, args: ["--no-sandbox"] });
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
for (const [w, h] of [[1280, 680], [1659, 960], [2560, 1300]].filter((x) => !process.env.SIZE || String(x[0]) === process.env.SIZE)) {
  const page = await browser.newPage();
  const errors = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await page.setViewport({ width: w, height: h });
  await page.goto(BASE, { waitUntil: "networkidle0" });
  await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click());
  await wait(700);
  if (!(await page.$(".mx-fx"))) {
    await page.evaluate(() => [...document.querySelectorAll("main button")].find((b) => /import/i.test(b.textContent))?.click());
    await wait(1200);
  }
  const keys = await page.$$(".mx-fx");
  check(`${w}x${h}: every strip has its key`, keys.length >= 2, `${keys.length}`);
  if (!keys.length) { if (process.env.OUT) await page.screenshot({ path: `${process.env.OUT}/strip-${w}.png` }); continue; }
  const clipped = await page.evaluate(() => [...document.querySelectorAll(".mx-strip")].filter((s) => s.scrollWidth > s.clientWidth + 1).length);
  const which = await page.evaluate(() => [...document.querySelectorAll(".mx-strip")].filter((s) => s.scrollWidth > s.clientWidth + 1).map((s) => `${s.className} ${s.scrollWidth}>${s.clientWidth}: ${[...s.querySelectorAll("*")].filter((e) => e.getBoundingClientRect().right > s.getBoundingClientRect().right).map((e) => e.className).join("|")}`).join("; "));
  check(`${w}x${h}: the keys fit their strips`, clipped === 0, which);
  await keys[0].click();
  await wait(300);
  const fit = await page.evaluate(() => {
    const p = document.querySelector(".cs-panel"); const r = p.getBoundingClientRect();
    const out = [...p.querySelectorAll("button, [role=slider], .cs-sec")].filter((e) => { const q = e.getBoundingClientRect(); return q.right > r.right + 1 || q.left < r.left - 1 || q.bottom > innerHeight || q.top < 0; }).length;
    return { size: `${Math.round(r.width)} x ${Math.round(r.height)}`, inside: r.left >= 0 && r.right <= innerWidth && r.top >= 0 && r.bottom <= innerHeight, scroll: p.scrollHeight > p.clientHeight + 1 || p.scrollWidth > p.clientWidth + 1, out, sliders: p.querySelectorAll("[role=slider]").length };
  });
  check(`${w}x${h}: the panel fits with nothing cut off`, fit.inside && !fit.scroll && fit.out === 0, `${fit.size}, ${fit.sliders} knobs, ${fit.out} outside${fit.scroll ? ", scrolls" : ""}`);
  for (const n of ["Gate", "EQ", "Compressor", "Delay", "Reverb", "Limiter"]) await page.click(`.cs-panel button[aria-label^="${n} "]`);
  await page.focus('.cs-panel section[aria-label="Compressor"] [role=slider]');
  for (let i = 0; i < 6; i++) await page.keyboard.press("ArrowDown");
  await page.evaluate(() => [...document.querySelectorAll('.cs-notes button')].find((b) => b.textContent === '1/8D').click());
  await wait(500);
  const after = await page.evaluate(() => ({ on: document.querySelectorAll('.cs-panel [role=switch][aria-checked=true]').length, lit: document.querySelector(".mx-fx").dataset.on, comp: document.querySelector('.cs-panel section[aria-label="Compressor"] [role=slider]').getAttribute("aria-valuenow"), time: document.querySelector('.cs-panel section[aria-label="Delay"] [role=slider]').getAttribute("aria-valuenow") }));
  check(`${w}x${h}: six quick switches, a knob and a note length all stick`, after.on === 6 && after.time === "375" && after.lit === "true" && Number(after.comp) < -18, JSON.stringify(after));
  if (process.env.OUT) await page.screenshot({ path: `${process.env.OUT}/strip-${w}.png` });
  await page.keyboard.press("Escape");
  await wait(150);
  check(`${w}x${h}: Escape closes it`, !(await page.$(".cs-panel")));
  check(`${w}x${h}: no errors`, errors.length === 0, errors[0] ?? "");
  await page.close();
}
await browser.close();
process.exit(bad ? 1 : 0);
