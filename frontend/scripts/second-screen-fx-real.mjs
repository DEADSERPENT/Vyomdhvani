// Playing from the second screen, and the channel strip moved about and sent there, in the real application with real songs.
//   node scripts/second-screen-fx-real.mjs <exe> <scratch folder> [folder of songs]
// Runs in a profile of its own. The speakers are muted before anything is played.
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import puppeteer from "puppeteer-core";
const [exe, dir, music = path.join(path.dirname(fileURLToPath(import.meta.url)), "../../Test Audio")] = process.argv.slice(2).map((p) => path.resolve(p));
const PORT = "9381", P = path.join(dir, `profile-${Date.now()}`), roaming = path.join(P, "AppData", "Roaming"), local = path.join(P, "AppData", "Local");
for (const d of [roaming, local]) fs.mkdirSync(d, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const songs = fs.readdirSync(music).filter((f) => /\.(m4a|mp3)$/i.test(f)).slice(0, 3).map((f) => path.join(music, f));
const child = spawn(exe, [], { env: { ...process.env, USERPROFILE: P, APPDATA: roaming, LOCALAPPDATA: local, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`, VYOM_NO_AUTOPLAY: "1", VYOM_DEVICE: "Realtek" }, stdio: "ignore" });
const errors = [];
try {
  const connect = async (want) => { for (let i = 0; i < 60; i++) { await wait(300); try { const b = await puppeteer.connect({ browserURL: `http://127.0.0.1:${PORT}`, defaultViewport: null }); const p = (await b.pages()).find((q) => want(q.url())); if (p) { p.on("pageerror", (e) => errors.push(e.message)); p.on("console", (m) => m.type() === "error" && errors.push(m.text())); return p; } await b.disconnect(); } catch { /* not up yet */ } } throw new Error("window not found"); };
  const page = await connect((u) => u.endsWith("tauri.localhost/"));
  for (let i = 0; i < 60 && !(await page.evaluate(() => window.__TAURI__.window.getCurrentWindow().isVisible())); i++) await wait(250);
  await wait(1200);
  const inv = (c, a) => page.evaluate((c, a) => window.__TAURI_INTERNALS__.invoke(c, a), c, a ?? {});
  const go = async (n) => { await page.evaluate((n) => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith(n))?.click(), n); await wait(900); };
  const press = (p, label) => p.evaluate((l) => [...document.querySelectorAll("button")].find((b) => b.getAttribute("aria-label") === l || b.textContent.trim() === l).click(), label);
  await inv("set_monitor", { check: "off", solo: 0, mute: 0xffff });
  await inv("studio_new"); await inv("studio_import", { paths: songs, at: null });
  await go("02"); await go("04"); // the work is known, and the main window is on the EQ: nothing was handed to the engine
  await press(page, "Second screen"); const p2 = await connect((u) => u === "about:blank"); await wait(1000);
  const view = async (v) => { await p2.evaluate((v) => [...document.querySelectorAll(".vtab")].find((b) => b.textContent === v).click(), v); await wait(600); };
  const playing = (p) => p.evaluate(() => !!document.querySelector('.cbar button[aria-label="Pause"]'));
  const clock = (p) => p.evaluate(() => document.querySelector(".cbar .lcdx").textContent);

  await view("Mixer"); await p2.bringToFront();
  await p2.keyboard.press("Space"); await wait(2000);
  const c1 = await clock(p2); await wait(400);
  check("Space on the second screen plays the Studio while the main window is on the EQ", await playing(p2) && await playing(page) && c1 !== (await clock(p2)), c1);
  await p2.screenshot({ path: path.join(dir, "playing.png") });
  await press(p2, "Pause"); await wait(500); check("its Pause key pauses", !(await playing(p2)) && !(await playing(page)));
  await press(p2, "Play"); await wait(600); check("its Play key plays", await playing(p2));
  const s = await p2.evaluate(() => { const r = document.querySelector('.cbar input[aria-label="Seek"]').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; });
  await p2.mouse.click(...s); await wait(600);
  const at = await p2.evaluate(() => { const e = document.querySelector('.cbar input[aria-label="Seek"]'); return e.value / e.max; });
  check("its position bar seeks", Math.abs(at - 0.5) < 0.05, at.toFixed(3));
  await press(p2, "Stop"); await wait(500); check("its Stop key stops", !(await playing(p2)));

  // the strip over the mixer of each window
  const box = (p) => p.evaluate(() => { const r = document.querySelector(".cs-panel")?.getBoundingClientRect(); return r && { x: r.left, y: r.top, w: r.width, h: r.height, W: innerWidth, H: innerHeight }; });
  const fx = (p, i) => p.evaluate((i) => [...document.querySelectorAll(".ms-ch[data-kind=audio]")][i].querySelector('button[aria-label*="strip" i], button[title*="strip" i]').click(), i);
  await go("02"); if (!(await page.$(".ms"))) { await page.bringToFront(); await page.keyboard.press("F3"); await wait(800); }
  for (const [p, name] of [[page, "main window"], [p2, "second screen"]]) {
    await p.bringToFront(); await fx(p, 0); await wait(500);
    const a = await box(p), hold = { x: a.x + 120, y: a.y + 14 };
    const drag = async (x, y) => { const b = await box(p); await p.mouse.move(b.x + 120, b.y + 14); await p.mouse.down(); await p.mouse.move(b.x + 120 + (x - b.x) / 2, b.y + 14 + (y - b.y) / 2); await p.mouse.move(x + 120, y + 14); await p.mouse.up(); await wait(150); return box(p); };
    const b = await drag(30, 20);
    check(`${name}: the strip is dragged by its title`, Math.abs(b.x - 30) < 2 && Math.abs(b.y - 20) < 2 && (Math.abs(a.x - b.x) > 5 || Math.abs(a.y - b.y) > 5), `${Math.round(a.x)},${Math.round(a.y)} to ${Math.round(b.x)},${Math.round(b.y)}; held at ${Math.round(hold.x)}`);
    await p.screenshot({ path: path.join(dir, `moved-${name.split(" ")[0]}.png`) });
    const far = await drag(a.W + 400, a.H + 400);
    check(`${name}: it cannot be lost off the edge`, far.x <= a.W - 150 && far.y <= a.H - 30, `${Math.round(far.x)},${Math.round(far.y)} in ${a.W} x ${a.H}`);
    await drag(60, 40); await press(p, "Close the channel strip"); await wait(200); await fx(p, 1); await wait(400);
    const again = await box(p); check(`${name}: the next one opens where it was left`, Math.abs(again.x - 60) < 2 && Math.abs(again.y - 40) < 2);
    await p.focus(".cs-grip"); await p.keyboard.press("ArrowRight"); const k = await box(p); check(`${name}: the arrow keys move it`, Math.abs(k.x - again.x - 20) < 2);
    await p.mouse.click(k.x + 120, k.y + 14, { count: 2 }); await wait(200); const c = await box(p); check(`${name}: a double-click puts it back`, Math.abs(c.x + c.w / 2 - c.W / 2) < 2);
    await press(p, "Close the channel strip"); await wait(200);
  }

  // and on the second screen as a view
  await page.bringToFront(); await fx(page, 0); await wait(400);
  await page.evaluate(() => [...document.querySelectorAll(".cs-title button")].find((b) => b.textContent.trim() === "Second screen").click()); await wait(900);
  const seen = () => p2.evaluate(() => document.querySelector(".cs-embedded .cs-title")?.textContent ?? "");
  const t1 = await seen(); check("Second screen sends the strip there, and it leaves the mixer", !!t1 && !(await page.$(".cs-panel")), t1.slice(0, 40));
  const m = await p2.evaluate(() => { const e = document.querySelector(".cs-embedded"); return { over: e.scrollWidth - e.clientWidth, tall: e.scrollHeight - e.clientHeight, w: e.clientWidth, h: e.clientHeight }; });
  check("  the whole strip fits across", m.over <= 1, JSON.stringify(m)); await p2.screenshot({ path: path.join(dir, "fx-view.png") });
  await p2.evaluate(() => document.querySelector('.cs-embedded button[aria-label^="Compressor "]').click()); await wait(700);
  check("  a change made there is in the work", (await inv("studio_state")).tracks.find((t) => t.kind === "audio").strip?.comp.enabled === true);
  await fx(page, 1); await wait(500); const t2 = await seen();
  check("  an FX key in the main mixer opens its channel there", t2 !== t1 && !(await page.$(".cs-panel")), t2.slice(0, 40));
  await view("Mixer"); await fx(page, 1); await wait(400);
  check("with another view there, it opens over the mixer again", !!(await page.$(".cs-panel"))); await press(page, "Close the channel strip");
  await go("04"); await press(page, "Second screen"); await wait(800); await go("02"); await fx(page, 0); await wait(300);
  await page.evaluate(() => [...document.querySelectorAll(".cs-title button")].find((b) => b.textContent.trim() === "Second screen").click());
  const p3 = await connect((u) => u === "about:blank"); await wait(800);
  check("with the second screen closed, the same key opens it on the effects", await p3.evaluate(() => !!document.querySelector(".cs-embedded")));
  check("nothing went wrong on the way", !errors.length, [...new Set(errors)].slice(0, 5).join(" ; "));
} catch (e) { check("run", false, String(e.stack ?? e)); } finally { child.kill(); }
console.log(bad ? `${bad} failed` : "all passed"); process.exit(bad ? 1 : 0);
