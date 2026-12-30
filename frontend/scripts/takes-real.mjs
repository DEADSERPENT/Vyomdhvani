// Punch, loop takes and comping in the real application, with a real song. What the computer plays is recorded back (no microphone is
// opened), so where a take lands against the song says how well recording is lined up with what is heard.
//   VYOM_DEVICE=Realtek node scripts/takes-real.mjs <exe> <folder> <song>
// The application runs in a profile of its own inside the folder. The song is played very quietly (-46 dB) through VYOM_DEVICE.
import { spawn, execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";

const [exe, dir, given] = process.argv.slice(2, 5).map((p) => path.resolve(p));
const PORT = process.env.PORT ?? "9346";
const profile = path.join(dir, "profile"), roaming = path.join(profile, "AppData", "Roaming"), local = path.join(profile, "AppData", "Local");
for (const d of [roaming, local]) fs.mkdirSync(d, { recursive: true });
// as a WAV, so that the application and the measurement read the same samples: decoders trim the start of an AAC file differently
const song = path.join(dir, "song.wav");
execFileSync("ffmpeg", ["-v", "error", "-y", "-i", given, "-t", "60", "-ar", "48000", "-ac", "2", "-c:a", "pcm_f32le", song]);
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const env = { ...process.env, USERPROFILE: profile, APPDATA: roaming, LOCALAPPDATA: local, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`, VYOM_NO_AUTOPLAY: "1", VYOM_RECORD_LOOPBACK: "1" };
let child, browser, page;

/** Mono samples of a file at 48 kHz, from a frame on. */
const read = (file, from, frames) => {
  const raw = execFileSync("ffmpeg", ["-v", "error", "-i", file, "-af", `aresample=48000,atrim=start_sample=${Math.max(0, from)}:end_sample=${Math.max(0, from) + frames}`, "-ac", "1", "-f", "f32le", "-"], { maxBuffer: 1 << 28 });
  return new Float32Array(raw.buffer.slice(raw.byteOffset, raw.byteOffset + raw.byteLength));
};
/** How many frames later `rec` is than `ref`, by normalised correlation over +-`reach`. */
const lag = (ref, rec, reach) => {
  let best = [-2, 0];
  const n = Math.min(ref.length, rec.length) - 2 * reach;
  for (let d = -reach; d <= reach; d++) {
    let xy = 0, xx = 0, yy = 0;
    for (let i = reach; i < reach + n; i += 3) { const x = ref[i], y = rec[i + d]; xy += x * y; xx += x * x; yy += y * y; }
    const c = xy / Math.sqrt(xx * yy + 1e-30);
    if (c > best[0]) best = [c, d];
  }
  return { frames: best[1], alike: best[0] };
};

async function launch() {
  child = spawn(exe, [], { env, stdio: "ignore" });
  page = undefined;
  for (let i = 0; i < 80 && !page; i++) {
    await wait(500);
    try {
      browser = await puppeteer.connect({ browserURL: `http://127.0.0.1:${PORT}`, defaultViewport: null });
      page = (await browser.pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash"));
    } catch { /* not up yet */ }
  }
  if (!page) throw new Error("the application did not start");
  for (let i = 0; i < 60 && !(await page.evaluate(() => window.__TAURI__.window.getCurrentWindow().isVisible())); i++) await wait(250);
  await wait(1200);
  const mark = path.join(roaming, "dev.vyomdhvani.studio", "recovery-studio", "open.json");
  if (!fs.existsSync(mark) || JSON.parse(fs.readFileSync(mark, "utf8")).pid !== child.pid) throw new Error("the application did not take the profile it was given; stopped before doing anything");
}
const end = () => { try { execFileSync("taskkill", ["/PID", String(child.pid), "/F", "/T"], { stdio: "ignore" }); } catch { /* gone */ } };

