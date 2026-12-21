// Real-application proof of the studio's autosave and crash recovery (M2). Launches the built Vyomdhvani.exe, builds a session from
// the eight tracks in Test Audio/ with real edits, kills the process (no clean exit), starts it again and checks what comes back.
//   node scripts/studio-recovery-real.mjs <exe> <log>
// Nothing is played: no audio reaches the output.
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import puppeteer from "puppeteer-core";

const exe = path.resolve(process.argv[2] ?? "../dist/Vyomdhvani.exe");
const logFile = path.resolve(process.argv[3] ?? "studio-recovery.log");
const here = path.dirname(fileURLToPath(import.meta.url));
const audioDir = path.resolve(here, "../../Test Audio");
const files = fs.readdirSync(audioDir).filter((f) => /\.(mp3|m4a|flac|wav|ogg)$/i.test(f)).sort().map((f) => path.join(audioDir, f));
const recDir = path.join(process.env.APPDATA, "dev.vyomdhvani.studio", "recovery-studio");
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const lines = [];
const say = (s) => { lines.push(s); console.log(s); };
let failed = 0;
const check = (ok, what, detail = "") => { say(`${ok ? "PASS" : "FAIL"}  ${what}${detail ? `  (${detail})` : ""}`); if (!ok) failed++; };

