// The mixer docked under the timeline: nothing written over anything else, cut off or outside its strip, at one window size and a few dock heights.
//   BASE=http://127.0.0.1:1421 SIZE=1280x720 OUT=<dir> node scripts/dock-check.mjs
import puppeteer from "puppeteer-core";
const BASE = process.env.BASE ?? "http://127.0.0.1:1421", at = process.env.SIZE ?? "1280x720", [w, h] = at.split("x").map(Number);
const browser = await puppeteer.launch({ executablePath: process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe", headless: true, args: ["--no-sandbox"] });
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${at}: ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const page = await browser.newPage();
await page.setViewport({ width: w, height: h, deviceScaleFactor: 1.5 });
for (const dock of [220, 300, 420]) {
  await page.goto(BASE, { waitUntil: "networkidle0" });
  await page.evaluate((d) => { sessionStorage.setItem("vyomdhvani.studio.view", '"arrange"'); sessionStorage.setItem("vyomdhvani.studio.dockMode", '"mixer"'); sessionStorage.setItem("vyomdhvani.studio.dockH", String(d)); }, dock);
  await page.reload({ waitUntil: "networkidle0" });
  await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click()); await wait(600);
  if (!(await page.$(".mx-strip .mx-out"))) { await page.evaluate(() => [...document.querySelectorAll("main button")].find((b) => /import/i.test(b.textContent))?.click()); await wait(1000); }
  const r = await page.evaluate(() => {
    const out = { over: [], outside: [], cut: [], sizes: new Set(), gap: [], shown: [], short: 0 };
    for (const s of document.querySelectorAll(".mx-strip")) {
      const S = s.getBoundingClientRect(), T = [...s.querySelectorAll("svg text")].map((t) => ({ t: t.textContent, r: t.getBoundingClientRect(), f: getComputedStyle(t).fontSize }));
      const scale = T.filter((x) => /^[+−]?(\d+|∞)$/.test(x.t));
      out.shown.push(scale.map((x) => x.t).join(" "));
      for (const x of T) out.sizes.add(x.f);
      scale.forEach((a, i) => scale.slice(i + 1).forEach((b) => { if (a.r.top < b.r.bottom - 2.5 && b.r.top < a.r.bottom - 2.5) out.over.push(`${a.t}/${b.t}`); }));
      for (const e of s.querySelectorAll("button, select, svg text, .mx-meter, .mx-name, .mx-peak, [role=slider]")) { const q = e.getBoundingClientRect(); if (q.width && (q.left < S.left - 0.5 || q.right > S.right + 0.5)) out.outside.push(`${e.className.baseVal ?? e.className}:${e.textContent.slice(0, 8)} ${Math.round(q.left - S.left)}..${Math.round(q.right - S.right)}`); }
      const o = s.querySelector(".mx-out");
      if (o) { const c = document.createElement("canvas").getContext("2d"), g = getComputedStyle(o); c.font = `${g.fontWeight} ${g.fontSize} ${g.fontFamily}`; const need = c.measureText(o.selectedOptions[0].textContent).width, have = o.clientWidth - parseFloat(g.paddingLeft) - parseFloat(g.paddingRight); if (need > have) out.cut.push(`${o.selectedOptions[0].textContent} ${need.toFixed(0)}>${have.toFixed(0)}`); }
      const f = s.querySelector(".mx-fader").getBoundingClientRect(), p = s.querySelector(".mx-fader").previousElementSibling.getBoundingClientRect();
      out.gap.push(Math.round(f.top - p.bottom)); out.short = Math.max(out.short, Math.round(s.getBoundingClientRect().bottom - s.closest(".mx-scroll").getBoundingClientRect().bottom));
    }
    const names = [...document.querySelectorAll(".mx-name > span:not(.num):not(.grp-tags)")].map((e) => { const g = getComputedStyle(e); return `${g.fontSize}/${g.fontWeight}`; });
    return { ...out, sizes: [...out.sizes], names: [...new Set(names)] };
  });
  check(`dock ${dock}: no number is over another`, r.over.length === 0, [...new Set(r.over)].join(" "));
  check(`dock ${dock}: everything is inside its strip`, r.outside.length === 0, [...new Set(r.outside)].slice(0, 6).join("; "));
  check(`dock ${dock}: the output is written whole`, r.cut.length === 0, r.cut[0] ?? "");
  check(`dock ${dock}: the names are one size`, r.names.length === 1, r.names.join());
  check(`dock ${dock}: 0 dB is marked`, r.shown.every((x) => x.split(" ").includes("0")), `${r.shown[0]}; text ${r.sizes}; gap over the fader ${r.gap[0]}, past the dock ${r.short}`);
  if (process.env.OUT) await (await page.$(".mx-scroll")).screenshot({ path: `${process.env.OUT}/dock-${w}-${dock}.png` });
}
await browser.close();
process.exit(bad ? 1 : 0);
