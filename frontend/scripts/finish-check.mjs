// Channel presets, mixer scenes, the downmix and the decoder in the preview, at one window size.
//   BASE=http://127.0.0.1:1421 SIZE=1659x960 OUT=<dir> node scripts/finish-check.mjs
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
const shot = (n) => process.env.OUT && page.screenshot({ path: `${process.env.OUT}/finish-${w}-${n}.png` });
const rules = async (sel, name) => {
  await page.evaluate(axe);
  const v = await page.evaluate(async (sel) => (await window.axe.run(document.querySelector(sel))).violations.map((x) => `${x.id} (${x.impact}): ${x.nodes.slice(0, 2).map((n) => n.html.slice(0, 140)).join(" | ")}`), sel);
  check(`accessibility rules, ${name}`, v.length === 0, v.join("; "));
};
const inside = (sel) => page.evaluate((s) => { const r = document.querySelector(s).getBoundingClientRect(); return r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight; }, sel);
const press = (sel, text) => page.evaluate((s, t) => { const b = [...document.querySelectorAll(s)].find((x) => (x.querySelector("b")?.textContent ?? x.textContent).trim() === t); b?.click(); return !!b; }, sel, text);
const state = (f) => page.evaluate(async (f) => { const m = await import("/src/lib/store.ts"); return new Function("s", `return ${f}`)(m.store.get()); }, f);
const nav = async (n) => { await page.evaluate((n) => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith(n))?.click(), n); await wait(600); };
try {
  await page.setViewport({ width: w, height: h });
  await page.goto(BASE, { waitUntil: "networkidle0" });
  await page.evaluate(() => sessionStorage.removeItem("vyomdhvani.studio.view"));
  await nav("02");
  if (!(await page.$(".mx-fx"))) { await page.evaluate(() => [...document.querySelectorAll("main button")].find((b) => /import/i.test(b.textContent))?.click()); await wait(1200); }
  await page.keyboard.press("F3"); await page.waitForSelector(".ms"); await wait(300);

  // ---- presets
  const openStrip = () => page.evaluate(() => [...document.querySelector(".ms-ch[data-kind=audio]").querySelectorAll("button")].find((x) => /strip/i.test(x.title) || /strip/i.test(x.getAttribute("aria-label") ?? "")).click());
  await openStrip(); await page.waitForSelector(".cs-panel"); await wait(200);
  await press(".cs-title button", "Presets"); await page.waitForSelector(".grp-pop"); await wait(200);
  check("the presets open whole", await inside(".grp-pop") && (await page.$$(".pre-use")).length === 11, `${(await page.$$(".pre-use")).length}`);
  await shot("presets"); await rules(".grp-pop", "the presets");
  await press(".pre-use", "Kick"); await wait(400);
  const strip = () => state("JSON.stringify(s.studio.tracks[0].strip)").then(JSON.parse);
  let s = await strip();
  check("a preset sets the whole strip", s.gate.enabled && s.eq.enabled && s.comp.enabled && s.eq.bands[1].gainDb === -5 && !(await page.$(".grp-pop")));
  const keep = async (name) => { await press(".cs-title button", "Presets"); await page.waitForSelector(".pre-keep input"); await wait(200); await page.type(".pre-keep input", name); await page.click(".pre-keep button"); await wait(300); };
  await keep("My kick");
  check("the strip is kept under a name", await page.evaluate(() => [...document.querySelectorAll(".pre-head")][0].textContent === "Yours" && [...document.querySelectorAll(".pre-use b")][0].textContent === "My kick"));
  await page.type(".pre-keep input", "my KICK"); await page.click(".pre-keep button"); await wait(200);
  check("a name in use asks before it is replaced", (await page.$eval(".pre-keep button", (b) => b.textContent)) === "Replace it");
  await page.keyboard.press("Escape"); await wait(200);
  check("Escape closes the presets and leaves the strip open", !(await page.$(".grp-pop")) && !!(await page.$(".cs-panel")));
  await press(".cs-title button", "Reset strip"); await wait(400);
  await press(".cs-title button", "Presets"); await page.waitForSelector(".grp-pop"); await wait(200);
  await press(".pre-use", "My kick"); await wait(400);
  check("and comes back as it was", JSON.stringify(await strip()) === JSON.stringify(s));
  await press(".cs-title button", "Presets"); await page.waitForSelector(".grp-pop"); await wait(200);
  await page.click('button[aria-label="Delete preset My kick"]'); await wait(300);
  check("a preset can be deleted", (await page.$$(".pre-use")).length === 11);
  await page.keyboard.press("Escape"); await wait(100); await page.keyboard.press("Escape"); await wait(200);
  check("Escape again closes the strip", !(await page.$(".cs-panel")));

  // ---- scenes
  const scenes = async () => { if (!(await page.$(".grp-pop"))) await page.click('button[aria-label="Mixer scenes"]'); await page.waitForSelector(".grp-pop"); await wait(150); };
  await scenes();
  check("the scenes open whole", await inside(".grp-pop"));
  await page.type(".pre-keep input", "Verse"); await page.click(".pre-keep button"); await wait(300);
  await page.click(".pre-keep button"); await wait(300);
  const list = () => page.evaluate(() => [...document.querySelectorAll(".pre-row")].map((r) => `${r.querySelector("b")?.textContent}:${r.dataset.on}`).join());
  check("scenes are kept, with a name of their own when none is given", (await list()) === "Verse:true,Scene 1:true", await list());
  const face = ".ms-ch[data-kind=audio] .fader-face", level = () => page.$eval(face, (e) => Number(e.getAttribute("aria-valuenow")));
  await page.keyboard.press("Escape"); await page.focus(face); for (let i = 0; i < 6; i++) await page.keyboard.press("ArrowDown"); await wait(500);
  await scenes();
  check("a moved fader leaves both", (await list()) === "Verse:false,Scene 1:false", await list());
  await page.click('button[aria-label="Keep the mixer in Scene 1"]'); await wait(300);
  await shot("scenes"); await rules(".grp-pop", "the scenes");
  await press(".pre-use", "Verse"); await wait(400);
  check("a scene brings the fader back", (await level()) === 0 && (await list()) === "Verse:true,Scene 1:false", `${await level()} ${await list()}`);
  await press(".pre-use", "Scene 1"); await wait(400);
  check("and the other one too", (await level()) === -3, `${await level()}`);
  await page.click('button[aria-label="Rename Verse"]'); await wait(100);
  await page.keyboard.down("Control"); await page.keyboard.press("a"); await page.keyboard.up("Control"); await page.keyboard.type("Intro"); await page.keyboard.press("Enter"); await wait(300);
  await page.click('button[aria-label="Delete scene Scene 1"]'); await wait(300);
  check("rename and delete", (await list()) === "Intro:false", await list());
  await page.keyboard.press("Escape"); await wait(150);
  const bar = await page.evaluate(() => { const b = document.querySelector('button[aria-label="Mixer scenes"]'), all = [...b.parentElement.children].map((e) => e.getBoundingClientRect()).filter((r) => r.width); return { over: all.some((r, i) => i && r.left < all[i - 1].right - 1), right: Math.max(...all.map((r) => r.right)) <= innerWidth, up: b.closest("header, .panel, div").getBoundingClientRect().width > 0, page: document.documentElement.scrollWidth <= innerWidth }; });
  check("the toolbar has room for it", !bar.over && bar.right && bar.page, JSON.stringify(bar));
  await shot("toolbar");
  await page.keyboard.press("F3");

  // ---- the decoder and the downmix
  await page.evaluate(async () => { const m = await import("/src/lib/store.ts"); await m.actions.replaceMode({ ...m.DEFAULT_MODES.upmix }); });
  await nav("01"); await wait(500);
  await page.evaluate(() => [...document.querySelectorAll("button, [role=radio]")].find((b) => b.textContent.trim() === "Matrix Lt/Rt").click()); await wait(300);
  check("the decoder is chosen", (await state("s.mode.decode")) === "matrix" && (await state("s.mode.profile")) === "clean");
  await shot("decode"); await rules("main", "the upmix");
  const six = () => page.evaluate(async () => { const m = await import("/src/lib/store.ts"); const s = m.store.get(); m.store.set({ track: { ...(s.track ?? { path: "C:\\five.wav", name: "five.wav", codec: "WAV", sampleRate: 48000, bits: 24, durationSecs: 60, outputRate: 48000 }), channels: 6, layout: "5.1", outputLayout: s.mode.kind === "upmix" ? "5.1" : "stereo" } }); });
  await six(); await wait(300);
  const has = (t) => page.evaluate((t) => [...document.querySelectorAll("main .label")].some((e) => e.textContent.trim() === t), t);
  check("a 5.1 source has the downmix in place of the upmix knobs", (await has("Downmix")) && !(await has("Surround from")));
  await shot("convert");
  await page.evaluate(async () => { const m = await import("/src/lib/store.ts"); await m.actions.replaceMode({ kind: "bypass" }); }); await six(); await wait(400);
  const K = '[role=group][aria-label="Downmix"] [role=slider]';
  const names = await page.$$eval(K, (e) => e.map((x) => `${x.getAttribute("aria-label")} ${x.getAttribute("aria-valuetext") ?? x.getAttribute("aria-valuenow")}`).join());
  check("Original offers the levels of the fold", (await page.$$(K)).length === 3, names);
  await (await page.$(K)).focus(); await page.keyboard.press("ArrowDown"); await wait(300);
  const d = await state("s.params.downmix");
  check("a knob changes it", d.centreDb < -3 && d.surroundDb === -3 && d.lfeDb === -60 && d.headroom, JSON.stringify(d));
  await shot("downmix"); await rules("main", "Original with a 5.1 file");
  const cut = await page.evaluate(() => [...document.querySelectorAll('[aria-label="Downmix"] *')].filter((e) => { const r = e.getBoundingClientRect(), p = e.closest(".panel")?.getBoundingClientRect(); return p && r.width && (r.right > p.right + 1 || r.left < p.left - 1); }).length);
  check("nothing in it is cut off", cut === 0, `${cut}`);
  // ---- a stereo render of it
  await page.evaluate(async () => { const m = await import("/src/lib/store.ts"); m.actions.addRender("stereo"); });
  await nav("07");

  const ex = await page.evaluate(() => ({ row: [...document.querySelectorAll('ul[aria-label="Renders"] li')].map((e) => e.innerText.replace(/\s+/g, " ")).join(" | "), mix: !!document.querySelector('[role=group][aria-label="Downmix"]'), text: document.querySelector("main").innerText }));
  check("Export writes it as stereo, with the levels beside it", /Stereo render .* 2 channels/.test(ex.row) && ex.mix && /Speaker layout: stereo/i.test(ex.text), ex.row);
  await shot("export"); await rules("main", "Export");
  check("no errors", errors.length === 0, errors[0] ?? "");
} catch (e) { check("the run finished", false, String(e?.stack ?? e).slice(0, 400)); await shot("failed"); }
await browser.close();
process.exit(bad ? 1 : 0);