const launch = async () => {
  const child = spawn(exe, [], { env: { ...process.env, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9333", VYOM_NO_AUTOPLAY: "1", VYOM_DEVICE: "Realtek", VYOM_VOLUME: "0.05" }, stdio: "ignore", detached: false });
  let page;
  for (let i = 0; i < 60 && !page; i++) {
    await wait(500);
    try {
      const browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null });
      page = (await browser.pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash"));
      if (page) { await wait(2500); return { child, browser, page }; }
      await browser.disconnect();
    } catch { /* not up yet */ }
  }
  throw new Error("the application did not start");
};
const kill = (child) => { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); };
const call = (page, cmd, args = {}) => page.evaluate((cmd, args) => window.__TAURI_INTERNALS__.invoke(cmd, args), cmd, args);
const folder = () => (fs.existsSync(recDir) ? fs.readdirSync(recDir).sort() : []);
const autosaves = () => folder().filter((f) => f.startsWith("autosave-"));
const shape = (d) => JSON.stringify({ tracks: d.tracks, tempo: d.tempo, media: d.media.map((m) => ({ id: m.id, path: m.path })) });

say(`M2 studio autosave and crash recovery: real application run, ${new Date().toDateString()}`);
say(`${path.basename(exe)} (Windows, WebView2), ${files.length} tracks from Test Audio, real process kills. Nothing is played.`);
say("");

// ---- run 1: build a session, edit it, kill the process
fs.rmSync(recDir, { recursive: true, force: true });
let { child, browser, page } = await launch();
check(autosaves().length === 0, "no autosave exists before any work", JSON.stringify(folder()));
await call(page, "studio_import", { paths: files, at: null });
let d = await call(page, "studio_state");
const audio = d.tracks.filter((t) => t.kind === "audio");
check(audio.length === files.length, `all ${files.length} files import onto their own tracks`);
const c0 = audio[0].clips[0], c1 = audio[1].clips[0], c2 = audio[2].clips[0];
const op = async (o) => { d = await call(page, "studio_do", { op: o }); };
await op({ op: "split", clip: c0.id, at: 480_000 });
const right = (await call(page, "studio_state")).tracks.flatMap((t) => t.clips).find((c) => c.start === 480_000 && c.id !== c0.id);
await op({ op: "move", clip: right.id, start: 960_000, track: null });
await op({ op: "fades", clip: right.id, fadeIn: 4800, fadeOut: 9600 });
await op({ op: "gain", clip: c1.id, db: -7.5 });
await op({ op: "mute", clip: c2.id, mute: true });
await op({ op: "crossfade", first: c0.id, second: right.id, length: 12000 }).catch(() => {});
await op({ op: "setTrack", id: audio[3].id, name: "Vocal bus test", gainDb: -4, pan: -0.35, mute: null, solo: null });
await op({ op: "setTrack", id: audio[4].id, name: null, gainDb: null, pan: 0.6, mute: false, solo: true });
await op({ op: "tempo", bpm: 96, numerator: 6, denominator: 8 });
const before = await call(page, "studio_state");
check(before.dirty && before.history.length >= 9, "the session has real unsaved edits", `${before.history.length} history steps`);
await wait(5000);
check(autosaves().length >= 1, "the autosave appeared within a few seconds of the last edit", JSON.stringify(folder()));
const kept = fs.readFileSync(path.join(recDir, autosaves().at(-1)));
check(kept.length > 500, "the autosave holds the session", `${kept.length} bytes`);
// one more edit so a second generation exists, then a last one that will be 'newest'
await op({ op: "mute", clip: c1.id, mute: true });
await wait(4500);
const second = await call(page, "studio_state");
check(autosaves().length >= 2, "each change is kept as a new generation", `${autosaves().length} files`);
await browser.disconnect();
kill(child);
await wait(1500);
check(autosaves().length >= 2 && folder().includes("open.json"), "after the kill the autosaves and the marker are still there", JSON.stringify(folder()));

// ---- run 2: the next start offers the work back; restore it
({ child, browser, page } = await launch());
const offer = await call(page, "studio_recovery_pending");
check(!!offer && offer.tracks === files.length, "the next start offers the work back", offer ? `${offer.name}: ${offer.tracks} tracks, ${offer.clips} clips, ${offer.missing} missing` : "none");
const dialog = await page.evaluate(() => document.querySelector('[role="alertdialog"]')?.textContent ?? "");
check(/Restore your studio session/.test(dialog), "the interface shows the restore prompt", dialog.slice(0, 80));
await page.evaluate(() => [...document.querySelectorAll('[role="alertdialog"] button')].find((b) => /^restore$/i.test(b.textContent.trim()))?.click());
await wait(15000);
const after = await call(page, "studio_state");
check(shape(after) === shape(second), "every track, clip, edit, pan, level, mute and tempo is exactly as it was before the kill");
check(after.dirty, "the restored session is marked unsaved");
check(after.missing.length === 0, "every audio file was found and read again");
const peaks = await call(page, "studio_waveform", { media: after.media[0].id, from: 0, to: 480_000, buckets: 64 });
check(peaks.some((v) => Math.abs(v) > 0.01), "the restored clips have their audio back", `${peaks.length} peak values`);
check(!(await page.evaluate(() => !!document.querySelector('[role="alertdialog"]'))), "the prompt is gone");
check((await page.evaluate(() => document.querySelector("nav button[aria-current=page]")?.title ?? "")).startsWith("03"), "the Studio page is shown");
check(autosaves().length === 1 && autosaves()[0] === "autosave-0000000001.vydsession", "the old copies are cleared, and the restored (still unsaved) work is kept afresh", JSON.stringify(folder()));

// ---- run 2 continues: more work, then a kill with the newest autosave damaged
await call(page, "studio_do", { op: { op: "gain", clip: c2.id, db: -3 } });
await wait(4500);
const good = await call(page, "studio_state");
await call(page, "studio_do", { op: { op: "delete", clip: c2.id } });
await wait(4500);
const gens = autosaves();
check(gens.length >= 2, "two generations exist after more work", JSON.stringify(gens));
await browser.disconnect();
kill(child);
await wait(1500);
const newest = path.join(recDir, autosaves().at(-1));
const bytes = fs.readFileSync(newest);
fs.writeFileSync(newest, bytes.subarray(0, Math.floor(bytes.length / 2)));
say(`        (the newest autosave was cut in half: ${path.basename(newest)})`);

// ---- run 3: the damaged one is passed over
({ child, browser, page } = await launch());
const offer2 = await call(page, "studio_recovery_pending");
check(!!offer2, "a damaged newest autosave does not block recovery");
await page.evaluate(() => [...document.querySelectorAll('[role="alertdialog"] button')].find((b) => /^restore$/i.test(b.textContent.trim()))?.click());
await wait(15000);
const after2 = await call(page, "studio_state");
check(shape(after2) === shape(good), "the one before it comes back: the state just before the last delete");
await browser.disconnect();
// a normal close with unsaved work keeps it for the next start
execFileSync("powershell", ["-NoProfile", "-Command", `(Get-Process Vyomdhvani -ErrorAction SilentlyContinue) | ForEach-Object { $_.CloseMainWindow() | Out-Null }`], { stdio: "ignore" });
await wait(4000);
check(autosaves().length >= 1, "a normal close with unsaved work keeps it for the next start", JSON.stringify(folder()));
try { execFileSync("taskkill", ["/IM", "Vyomdhvani.exe", "/F"], { stdio: "ignore" }); } catch { /* already closed */ }

// ---- run 4: save, then a normal close leaves nothing
({ child, browser, page } = await launch());
const offer3 = await call(page, "studio_recovery_pending");
check(!!offer3, "work left by a normal close is offered at the next start");
await page.evaluate(() => [...document.querySelectorAll('[role="alertdialog"] button')].find((b) => /^restore$/i.test(b.textContent.trim()))?.click());
await wait(15000);
const saveTo = path.join(os.tmpdir(), "vyom-recovery-proof.vydsession");
fs.rmSync(saveTo, { force: true });
await call(page, "studio_save", { path: saveTo });
check(fs.existsSync(saveTo), "saving writes the session file");
const savedBytes = fs.readFileSync(saveTo);
await browser.disconnect();
execFileSync("powershell", ["-NoProfile", "-Command", `(Get-Process Vyomdhvani -ErrorAction SilentlyContinue) | ForEach-Object { $_.CloseMainWindow() | Out-Null }`], { stdio: "ignore" });
await wait(4000);
check(autosaves().length === 0 && !folder().includes("open.json"), "after a save and a normal close nothing is left to recover", JSON.stringify(folder()));
check(Buffer.compare(fs.readFileSync(saveTo), savedBytes) === 0, "the saved session file is untouched by recovery");
try { execFileSync("taskkill", ["/IM", "Vyomdhvani.exe", "/F"], { stdio: "ignore" }); } catch { /* already closed */ }
fs.rmSync(saveTo, { force: true });

say("");
say(failed ? `${failed} CHECK(S) FAILED` : "all checks passed");
fs.writeFileSync(logFile, lines.join("\n") + "\n");
process.exit(failed ? 1 : 0);
