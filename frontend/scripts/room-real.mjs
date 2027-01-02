// The room in the real application: several channels of real songs moving at once, played with the speakers muted, a move recorded by
// hand, and exports to headphones and to 7.1.4.
//   node scripts/room-real.mjs <exe> <folder: a.wav b.wav c.wav d.wav at 48 kHz in it; the exports go beside them>
// tools/room-export-check.py then judges the files.
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";
const [exe, dir] = process.argv.slice(2).map((p) => path.resolve(p));
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const home = path.join(dir, "home"), R = 48_000;
fs.rmSync(home, { recursive: true, force: true });
for (const d of ["Roaming", "Local"]) fs.mkdirSync(path.join(home, "AppData", d), { recursive: true });
const child = spawn(exe, [], { env: { ...process.env, USERPROFILE: home, APPDATA: path.join(home, "AppData/Roaming"), LOCALAPPDATA: path.join(home, "AppData/Local"), WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9334", VYOM_NO_AUTOPLAY: "1" }, stdio: "ignore" });
try {
  let page;
  for (let i = 0; i < 80 && !page; i++) {
    await wait(500);
    try { page = (await (await puppeteer.connect({ browserURL: "http://127.0.0.1:9334", defaultViewport: null })).pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash")); } catch { /* not up yet */ }
  }
  for (let i = 0; i < 60 && !(await page.evaluate(() => window.__TAURI__.window.getCurrentWindow().isVisible())); i++) await wait(250);
  await wait(1200);
  const errors = []; page.on("pageerror", (e) => errors.push(e.message));
  // a fresh profile asks a few things first
  for (let i = 0; i < 8; i++) { const more = await page.evaluate(() => { const b = [...document.querySelectorAll("button")].find((x) => /^(skip|not now|later|close|done|finish|start working)/i.test(x.textContent.trim())); b?.click(); return !!b; }); if (!more) break; await wait(500); }
  const inv = (c, a) => page.evaluate((c, a) => window.__TAURI_INTERNALS__.invoke(c, a), c, a ?? {});
  const op = (o) => inv("studio_do", { op: o });
  await page.evaluate(() => { window.__ex = null; void window.__TAURI__.event.listen("export-progress", (e) => { window.__ex = e.payload; }); });
  await inv("studio_import", { paths: ["a", "b", "c", "d"].map((n) => path.join(dir, `${n}.wav`)), at: null });
  const ids = (await inv("studio_state")).tracks.filter((t) => t.kind === "audio").map((t) => t.id);
  const lane = (track, param, pts) => op({ op: "lane", track, param, points: pts.map(([s, value]) => ({ frame: Math.round(s * R), value, curve: "linear" })) });
  const line = (n, f) => Array.from({ length: n + 1 }, (_, i) => [(12 * i) / n, f(i / n)]);
  // two circle against each other, one rises from behind to overhead, one comes and goes past with its pitch bending
  for (const [k, id] of ids.entries()) await op({ op: "setPlace", id, place: { y: 2, doppler: k === 3 ? 1 : 0 } });
  for (const [k, turn] of [[0, 1], [1, -2]]) { await lane(ids[k], "space.x", line(96, (u) => 2 * Math.sin(2 * Math.PI * turn * u))); await lane(ids[k], "space.y", line(96, (u) => 2 * Math.cos(2 * Math.PI * turn * u))); }
  await lane(ids[2], "space.y", [[0, -2], [12, 0]]); await lane(ids[2], "space.z", [[0, 0], [12, 2]]);
  await lane(ids[3], "space.x", [[0, -60], [12, 60]]);
  await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click()); await wait(1500);
  await page.keyboard.press("F7"); await wait(800);
  check("the room shows all four", (await page.$$(".rm-plan:first-child .rm-obj")).length === 4);
  await inv("studio_prepare");
  await inv("set_monitor", { check: "off", solo: 0, mute: 0xffff });
  const place = () => page.$eval(".rm-plan:first-child .rm-obj", (e) => e.getAttribute("transform"));
  const first = await place();
  await page.evaluate(() => document.querySelector('button[aria-label="Play"]')?.click());
  await wait(4000);
  check("what is drawn moves with the music", (await place()) !== first, `${first} to ${await place()}`);
  // the listener is walked by hand while it plays, and the move is kept
  await page.select(".studio-auto select, select[aria-label*='utomation']", "latch").catch(() => {});
  const mode = await page.$$eval("select", (e) => e.map((x) => x.value).includes("latch"));
  const you = await page.$eval(".rm-you", (e) => { const r = e.getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; });
  await page.mouse.move(...you); await page.mouse.down();
  for (let i = 0; i < 30; i++) { await page.mouse.move(you[0] + i * 2, you[1] + i); await wait(50); }
  await page.mouse.up(); await wait(1500);
  if (process.env.SHOT) await page.screenshot({ path: process.env.SHOT });
  const under = await page.evaluate(() => [...document.querySelectorAll("span")].find((e) => e.childElementCount === 0 && e.textContent.trim() === "Underruns")?.nextElementSibling?.textContent);
  check("it plays without a dropout", Number(under) === 0 && under !== undefined, `${under} underruns`);
  await page.evaluate(() => document.querySelector('button[aria-label="Pause"]')?.click()); await wait(900);
  const walk = (await inv("studio_state")).automation.filter((l) => l.target.param.startsWith("listener."));
  check("a move by hand in Latch is recorded", mode && walk.length === 2 && walk[0].points.length > 2, walk.map((l) => `${l.target.param}: ${l.points.length} points`).join(", "));
  for (const l of walk) await op({ op: "lane", track: l.target.track, param: l.target.param, points: [] });
  const params = { gainDb: 0, eq: [], limiterEnabled: false, limiterCeilingDb: -1, bassManagement: false };
  // each channel alone, so that the check can tell where it is; then all of them
  const upmix = { kind: "upmix", layout: "7.1.4", centreLevel: 0.6, surroundLevel: 0.45, decorrelation: 0.35, rearDelayMs: 12, rearHighCutHz: 7500, frontWidth: 1, profile: "clean", lfe: false, decode: "ambience" };
  for (const only of [0, 1, 2, null]) {
    for (const [k, id] of ids.entries()) await op({ op: "setTrack", id, mute: only !== null && k !== only });
    for (const [name, mode] of [["headphones", { kind: "bypass" }], ["714", upmix]]) {
      await page.evaluate(() => { window.__ex = null; });
      const t0 = Date.now();
      await inv("export_batch", { inputs: ["studio:mix"], outputDir: null, outputFile: path.join(dir, `room-${only ?? "all"}-${name}.wav`), mode, params, format: "float32", rate: null, overwrite: true, layout: null, layoutBassManagement: false });
      let p; for (let i = 0; i < 400; i++) { p = await page.evaluate(() => window.__ex); if (p && p.state !== "running") break; await wait(100); }
      const r = p?.results?.[0];
      check(`${only ?? "all"} to ${name}`, p?.state === "done" && r?.ok && r.channels === (name === "714" ? 12 : 2), r ? `${r.error ?? ""}${r.channels} channels, ${r.durationSecs.toFixed(1)} s in ${((Date.now() - t0) / 1000).toFixed(1)} s, peak ${r.truePeakDb.toFixed(1)} dBTP` : JSON.stringify(p));
    }
  }
  check("no errors in the interface", !errors.length, errors.join("; "));
} catch (e) { check("the run finished", false, String(e?.message ?? e)); } finally {
  try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
}
console.log(bad ? `${bad} FAILED` : "all checks passed");
process.exit(bad ? 1 : 0);
