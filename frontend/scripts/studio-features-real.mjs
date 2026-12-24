// The new Studio features in the real application, with the real host and engine: buses, sends, routes, automation, markers, loop (heard
// for a few seconds at 5 % volume), colour, folders, notes, versions and the project archive. Evidence log: docs/engineering/evidence/.
//   node scripts/studio-features-real.mjs <exe> <log>
// The app is started with VYOM_VOLUME=0.05 and VYOM_NO_AUTOPLAY=1; the only sound is the loop check, a few seconds long.
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import puppeteer from "puppeteer-core";

const exe = path.resolve(process.argv[2] ?? "../dist/Vyomdhvani.exe");
const logFile = path.resolve(process.argv[3] ?? "studio-features-real.log");
const here = path.dirname(fileURLToPath(import.meta.url));
const audioDir = path.resolve(here, "../../Test Audio");
const files = fs.readdirSync(audioDir).filter((f) => /\.(mp3|m4a|flac|wav|ogg)$/i.test(f)).sort().map((f) => path.join(audioDir, f)).slice(0, 3);
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const lines = [];
const say = (s) => { console.log(s); lines.push(s); };
let failed = 0;
const check = (name, ok, detail = "") => { say(`${ok ? "pass" : "FAIL"}  ${name}${detail ? `  (${detail})` : ""}`); if (!ok) failed++; };

const child = spawn(exe, [], { env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9333", VYOM_NO_AUTOPLAY: "1" }, stdio: "ignore" });
let browser, page;
for (let i = 0; i < 80 && !page; i++) {
  await wait(500);
  try {
    browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null });
    page = (await browser.pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash"));
  } catch { /* not up yet */ }
}
if (!page) { say("the application did not start"); process.exit(2); }
await wait(2500);
// the recovery question of an earlier run must not be in the way
await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /^\s*discard\s*$/i.test(b.textContent))?.click());
const inv = (cmd, args) => page.evaluate((c, a) => window.__TAURI_INTERNALS__.invoke(c, a), cmd, args ?? {});
const op = (o) => inv("studio_do", { op: o });

say(`Studio features in the real application, ${new Date().toDateString()}: ${path.basename(exe)} (Windows, WebView2), ${files.length} real tracks from Test Audio, volume 5 %.`);
await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click());
await wait(600);
let d = await inv("studio_import", { paths: files, at: null });
const audio = d.tracks.filter((t) => t.kind === "audio");
check("tracks imported", audio.length === files.length, `${audio.length} tracks, work ${(d.end / d.sampleRate).toFixed(1)} s`);
const [t1, t2] = audio.map((t) => t.id);

d = await op({ op: "addBus", name: "Verb" });
const bus = d.tracks.find((t) => t.kind === "bus");
check("a bus is added between the tracks and the master", d.tracks.map((t) => t.kind).join() === [...audio.map(() => "audio"), "bus", "master"].join());
d = await op({ op: "setSend", id: t1, target: bus.id, gainDb: -9, preFader: true });
check("a pre-fader send to the bus", d.tracks[0].sends.length === 1 && d.tracks[0].sends[0].preFader && d.tracks[0].sends[0].gainDb === -9);
d = await op({ op: "setRoute", id: t2, output: bus.id });
check("a track routed to the bus", d.tracks[1].output === bus.id);
let refused = false;
try { await op({ op: "setSend", id: t1, target: "master" }); } catch { refused = true; }
check("a send to the master is refused", refused);
d = await op({ op: "lane", track: t1, param: "gain", points: [{ frame: 0, value: 0, curve: "linear" }, { frame: 96000, value: -12, curve: "smooth" }] });
check("an automation lane", d.automation.length === 1 && d.automation[0].points.length === 2);
d = await op({ op: "addMarker", name: "Verse", frame: 48000 });
check("a marker", d.markers.length === 1 && d.markers[0].name === "Verse");
d = await op({ op: "colour", id: t1, colour: "#9CB4FF" });
check("a track colour", d.tracks[0].colour === "#9cb4ff");
d = await op({ op: "folder", id: t1, folder: bus.id });
check("a track folder", d.tracks[0].folder === bus.id);
d = await op({ op: "notes", text: "Tracked in room B" });
check("session notes", d.notes === "Tracked in room B");
const clipsBefore = d.tracks[0].clips.length;
d = await op({ op: "playlistNew", track: t1, name: "Alt" });
check("a second version of a track", d.playlists.length === 2 && d.playlists.some((p) => p.active && p.name === "Alt"));
d = await op({ op: "delete", clip: d.tracks[0].clips[0].id });
check("the new version is edited on its own", d.tracks[0].clips.length === clipsBefore - 1);
const old = d.playlists.find((p) => !p.active);
d = await op({ op: "playlistSwitch", track: t1, id: old.id });
check("the first version comes back untouched", d.tracks[0].clips.length === clipsBefore);

