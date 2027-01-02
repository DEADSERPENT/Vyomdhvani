// Files and the second screen, in the real application: a real Windows drag dropped on it, and the file window asked for from it.
//   node scripts/second-screen-files-real.mjs <exe> <scratch folder> [folder of songs]     moves the pointer for a few seconds
// Runs in a profile of its own. A dropped song starts to play, so the speakers are muted first.
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import puppeteer from "puppeteer-core";
const here = path.dirname(fileURLToPath(import.meta.url));
const [exe, dir, music = path.join(here, "../../Test Audio")] = process.argv.slice(2).map((p) => path.resolve(p));
const PORT = "9379", P = path.join(dir, `profile-${Date.now()}`), roaming = path.join(P, "AppData", "Roaming"), local = path.join(P, "AppData", "Local");
for (const d of [roaming, local]) fs.mkdirSync(d, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const shell = (file, ...a) => spawn("powershell", ["-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-File", path.join(here, file), ...a], { stdio: ["pipe", "pipe", "inherit"] });
const ps = shell("_win.ps1"), lines = createInterface({ input: ps.stdout })[Symbol.asyncIterator]();
const win32 = async (c) => { ps.stdin.write(c + "\n"); return (await lines.next()).value; };
const songs = fs.readdirSync(music).filter((f) => /^[\x20-\x7e]+\.(m4a|mp3)$/i.test(f)).slice(0, 3).map((f) => path.join(music, f));
const stem = (f) => path.basename(f).replace(/\.[^.]+$/, "");
const home = (await win32("where")).split(" ");
const child = spawn(exe, [], { env: { ...process.env, USERPROFILE: P, APPDATA: roaming, LOCALAPPDATA: local, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`, VYOM_NO_AUTOPLAY: "1", VYOM_DEVICE: "Realtek" }, stdio: "ignore" });
let source;
try {
  const connect = async (want) => { for (let i = 0; i < 60; i++) { await wait(300); try { const b = await puppeteer.connect({ browserURL: `http://127.0.0.1:${PORT}`, defaultViewport: null }); const p = (await b.pages()).find((q) => want(q.url())); if (p) return p; await b.disconnect(); } catch { /* not up yet */ } } throw new Error("window not found"); };
  const page = await connect((u) => u.endsWith("tauri.localhost/"));
  for (let i = 0; i < 60 && !(await page.evaluate(() => window.__TAURI__.window.getCurrentWindow().isVisible())); i++) await wait(250);
  await wait(1200);
  await page.evaluate(() => window.__TAURI_INTERNALS__.invoke("set_monitor", { check: "off", solo: 0, mute: 0xffff }));
  const list = async () => ((await win32(`list ${child.pid}`)) || "").split(" ").filter(Boolean).map((t) => { const [id, x, y, w, h, min] = t.split(",").map(Number); return { id, x, y, w, h, min: !!min }; });
  const mainId = (await list())[0].id;
  await page.evaluate(() => document.querySelector('button[aria-label="Second screen"]').click());
  const p2 = await connect((u) => u === "about:blank"); await wait(1200);
  const sw = (await list()).find((w) => w.id !== mainId), mw = (await list()).find((w) => w.id === mainId);
  console.log(`      main at ${mw.x},${mw.y}; second at ${sw.x},${sw.y}, ${sw.w} x ${sw.h}`);
  const view = async (v) => { await p2.evaluate((v) => [...document.querySelectorAll(".vtab")].find((b) => b.textContent === v).click(), v); await wait(700); };
  const loaded = () => page.evaluate(() => document.querySelector(".cbar .file .n")?.textContent ?? "");
  const over = (p) => p.evaluate(() => document.body.textContent.includes("Release to load"));

  const drag = async (w, file, tag, leave) => {
    const x = w.x + 40, y = w.y + 200;
    source = shell("_dragsource.ps1", String(x), String(y), file);
    const said = createInterface({ input: source.stdout })[Symbol.asyncIterator](); await said.next(); await wait(300);
    await win32(`cursor ${x + 60} ${y + 40}`); await wait(150); await win32("button 2"); await wait(200);
    const tx = w.x + Math.round(w.w / 2), ty = w.y + Math.round(w.h / 2);
    for (let k = 1; k <= 12; k++) { await win32(`cursor ${Math.round(x + 60 + (tx - x - 60) * k / 12)} ${Math.round(y + 40 + (ty - y - 40) * k / 12)}`); await wait(40); }
    await wait(400);
    const hint = await over(w.id === mainId ? page : p2);
    if (!leave) await p2.screenshot({ path: path.join(dir, `drop-${tag}.png`) });
    if (leave) { await win32(`cursor ${x + 60} ${y + 40}`); await wait(500); }
    const after = leave ? await over(p2) : null;
    await win32("button 4"); const result = (await said.next()).value; source.kill(); source = null;
    return { hint, after, result };
  };
  await view("EQ");
  let r = await drag(sw, songs[0], "away", true);
  check("dragged over the second screen and away again: the hint comes and goes, nothing loads", r.hint && !r.after && !(await loaded()).includes(stem(songs[0])), JSON.stringify(r));
  r = await drag(sw, songs[0], "second", false); await wait(2500);
  check("a song dropped on the second screen is loaded", r.hint && (await loaded()).includes(stem(songs[0])) && !(await over(p2)), `${JSON.stringify(r)}, now: ${await loaded()}`);
  r = await drag(mw, songs[1], "main", false); await wait(2500);
  check("a song dropped on the main window still loads", r.hint && (await loaded()).includes(stem(songs[1])), `now: ${await loaded()}`);

  // the file window, asked for on the second screen
  const tracks = () => page.evaluate(async () => (await window.__TAURI_INTERNALS__.invoke("studio_state")).tracks.filter((t) => t.kind === "audio").length);
  for (const min of [true, false]) {
    const t = min ? "main window minimised" : "main window open";
    if (min) { await win32(`showh ${mainId} 6`); await wait(700); }
    const before = await tracks();
    if (min) { await view("Mixer"); } else { await view("Library"); }
    await p2.bringToFront();
    const at = await p2.evaluate((label) => { const r = [...document.querySelectorAll("button")].find((b) => b.textContent.trim() === label).getBoundingClientRect(); return [(screenX + (outerWidth - innerWidth) / 2 + r.left + r.width / 2), (screenY + (outerHeight - innerHeight) + r.top + r.height / 2), r.left + r.width / 2, r.top + r.height / 2]; }, min ? "Import audio" : "Add files");
    await p2.mouse.click(at[2], at[3]);
    let box; for (let i = 0; i < 20 && !box; i++) { await wait(200); box = (await list()).find((w) => w.id !== mainId && w.id !== sw.id); }
    await wait(400);
    const m = (await list()).find((w) => w.id === mainId), front = Number(await win32("front"));
    check(`${t}: the file window opens in front`, !!box && !m.min && !box.min && front === box.id, `${JSON.stringify(box)}, main minimised ${m.min}, in front ${front === box?.id}`);
    if (!box) continue;
    await win32(`pick ${box.id} ${songs[2]}`); await wait(3000);
    const gone = !(await list()).some((w) => w.id === box.id);
    if (min) check("  the chosen song becomes a track, seen in the mixer there", gone && (await tracks()) === before + 1 && await p2.evaluate(() => !!document.querySelector(".ms-ch")), `${before} to ${await tracks()} tracks`);
    else check("  the chosen song is listed in the Library there", gone && await p2.evaluate((s) => document.querySelector("main").textContent.includes(s), stem(songs[2])));
    await p2.screenshot({ path: path.join(dir, `picked-${min ? "mixer" : "library"}.png`) });
  }
} catch (e) { check("run", false, String(e.stack ?? e)); } finally { await win32("button 4"); await win32(`cursor ${home.join(" ")}`); source?.kill(); child.kill(); ps.stdin.end(); }
console.log(bad ? `${bad} failed` : "all passed"); process.exit(bad ? 1 : 0);
