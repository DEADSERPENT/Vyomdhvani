// The full-size mixer in the real application: 24 tracks, the speakers muted.
//   node scripts/mix-real.mjs <exe> <folder for the test tones>
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";
const [exe, dir] = process.argv.slice(2).map((p) => path.resolve(p));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const recovery = path.join(process.env.APPDATA ?? "", "dev.vyomdhvani.studio", "recovery-studio");
if (fs.existsSync(recovery) && fs.readdirSync(recovery).length) { console.log("unsaved work is waiting; nothing was started"); process.exit(3); }
const child = spawn(exe, [], { env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9333", VYOM_NO_AUTOPLAY: "1" }, stdio: "ignore" });
try {
  let page;
  for (let i = 0; i < 80 && !page; i++) {
    await wait(500);
    try { page = (await (await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null })).pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash")); } catch { /* not up yet */ }
  }
  for (let i = 0; i < 60 && !(await page.evaluate(() => window.__TAURI__.window.getCurrentWindow().isVisible())); i++) await wait(250);
  await wait(1200);
  const inv = (c, a) => page.evaluate((c, a) => window.__TAURI_INTERNALS__.invoke(c, a), c, a ?? {});
  const go = (n) => page.evaluate((k) => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith(k))?.click(), n);
  const files = Array.from({ length: 24 }, (_, i) => path.join(dir, `tone-${String(i + 1).padStart(2, "0")}.wav`));
  files.forEach((f, i) => execFileSync("ffmpeg", ["-v", "error", "-y", "-f", "lavfi", "-i", `sine=frequency=${200 + i * 60}:duration=30:sample_rate=48000`, "-af", "volume=-6dB", "-ac", "2", f]));
  await inv("studio_new");
  await inv("studio_import", { paths: files, at: null });
  await go("02"); await wait(1500);
  let d = await inv("studio_state");
  await inv("studio_do", { op: { op: "setTrack", id: d.tracks[0].id, pan: -1 } });
  await go("01"); await wait(300); await go("02"); await wait(900);
  // pick a clip on the timeline first: Delete in the mixer must leave it alone
  const c = await page.evaluate(() => { const t = document.querySelector('[data-testid="timeline"] canvas')?.getBoundingClientRect(); return t && { x: t.left + t.width / 2, y: t.top + 90 }; });
  if (c) await page.mouse.click(c.x, c.y);
  if (!(await page.$(".ms"))) await page.keyboard.press("F3");
  await wait(900);
  const look = await page.evaluate(() => { const m = document.querySelector('.ms-ch[data-kind="master"]').getBoundingClientRect(), b = [...document.querySelectorAll(".ms-bcell")].map((e) => e.getBoundingClientRect()); return { ch: document.querySelectorAll(".ms-ch").length, master: m.left > 0 && m.right <= innerWidth, bridge: b.length, seen: b.filter((r) => r.left >= 0 && r.right <= innerWidth).length, w: innerWidth }; });
  check("24 tracks and the master: the whole bridge and the master are in sight", look.ch === 25 && look.master && look.seen === 25, JSON.stringify(look));
  await inv("studio_prepare");
  // what is played is not heard: this mutes the speakers only, not the session or an export
  await page.evaluate(() => window.__TAURI_INTERNALS__.invoke("set_monitor", { check: "off", solo: 0, mute: 0xffff }));
  await page.evaluate(() => document.querySelector('button[aria-label="Play"]')?.click());
  await wait(2500);
  const lvl = (id, k) => page.evaluate((id, k) => { const e = document.querySelector(`[data-channel="${id}"] .ms-sides .mx-meter:nth-child(${k})`); return parseFloat(e.style.getPropertyValue("--lvl")); }, id, k);
  const [l0, r0, l1, r1] = [await lvl(d.tracks[0].id, 1), await lvl(d.tracks[0].id, 2), await lvl(d.tracks[1].id, 1), await lvl(d.tracks[1].id, 2)];
  check("a track panned hard left lights its left ladder only", l0 > 20 && r0 < 1 && l1 > 20 && Math.abs(l1 - r1) < 3, `${l0} / ${r0}, centred ${l1} / ${r1}`);
  await page.click('.ms-bcell[aria-label^="Go to"]:nth-of-type(24)'); await wait(700);
  const far = await page.evaluate((id) => { const r = document.querySelector(`[data-channel="${id}"]`), q = r.getBoundingClientRect(), m = document.querySelector('.ms-ch[data-kind="master"]').getBoundingClientRect(); const moved = []; for (let e = r.closest(".ms-scroll").parentElement; e; e = e.parentElement) if (e.scrollLeft || e.scrollTop) moved.push(e.className); const cut = [...document.querySelectorAll(".ms-max")].filter((e) => e.getBoundingClientRect().bottom > e.closest(".ms-level").getBoundingClientRect().bottom + 1).length, bc = document.querySelector(".ms-bcells"); return { in: q.left >= 0 && q.right <= m.left + 1, sel: r.dataset.selected, moved, cut, bars: bc.offsetWidth - bc.clientWidth, right: Math.round(innerWidth - m.right) }; }, d.tracks[23].id);
  check("a click on the bridge brings a far channel into view, only the strips move, and no peak or bar is cut", far.in && far.sel === "true" && !far.moved.length && far.cut === 0 && far.bars === 0 && far.right < 40, JSON.stringify(far));
  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
  // a bus: named, coloured, fed by a track's output and by a pre-fader send, all while it plays
  await page.click('button[aria-label="Add a bus"]'); await wait(200); await page.evaluate(() => [...document.querySelectorAll('.bus-menu [role=menuitem]')].find((e) => e.textContent.startsWith('Empty')).click()); await wait(400);
  const bus = (await inv("studio_state")).tracks.find((t) => t.kind === "bus");
  await page.evaluate((id) => document.querySelector(`[data-channel="${id}"] .ms-title`).dispatchEvent(new MouseEvent("dblclick", { bubbles: true })), bus.id); await wait(200);
  await page.keyboard.down("Control"); await page.keyboard.press("a"); await page.keyboard.up("Control"); await page.keyboard.type("Tones"); await page.keyboard.press("Enter"); await wait(300);
  await page.evaluate((id) => { const e = document.querySelector(`[data-channel="${id}"] input[type=color]`); Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set.call(e, "#33aaff"); e.dispatchEvent(new Event("input", { bubbles: true })); }, bus.id); await wait(700);
  await page.select(`[data-channel="${d.tracks[0].id}"] select`, bus.id); await wait(200);
  await inv("studio_do", { op: { op: "setSend", id: d.tracks[1].id, target: bus.id, gainDb: -6, preFader: true } });
  await wait(1500);
  const b2 = (await inv("studio_state")).tracks, bb = b2.find((t) => t.id === bus.id);
  check("a bus is named and coloured on its strip", bb.name === "Tones" && bb.colour === "#33aaff", `${bb.name} ${bb.colour}`);
  check("a track's output and a pre-fader send reach it", b2[0].output === bus.id && (await lvl(bus.id, 1)) > 20 && (await lvl(bus.id, 2)) > 20, `${await lvl(bus.id, 1)} / ${await lvl(bus.id, 2)}`);
  await page.evaluate(() => document.activeElement?.blur()); await page.keyboard.press("Delete"); await wait(300);
  d = await inv("studio_state");
  check("Delete in the mixer removes no clip", d.tracks.filter((t) => t.kind === "audio").every((t) => t.clips.length === 1));
  const under = await page.evaluate(() => [...document.querySelectorAll("span")].find((e) => e.childElementCount === 0 && e.textContent.trim() === "Underruns")?.nextElementSibling?.textContent);
  check("no underruns", Number(under) === 0 && under !== undefined, `${under}`);
  await page.evaluate(() => document.querySelector('button[aria-label="Pause"]')?.click());
  await page.keyboard.press("F3"); await wait(300);
  await inv("studio_new");
} catch (e) { check("the run finished", false, String(e?.message ?? e)); } finally {
  try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
  if (fs.existsSync(recovery)) for (const f of fs.readdirSync(recovery)) fs.rmSync(path.join(recovery, f), { force: true, recursive: true });
}
console.log(bad ? `${bad} FAILED` : "all checks passed");
process.exit(bad ? 1 : 0);
