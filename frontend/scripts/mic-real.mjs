// A recording made with a real microphone, lined up with what the speakers played, in the real application.
//   VYOM_DEVICE=Realtek VYOM_RECORD_INPUT=Realtek node scripts/mic-real.mjs <exe> <empty folder>
// PLAYS SOUND AND OPENS THE MICROPHONE: three rounds of ten short chirps, one to measure and two recordings. Ask first.
// What the microphone recorded is deleted at the end. The application runs in a profile of its own inside the folder.
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";

const [exe, dir] = process.argv.slice(2, 4).map((p) => path.resolve(p));
const want = process.env.VYOM_RECORD_INPUT, out = process.env.VYOM_DEVICE;
if (!want || !out) { console.log("name the output and the input: VYOM_DEVICE and VYOM_RECORD_INPUT"); process.exit(2); }
if (fs.existsSync(dir) && fs.readdirSync(dir).length) { console.log("the folder is not empty"); process.exit(2); }
const PORT = process.env.PORT ?? "9347", R = 48000;
const profile = path.join(dir, "profile"), roaming = path.join(profile, "AppData", "Roaming"), local = path.join(profile, "AppData", "Local");
for (const d of [roaming, local]) fs.mkdirSync(d, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };

const T = 0.012, sound = Float32Array.from({ length: T * R }, (_, i) => { const x = i / R; return Math.sin(Math.PI * x / T) ** 2 * Math.sin(2 * Math.PI * (1000 * x + (5000 * x * x) / (2 * T))); });
const at = Array.from({ length: 10 }, (_, k) => (k + 1) * R / 2);
const pcm = new Float32Array(6 * R);
for (const a of at) sound.forEach((v, i) => { pcm[a + i] = v * 0.25; });
const chirps = path.join(dir, "chirps.wav");
execFileSync("ffmpeg", ["-v", "error", "-y", "-f", "f32le", "-ar", String(R), "-ac", "1", "-i", "-", "-af", "pan=stereo|c0=c0|c1=c0", "-c:a", "pcm_f32le", chirps], { input: Buffer.from(pcm.buffer) });

const env = { ...process.env, USERPROFILE: profile, APPDATA: roaming, LOCALAPPDATA: local, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`, VYOM_NO_AUTOPLAY: "1" };
const child = spawn(exe, [], { env, stdio: "ignore" });
let browser;
const takes = [];
try {
  let page;
  for (let i = 0; i < 80 && !page; i++) {
    await wait(500);
    try {
      browser = await puppeteer.connect({ browserURL: `http://127.0.0.1:${PORT}`, defaultViewport: null });
      page = (await browser.pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash"));
    } catch { /* not up yet */ }
  }
  if (!page) throw new Error("the application did not start");
  await wait(2500);
  const mark = path.join(roaming, "dev.vyomdhvani.studio", "recovery-studio", "open.json");
  if (!fs.existsSync(mark) || JSON.parse(fs.readFileSync(mark, "utf8")).pid !== child.pid) throw new Error("the application did not take the profile it was given; stopped before doing anything");
  const inv = (c, a) => page.evaluate((c, a) => window.__TAURI_INTERNALS__.invoke(c, a), c, a ?? {});
  const input = (await inv("record_inputs")).find((i) => i.name.includes(want));
  if (!input) throw new Error("no input has that name");
  console.log(`input: ${input.name}`);
  await inv("studio_new");
  let d = await inv("studio_import", { paths: [chirps], at: 0 });
  await inv("studio_do", { op: { op: "addTrack", name: "Vocal" } });
  await inv("studio_save", { path: path.join(dir, "mic.vyom") });
  check("nothing is remembered before measuring", (await inv("record_delay", { input: input.id })) === null);

  const m = await inv("record_measure", { input: input.id });
  check("the delay is measured", m.heard >= 6, `${m.delayMs.toFixed(2)} ms, middle half within ${m.spreadMs.toFixed(2)} ms, ${m.heard} heard: ${m.eachMs.map((x) => x.toFixed(1)).join(" ")}`);
  const kept = await inv("record_delay", { input: input.id });
  check("and remembered", kept !== null && Math.abs(kept - m.delayMs) < 0.01, `${kept}`);

  for (const round of [1, 2]) {
    d = await inv("studio_state");
    const id = d.tracks.find((t) => t.name === "Vocal").id;
    await inv("record_start", { arms: [{ track: id, input: input.id, first: 0, channels: 0 }], at: 0, shape: null });
    await wait(5900);
    const done = await inv("record_stop");
    d = done.studio;
    const c = d.tracks.find((t) => t.name === "Vocal").clips.at(-1), file = d.media.find((x) => x.id === c.media).path;
    takes.push(file);
    const raw = execFileSync("ffmpeg", ["-v", "error", "-i", file, "-af", `pan=mono|c0=c0,aresample=${R}`, "-f", "f32le", "-"], { maxBuffer: 1 << 28 });
    const rec = new Float32Array(raw.buffer.slice(raw.byteOffset, raw.byteOffset + raw.byteLength));
    const late = [];
    for (const a of at) {
      const all = [];
      for (let k = -0.06 * R; k < 0.12 * R; k++) {
        const p = c.offset + a - c.start + k;
        if (p < 0 || p + sound.length > rec.length) continue;
        let s = 0;
        for (let i = 0; i < sound.length; i++) s += sound[i] * rec[p + i];
        all.push([Math.abs(s), k / 48]);
      }
      if (!all.length) continue;
      all.sort((x, y) => y[0] - x[0]);
      if (all[0][0] > 8 * all[all.length >> 1][0]) late.push(all[0][1]);
    }
    const mid = [...late].sort((x, y) => x - y)[late.length >> 1];
    check(`recording ${round} with the microphone is in time`, late.length >= 6 && Math.abs(mid) <= 2, `${mid?.toFixed(2)} ms, each ${late.map((x) => x.toFixed(1)).join(" ")}`);
    check(`recording ${round} lost nothing`, done.warnings.length === 0, done.warnings.join("; "));
    await inv("studio_undo");
  }
  await inv("studio_new");
} catch (e) {
  check("the run finished", false, String(e?.message ?? e));
} finally {
  try { await browser?.disconnect(); } catch { /* gone */ }
  try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ }
  await wait(500);
  // only the files this run recorded, inside its own folder
  for (const f of takes) if (path.resolve(f).startsWith(dir + path.sep)) fs.rmSync(f, { force: true });
  const left = fs.readdirSync(dir, { recursive: true }).filter((f) => / take \d+.*\.wav$/.test(String(f)));
  console.log(left.length ? `microphone files left: ${left.join(", ")}` : "the microphone recordings are deleted");
}
process.exit(bad ? 1 : 0);
