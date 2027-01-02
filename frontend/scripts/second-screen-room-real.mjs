// The Room on the second screen: placing, dragging, playing and 3D in a window of its own, in the real application with real songs.
//   node scripts/second-screen-room-real.mjs <exe> <scratch folder> [folder of songs]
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

  await view("Room"); await p2.bringToFront();
  for (let i = 0; i < 2; i++) { await p2.evaluate((i) => document.querySelectorAll('.rm-list button[role="switch"]')[i].click(), i); await wait(500); }
  const places = async () => (await inv("studio_state")).tracks.filter((t) => t.place).map((t) => t.place);
  check("channels are put in the room from the second screen", (await places()).length === 2);
  const centre = (sel) => p2.$$eval(sel, (e) => { const r = e[0].getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height / 2]; });
  const drag = async (sel, dx, dy) => { const a = await centre(sel); await p2.mouse.move(...a); await p2.mouse.down(); await p2.mouse.move(a[0] + dx, a[1] + dy, { steps: 8 }); await p2.mouse.up(); await wait(500); };
  const a = (await places())[0]; await drag(".rm-plan:first-child .rm-obj > circle:last-of-type", 120, 60); const b = (await places())[0];
  check("one is dragged on the plan there", b.x > a.x + 0.3 && b.y < a.y - 0.1, `${a.x.toFixed(2)},${a.y.toFixed(2)} to ${b.x.toFixed(2)},${b.y.toFixed(2)}`);
  await drag(".rm-plan:first-child .rm-you", -80, 40); const l = (await inv("studio_state")).listener;
  check("the listener walks there", l.x < -0.2 && l.y < -0.1, `${l.x.toFixed(2)},${l.y.toFixed(2)}`);
  await p2.screenshot({ path: path.join(dir, "second-plan.png") });
  await p2.keyboard.down("Control"); await p2.keyboard.press("z"); await p2.keyboard.up("Control"); await wait(500);
  check("undo there takes one step back", Math.abs((await inv("studio_state")).listener.x) < 0.01);
  const click = async (re, root) => { await p2.evaluate((re, root) => [...document.querySelectorAll(`${root} button`)].find((b) => new RegExp(re).test(b.textContent.trim()) && !b.disabled).click(), re, root); await wait(500); };
  const doc = () => inv("studio_state");
  await click("^Keep room", ".rm-kept"); const was = await places();
  await drag(".rm-plan:first-child .rm-obj > circle:last-of-type", -150, 40); const moved = await places();
  await click("^Room 1", ".rm-kept"); const again = await places();
  check("the kept room comes back with a click", Math.abs(moved[0].x - was[0].x) > 0.3 && JSON.stringify(again) === JSON.stringify(was));
  await drag(".rm-plan:first-child .rm-obj > circle:last-of-type", -150, 40);
  await p2.select(".rm-time select", "4"); await wait(200); await click("^Room 1", ".rm-kept");
  const glide = (await doc()).automation.find((l) => l.target.param === "space.x")?.points ?? [];
  check("with a time it glides there", glide.length === 2 && glide[1].frame - glide[0].frame === 4 * (await doc()).sampleRate && Math.abs(glide[1].value - was[0].x) < 1e-6, JSON.stringify(glide));
  await click("^Listener", ".rm-list"); await click("^Turn$", ".rm-panel");
  const yaw = (await doc()).automation.find((l) => l.target.param === "listener.yaw")?.points ?? [];
  check("the room turns for the whole work", yaw.length > 10 && yaw[yaw.length - 1].frame === (await doc()).end, `${yaw.length} points`);
  await p2.keyboard.press("Space"); await wait(2500); const st = await inv("get_status").catch(() => null);
  const u = await p2.evaluate(() => [...document.querySelectorAll(".rm-obj")].map((e) => e.getAttribute("transform")).join()); await wait(600);
  check("and it plays and is seen moving", (await playing(p2)) && u !== (await p2.evaluate(() => [...document.querySelectorAll(".rm-obj")].map((e) => e.getAttribute("transform")).join())), st ? `${st.underruns} underruns` : "");
  await p2.screenshot({ path: path.join(dir, "second-positions.png") });
  await press(p2, "Stop"); await wait(500);
  await p2.keyboard.press("Space"); await wait(1500); check("it plays from there", await playing(p2)); await press(p2, "Stop"); await wait(400);
  await p2.evaluate(() => [...document.querySelectorAll(".rm-bar button")].find((b) => b.textContent.trim() === "3D").click()); await wait(3000);
  const c = await p2.evaluate(() => { const e = document.querySelector(".rm-scene canvas"), h = document.querySelector(".rm-scene"); return e && { w: e.clientWidth, h: e.clientHeight, W: h.clientWidth, H: h.clientHeight }; });
  check("3D fills its place there", !!c && Math.abs(c.w - c.W) < 3 && Math.abs(c.h - c.H) < 3, JSON.stringify(c));
  await p2.screenshot({ path: path.join(dir, "second-3d.png") });
  check("nothing went wrong on the way", !errors.length, [...new Set(errors)].slice(0, 5).join(" ; "));
} catch (e) { check("run", false, String(e.stack ?? e)); } finally { child.kill(); }
console.log(bad ? `${bad} failed` : "all passed"); process.exit(bad ? 1 : 0);