try {
  await launch();
  const inv = (c, a) => page.evaluate((c, a) => window.__TAURI_INTERNALS__.invoke(c, a), c, a ?? {});
  const op = (o) => inv("studio_do", { op: o });
  const R = 48000;

  await inv("studio_new");
  let d = await inv("studio_import", { paths: [song], at: 0 });
  const music = d.tracks.find((t) => t.kind === "audio");
  await op({ op: "setTrack", id: music.id, gainDb: -46 });
  d = await op({ op: "addTrack", name: "Vocal" });
  const vocal = () => d.tracks.find((t) => t.name === "Vocal");
  const arms = [{ track: vocal().id, input: "loopback", first: 0, channels: 0 }];
  await inv("studio_save", { path: path.join(dir, "takes.vyom") });
  const file = (id) => d.media.find((m) => m.id === id).path;
  /** Where a stretch of the timeline as recorded is, against the song. */
  const against = (clips, from, frames) => {
    const c = clips.find((x) => x.start <= from && x.start + x.length >= from + frames);
    if (!c) return { frames: NaN, alike: 0 };
    return lag(read(song, from, frames), read(file(c.media), c.offset + from - c.start, frames), 9600);
  };
  const ms = (x) => `${(x.frames / 48).toFixed(2)} ms, alike ${x.alike.toFixed(3)}`;
  const record = async (at, shape, secs) => {
    const s = await inv("record_start", { arms, at, shape });
    await wait(secs * 1000 - s.frames / 48);
    const done = await inv("record_stop");
    d = done.studio;
    return { s, warnings: done.warnings };
  };

  // plainly, a punch, then takes
  let r = await record(20 * R, null, 4);
  check("a recording lands on what was heard", Math.abs(against(vocal().clips, 21 * R, 2 * R).frames) <= 96, ms(against(vocal().clips, 21 * R, 2 * R)));
  check("nothing was lost", r.warnings.length === 0, r.warnings.join("; "));
  await inv("studio_undo");

  r = await record(30 * R, { kind: "punch", start: 32 * R, end: 34 * R }, 4.6);
  const p = vocal().clips;
  check("a punch leaves only its range", p.length === 1 && p[0].start === 32 * R - 240 && p[0].start + p[0].length === 34 * R + 240, `${p.map((c) => `${c.start}+${c.length}`)}`);
  check("and it is in time", Math.abs(against(p, 32 * R, 2 * R).frames) <= 96, ms(against(p, 32 * R, 2 * R)));

  await inv("studio_set_loop", { range: [40 * R, 43 * R] });
  r = await record(40 * R, { kind: "loop", start: 40 * R, end: 43 * R }, 9.25);
  const names = d.playlists.map((x) => x.name + (x.active ? "*" : ""));
  check("each time round is a take", names.join() === "Original,Take 1,Take 2,Take 3*", names.join());
  for (const n of ["Take 1", "Take 2", "Take 3"]) {
    const list = d.playlists.find((x) => x.name === n), clips = list.active ? vocal().clips : list.clips, at = against(clips, 40.4 * R, 2 * R);
    check(`${n} is in time`, Math.abs(at.frames) <= 96, ms(at));
  }
  if (r.warnings.length) console.log(`note  the application says: ${r.warnings.join("; ")}`);
  check("the loop is as it was", d.loopRange?.join() === [40 * R, 43 * R].join());

  const from = d.playlists.find((x) => x.name === "Take 1").id;
  d = await op({ op: "comp", track: vocal().id, from, start: 41 * R, end: 42 * R });
  check("a part of a take goes into a comp", d.playlists.find((x) => x.active).name === "Comp 1" && d.playlists.length === 5);
  await inv("studio_save", { path: path.join(dir, "takes.vyom") });
  const kept = JSON.stringify([d.tracks, d.playlists]);
  await inv("studio_new");
  d = await inv("studio_open", { path: path.join(dir, "takes.vyom") });
  check("saved and opened again, the takes and the comp are the same", JSON.stringify([d.tracks, d.playlists]) === kept && d.missing.length === 0);

  // killed while recording: the take comes back where it belongs
  await inv("studio_set_loop", { range: null });
  await inv("studio_save", { path: path.join(dir, "takes.vyom") });
  await inv("record_start", { arms, at: 10 * R, shape: null });
  for (let i = 0; i < 50; i++) { await wait(100); await inv("record_status"); }
  const before = new Set(d.tracks.flatMap((t) => t.clips.map((c) => c.id)));
  try { await browser.disconnect(); } catch { /* gone */ }
  end();
  await wait(1500);
  await launch();
  // the interface brings it back by itself, unless it first asks about recovered work
  if (await inv("studio_recovery_pending")) { await inv("studio_recovery_resolve", { restore: true }); await inv("record_recover", { discard: false }); }
  let again = [];
  for (let i = 0; i < 30 && !again.length; i++) {
    await wait(200);
    d = await inv("studio_state");
    again = d.tracks.flatMap((t) => t.clips).filter((c) => c.start === 10 * R && !before.has(c.id));
  }
  check("a take cut off by a kill comes back in time", again.length > 0 && Math.abs(against(again, 11 * R, 2 * R).frames) <= 96, again.length ? ms(against(again, 11 * R, 2 * R)) : "nothing came back");
  await inv("studio_new");
} catch (e) {
  check("the run finished", false, String(e?.message ?? e));
} finally {
  try { await browser?.disconnect(); } catch { /* gone */ }
  end();
}
process.exit(bad ? 1 : 0);