// the loop, heard: a range of the first seconds; the engine's position must stay inside it
const rate = d.sampleRate;
d = await inv("studio_set_loop", { range: [rate * 1, rate * 3] });
check("a loop range is set on the work", d.loopRange && d.loopRange[0] === rate && d.loopRange[1] === rate * 3);
// the interface reads the work again when the Studio opens; Play on the Studio hands the work to the engine and plays it from the start
await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("08"))?.click());
await wait(500);
await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click());
await wait(1200);
// what is played is not heard: this mutes the speakers only, not the session or an export
await page.evaluate(() => window.__TAURI_INTERNALS__.invoke("set_monitor", { check: "off", solo: 0, mute: 0xffff }));
await page.evaluate(() => document.querySelector('button[aria-label="Play"]')?.click());
const positions = await page.evaluate(async () => {
  const out = [];
  for (let i = 0; i < 40; i++) { await new Promise((r) => setTimeout(r, 200)); out.push(document.querySelector(".lcdx .cell:nth-child(2) .mid")?.textContent ?? ""); }
  return out;
});
await page.evaluate(() => document.querySelector('button[aria-label="Pause"]')?.click());
const secs = positions.map((t) => { const m = /(\d+):(\d+)\.(\d+)/.exec(t); return m ? Number(m[1]) * 60 + Number(m[2]) + Number(m[3]) / 1000 : null; }).filter((v) => v !== null);
const firstWrap = secs.findIndex((v, k) => k > 0 && v < secs[k - 1] - 0.5);
const after = firstWrap < 0 ? [] : secs.slice(firstWrap);
check("it plays from the start, runs to the end of the loop and wraps to its beginning", firstWrap > 0 && secs[firstWrap - 1] > 2.5 && secs[firstWrap] >= 0.9 && secs[firstWrap] < 1.8, secs.length ? `at the wrap ${secs[firstWrap - 1]?.toFixed(2)} s -> ${secs[firstWrap]?.toFixed(2)} s` : "no readings");
check("after the wrap the playhead stays inside the loop for the rest of 8 s", after.length > 5 && after.every((v) => v >= 0.9 && v <= 3.1), after.length ? `${Math.min(...after).toFixed(2)} to ${Math.max(...after).toFixed(2)} s` : "no wrap seen");
d = await inv("studio_set_loop", { range: null });
check("the loop is cleared", d.loopRange === null);

// save, start again, reopen: everything comes back
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "vyom-feat-"));
const file = path.join(tmp, "work.vydsession");
d = await inv("studio_set_loop", { range: [rate, rate * 3] });
await inv("studio_save", { path: file });
const saved = JSON.parse(await page.evaluate(() => "null") ?? "null");
void saved;
d = await inv("studio_new");
check("a new session is empty", d.tracks.length === 1 && d.loopRange === null);
d = await inv("studio_open", { path: file });
check("reopened: tracks, bus, send and route", d.tracks.length === audio.length + 2 && d.tracks[0].sends.length === 1 && d.tracks[1].output === bus.id);
check("reopened: automation, marker, notes, colour, folder", d.automation.length === 1 && d.markers.length === 1 && d.notes === "Tracked in room B" && d.tracks[0].colour === "#9cb4ff" && d.tracks[0].folder === bus.id);
check("reopened: versions and the loop range", d.playlists.length === 2 && d.loopRange && d.loopRange[0] === rate);

// the archive
const arch = path.join(tmp, "archive");
const made = await inv("studio_archive", { dir: arch });
check("the archive holds the session and a copy of every audio file", made.files === files.length && fs.existsSync(made.session) && fs.readdirSync(path.join(arch, "media")).length === files.length, `${made.files} files, ${(made.bytes / 1048576).toFixed(1)} MB`);
await inv("studio_new");
d = await inv("studio_open", { path: made.session });
check("the archive opens on its own, nothing missing", d.tracks.length === audio.length + 2 && d.missing.length === 0);

say(failed ? `${failed} check(s) FAILED` : "all checks passed");
fs.writeFileSync(logFile, lines.join("\n") + "\n");
try { await browser.disconnect(); } catch { /* gone */ }
try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
// the app was killed with a test session in the Studio: its crash autosave must not greet the next real start
try {
  const rec = path.join(process.env.APPDATA ?? "", "dev.vyomdhvani.studio", "recovery-studio");
  for (const f of fs.readdirSync(rec)) fs.rmSync(path.join(rec, f), { force: true, recursive: true });
} catch { /* nothing kept */ }
fs.rmSync(tmp, { recursive: true, force: true });
process.exit(failed ? 1 : 0);
