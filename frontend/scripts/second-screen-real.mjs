// The second screen in the real application, on two real displays, with real songs: where it opens, every view in it, and its life beside the main window.
//   node scripts/second-screen-real.mjs <exe> <scratch folder> [folder of songs]
// Runs in a profile of its own inside the scratch folder. The speakers are muted before anything is played.
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import puppeteer from "puppeteer-core";
const here = path.dirname(fileURLToPath(import.meta.url));
const [exe, dir, music = path.join(here, "../../Test Audio")] = process.argv.slice(2).map((p) => path.resolve(p));
const PORT = process.env.PORT ?? "9377", P = path.join(dir, `profile-${Date.now()}`), roaming = path.join(P, "AppData", "Roaming"), local = path.join(P, "AppData", "Local");
for (const d of [roaming, local]) fs.mkdirSync(d, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const ps = spawn("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", path.join(here, "_win.ps1")], { stdio: ["pipe", "pipe", "inherit"] });
const lines = createInterface({ input: ps.stdout })[Symbol.asyncIterator]();
const win32 = async (c) => { ps.stdin.write(c + "\n"); return (await lines.next()).value; };
const songs = fs.readdirSync(music).filter((f) => /\.(m4a|mp3|wav|flac)$/i.test(f)).slice(0, 4).map((f) => path.join(music, f));
const child = spawn(exe, [], { env: { ...process.env, USERPROFILE: P, APPDATA: roaming, LOCALAPPDATA: local, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`, VYOM_NO_AUTOPLAY: "1", VYOM_DEVICE: process.env.VYOM_DEVICE ?? "Realtek" }, stdio: "ignore" });
const errors = [];
const watch = (p, who) => { p.on("pageerror", (e) => errors.push(`${who}: ${e.message}`)); p.on("console", (m) => { if (m.type() === "error") errors.push(`${who}: ${m.text()}`); }); };
try {
  let browser, page;
  for (let i = 0; i < 80 && !page; i++) {
    await wait(300);
    try { browser ??= await puppeteer.connect({ browserURL: `http://127.0.0.1:${PORT}`, defaultViewport: null }); page = (await browser.pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash")); } catch { /* not up yet */ }
  }
  if (!page) throw new Error("the application did not open");
  watch(page, "main");
  const inv = (c, a) => page.evaluate((c, a) => window.__TAURI_INTERNALS__.invoke(c, a), c, a ?? {});
  for (let i = 0; i < 60 && !(await page.evaluate(() => window.__TAURI__.window.getCurrentWindow().isVisible())); i++) await wait(250);
  await wait(1200);
  const screens = await page.evaluate(async () => (await window.__TAURI__.window.availableMonitors()).map((m) => ({ x: m.position.x, y: m.position.y, w: m.size.width, h: m.size.height, s: m.scaleFactor, a: [m.workArea.position.x, m.workArea.position.y, m.workArea.size.width, m.workArea.size.height] })));
  const two = screens.length > 1;
  if (!two) console.log("one display is connected: the checks that need two are left out");
  const on = (w) => screens.find((s) => w.x + w.w / 2 >= s.x && w.x + w.w / 2 < s.x + s.w && w.y + w.h / 2 >= s.y && w.y + w.h / 2 < s.y + s.h);
  const list = async () => ((await win32(`list ${child.pid}`)) || "").split(" ").filter(Boolean).map((t) => { const [h, x, y, w, t2, min, max] = t.split(",").map(Number); return { h, x, y, w, h2: t2, min, max }; }).map((w) => ({ id: w.h, x: w.x, y: w.y, w: w.w, h: w.h2, min: !!w.min, max: !!w.max }));
  const mainId = (await list())[0].id;
  const second = async () => (await list()).find((w) => w.id !== mainId);
  const key = () => page.evaluate(() => document.querySelector('button[aria-label="Second screen"]').click());
  const pressed = () => page.evaluate(() => document.querySelector('button[aria-label="Second screen"]').getAttribute("aria-pressed") === "true");
  // a connection of its own each time: one made before the window opened does not list it
  const popup = async () => {
    for (let i = 0; i < 20; i++) {
      await wait(300);
      const own = await puppeteer.connect({ browserURL: `http://127.0.0.1:${PORT}`, defaultViewport: null });
      const p = (await own.pages()).find((q) => q.url() === "about:blank");
      if (p && await p.$("#root nav").catch(() => null)) return p;
      await own.disconnect();
    }
    throw new Error("the second window did not open");
  };
  const shot = (p, n) => p.screenshot({ path: path.join(dir, `${n}.png`) });
  const name = (s) => `${s.w} x ${s.h} at ${s.s * 100}%`;

  await inv("set_monitor", { check: "off", solo: 0, mute: 0xffff });
  await inv("studio_new");
  await inv("studio_import", { paths: songs, at: null });
  await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click()); await wait(1500);

  await key();
  let p2 = await popup(); watch(p2, "second"); await wait(1200);
  const mw = (await list()).find((w) => w.id === mainId);
  let sw = await second();
  const s1 = on(mw), s2 = on(sw);
  if (two) check(`opens on the other display, maximised`, s1 !== s2 && sw.max, `main on ${name(s1)}, second on ${name(s2)}`);
  const inside = () => p2.evaluate(() => ({ w: innerWidth, h: innerHeight, d: devicePixelRatio }));
  const i = await inside();
  if (two) check("fills that display at its own scale", Math.abs(i.w * i.d - s2.a[2]) < 3 && i.h * i.d > s2.a[3] - 45 * s2.s && i.h * i.d <= s2.a[3] + 1, JSON.stringify(i));

  const audit = (p) => p.evaluate(() => {
    const W = innerWidth, H = innerHeight, cut = [], tiny = [];
    for (const e of document.querySelectorAll("button, input, select, [role=slider], h1, h2, h3, canvas")) {
      const r = e.getBoundingClientRect(); if (r.width < 2 || r.height < 2 || getComputedStyle(e).visibility === "hidden") continue;
      // cut off by the window or by a box that cannot be scrolled to it
      let box = { l: 0, t: 0, r: W, b: H }, scroll = false;
      for (let q = e.parentElement; q; q = q.parentElement) { const c = getComputedStyle(q), o = c.overflowX + c.overflowY; if (/auto|scroll/.test(o)) { scroll = true; break; } if (/hidden|clip/.test(o)) { const b = q.getBoundingClientRect(); box = { l: Math.max(box.l, b.left), t: Math.max(box.t, b.top), r: Math.min(box.r, b.right), b: Math.min(box.b, b.bottom) }; } }
      if (!scroll && (r.left < box.l - 2 || r.top < box.t - 2 || r.right > box.r + 2 || r.bottom > box.b + 2)) cut.push((e.getAttribute("aria-label") || e.textContent || e.tagName).trim().slice(0, 40));
    }
    const d = Math.min(devicePixelRatio, 2);
    const blur = [...document.querySelectorAll("canvas")].map((c) => [c.width / c.getBoundingClientRect().width, c.getBoundingClientRect().width]).filter(([k, w]) => w > 40 && Math.abs(k - d) > 0.05).length;
    return { cut: [...new Set(cut)], blur, over: [document.documentElement.scrollWidth - W, document.documentElement.scrollHeight - H], n: document.querySelectorAll("canvas").length, t: document.querySelector("main").textContent.length };
  });
  const view = async (v) => { await p2.evaluate((v) => [...document.querySelectorAll(".vtab")].find((b) => b.textContent === v).click(), v); await wait(v === "Spatial" ? 1800 : 600); };
  const views = process.env.VIEWS?.split(",") ?? ["Mixer", "Channel FX", "Routing", "Analysis", "Spatial", "EQ", "DSP", "Mastering", "Library", "Devices"];
  const round = async (tag) => {
    for (const v of views) {
      await view(v); const a = await audit(p2);
      check(`${tag}${v}: whole, sharp, filled`, !a.cut.length && !a.blur && a.over.every((o) => o <= 0) && a.t > 20, `${a.n} canvases${a.blur ? `, ${a.blur} not sharp` : ""}${a.cut.length ? `, cut: ${a.cut.slice(0, 8).join(" | ")}` : ""}${a.over.some((o) => o > 0) ? ` over ${a.over}` : ""}`);
      await shot(p2, `${tag.trim() || "first"}-${v}`);
    }
  };
  await round("");
  // nothing has played yet: a lit ladder here means the meters run on the wrong clock
  await view("Devices");
  const lit = await p2.evaluate(() => { const c = [...document.querySelectorAll("canvas")].sort((a, b) => b.width * b.height - a.width * a.height)[0], d = c.getContext("2d").getImageData(0, 0, c.width, c.height).data; let n = 0; for (let k = 0; k < d.length; k += 4) if (d[k + 1] > 150 && d[k + 1] - d[k] > 40) n++; return n / (d.length / 4); });
  check("with nothing playing the output meter is dark", lit < 0.002, `${(lit * 100).toFixed(2)} % lit`);

  if (!two) {
    // a display of another scale, imitated in the second window only: the main one stays at its own
    const cdp = await p2.createCDPSession();
    for (const [width, height, deviceScaleFactor] of [[1680, 961, 1], [1920, 1040, 2]]) {
      await cdp.send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor, mobile: false }); await wait(500);
      for (const v of ["Spatial", "EQ", "Mastering"]) {
        await view(v); const a = await audit(p2), n = await p2.evaluate(() => devicePixelRatio);
        const over = await p2.evaluate(() => { const d = document.querySelector('[aria-label="Inspector"]'), r = d?.getBoundingClientRect(); return r && r.width ? [...document.querySelectorAll(".scene-overlay span")].filter((e) => { const q = e.getBoundingClientRect(), x = q.left + q.width / 2, y = q.top + q.height / 2; return x > r.left && x < r.right && y > r.top && y < r.bottom && getComputedStyle(document.querySelector(".scene-overlay")).isolation !== "isolate"; }).length : 0; });
        check(`${width} x ${height} at ${deviceScaleFactor * 100}%, main at ${s1.s * 100}%: ${v} whole and sharp`, n === deviceScaleFactor && !a.cut.length && !a.blur && !over, `${a.blur} not sharp, cut ${a.cut.slice(0, 5).join(" | ")}`);
        await shot(p2, `as${deviceScaleFactor}-${v}`);
      }
    }
    await cdp.send("Emulation.clearDeviceMetricsOverride"); await wait(300);
  }
  // playing, and the main window put away: the second screen goes on by itself
  await inv("studio_prepare"); await inv("play"); await wait(800);
  const moves = async (sel) => p2.evaluate(async (sel) => {
    const e = [...document.querySelectorAll(sel)].sort((a, b) => b.width * b.height - a.width * a.height)[0]; if (!e) return -1;
    const read = () => { const c = document.createElement("canvas"); c.width = 160; c.height = 100; const g = c.getContext("2d"); g.drawImage(e, 0, 0, 160, 100); return g.getImageData(0, 0, 160, 100).data; };
    let n = 0, last = null;
    for (let k = 0; k < 12; k++) { await new Promise((r) => requestAnimationFrame(r)); const now = read(); if (last) { let d = 0; for (let j = 0; j < now.length; j += 4) d += Math.abs(now[j] - last[j]); if (d > 0) n++; } last = now; await new Promise((r) => setTimeout(r, 90)); }
    return n;
  }, sel);
  for (const min of [false, true]) {
    if (min) { await win32(`showh ${mainId} 6`); await wait(2500); }
    const t = min ? "main window minimised: " : "playing: ";
    await view("EQ"); check(`${t}the spectrum moves`, (await moves("main canvas, canvas")) >= 6, `${await moves("canvas")} of 11`);
    await view("Mixer");
    const lv = await p2.evaluate(async () => { const s = new Set(); for (let k = 0; k < 15; k++) { s.add(document.querySelector(".ms-sides .mx-meter")?.style.getPropertyValue("--lvl")); await new Promise((r) => setTimeout(r, 80)); } return s.size; });
    check(`${t}the mixer's meters move`, lv >= 6, `${lv} of 15 readings differ`);
    await view("Spatial"); const sp = await p2.evaluate(() => { const c = document.querySelector("canvas"); const r = c?.getBoundingClientRect(); return r && { w: c.width / r.width, rw: r.width }; });
    await shot(p2, `${min ? "min" : "play"}-Spatial`);
    check(`${t}the 3D scene is drawn full size`, !!sp && sp.rw > 400 && Math.abs(sp.w - Math.min(2, i.d)) < 0.05, JSON.stringify(sp));
    await view("Devices"); await shot(p2, `${min ? "min" : "play"}-Devices`);
    const op = await p2.evaluate(() => [...document.querySelectorAll("main li")].map((e) => getComputedStyle(e).opacity).filter((o) => o !== "1").length);
    check(`${t}every row of Devices is visible`, op === 0, `${op} faded`);
  }
  const frames = await page.evaluate(() => Promise.race([new Promise((r) => { let n = 0; const t = performance.now(), f = () => (performance.now() - t > 500 ? r(n) : (n++, requestAnimationFrame(f))); f(); }), new Promise((r) => setTimeout(() => r(0), 900))]));
  console.log(`      the minimised main window draws ${frames} frames in half a second`);
  await inv("pause");
  // a question asked from the second screen must be seen: the main window comes up for it
  await p2.keyboard.down("Control"); await p2.keyboard.press("o"); await p2.keyboard.up("Control"); await wait(1200);
  const q = await page.evaluate(() => !!document.querySelector('[role="alertdialog"]')), up = !(await list()).find((w) => w.id === mainId).min;
  check("Ctrl+O there with the main window minimised: the question is brought into sight", q && up, `question ${q}, main window up ${up}`);
  await page.evaluate(() => [...document.querySelectorAll('[role="alertdialog"] button')].find((b) => b.textContent === "Cancel")?.click());
  await win32(`showh ${mainId} 9`); await wait(400);

  // hands: a knob dragged with the pointer, a slider, keys
  await view("Mixer");
  await p2.bringToFront(); await wait(300);
  const f = await p2.evaluate(() => { const e = document.querySelector('.ms-ch [role="slider"][aria-label*="olume"]') ?? document.querySelector('.ms-ch [role="slider"]'); const r = e.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, l: e.getAttribute("aria-label"), v: e.getAttribute("aria-valuenow") }; });
  const now = () => p2.evaluate(() => (document.querySelector('.ms-ch [role="slider"][aria-label*="olume"]') ?? document.querySelector('.ms-ch [role="slider"]')).getAttribute("aria-valuenow"));
  await p2.mouse.move(f.x, f.y); await p2.mouse.down(); for (let k = 1; k <= 8; k++) await p2.mouse.move(f.x, f.y - k * 5); await p2.mouse.up(); await wait(700);
  const v2 = await now();
  check("a control follows the pointer on the second screen", v2 !== f.v, `${f.l}: ${f.v} to ${v2}`);
  await p2.keyboard.down("Control"); await p2.keyboard.press("z"); await p2.keyboard.up("Control"); await wait(700);
  const v3 = await now();
  check("Ctrl+Z there undoes it", v3 === f.v, `back to ${v3}`);

  // as an ordinary window, dragged across to the other scale and back
  sw = await second(); await win32(`showh ${sw.id} 9`); await wait(500); await shot(p2, "restored");
  sw = await second(); check("restored, it lies inside its display", on(sw) === s2 && sw.x >= s2.a[0] - 10 && sw.y >= s2.a[1] - 2 && sw.x + sw.w <= s2.a[0] + s2.a[2] + 10 && sw.y + sw.h <= s2.a[1] + s2.a[3] + 10, JSON.stringify(sw));
  if (two) {
  await win32(`moveh ${sw.id} ${s1.x + 40} ${s1.y + 40}`); await wait(1500);
  await view("EQ"); let a = await audit(p2), d = (await inside()).d;
  check("dragged to the other display: sharp and whole at its scale", d === s1.s && !a.blur && !a.cut.length, `scale ${d}, ${a.blur} not sharp, cut ${a.cut.slice(0, 5)}`);
  await win32(`moveh ${sw.id} ${s2.x + 40} ${s2.y + 40}`); await wait(1200);
  }

  // closed by its own frame, by the key, and opened again
  await win32(`close ${sw.id}`); await wait(1000);
  check("closed by its frame: gone, and the key is off", !(await second()) && !(await pressed()));
  await key(); p2 = await popup(); await wait(1000); sw = await second();
  check("opens again", !!sw && (!two || (on(sw) === s2 && sw.max)));
  await key(); await wait(1000);
  check("closed by the key", !(await second()) && !(await pressed()));

  if (two) {
  // the main window on the second display: the second one takes the first
  await win32(`showh ${mainId} 9`); await wait(300); await win32(`moveh ${mainId} ${s2.x + 20} ${s2.y + 20}`); await wait(800); await win32(`showh ${mainId} 3`); await wait(1000);
  await key(); p2 = await popup(); watch(p2, "second"); await wait(1500); sw = await second();
  check(`main on ${name(s2)}: the second opens on ${name(s1)}`, !!sw && on(sw) === s1 && sw.max);
  await round("swapped ");
  }
  // the main window leaves and takes it along
  await inv("studio_new"); await wait(300);
  check("nothing went wrong on the way", errors.length === 0, [...new Set(errors)].slice(0, 6).join(" ; "));
  const gone = new Promise((r) => child.once("exit", () => r(true)));
  await win32(`close ${mainId}`); await wait(800);
  await page.evaluate(() => [...document.querySelectorAll('[role="alertdialog"] button')].find((b) => b.textContent === "Discard")?.click()).catch(() => {});
  check("closing the main window ends both", await Promise.race([gone, wait(6000).then(() => false)]));
} catch (e) { check("run", false, String(e.stack ?? e)); } finally { child.kill(); ps.stdin.end(); }
console.log(bad ? `${bad} failed` : "all passed"); process.exit(bad ? 1 : 0);
