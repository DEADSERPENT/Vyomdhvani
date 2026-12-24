// The real application in a profile of its own: every launch, New, Discard and Save leave every page as on the very first launch.
//   node scripts/fresh-real.mjs <exe> <empty-dir> <song.wav> <second.wav>
// Nothing is played. Only the processes started here are stopped.
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import puppeteer from "puppeteer-core";

const [exe, home, song, second] = process.argv.slice(2).map((p) => path.resolve(p));
if (fs.existsSync(home) && fs.readdirSync(home).length) throw new Error(`${home} is not empty`);
const roaming = path.join(home, "AppData", "Roaming"), local = path.join(home, "AppData", "Local");
fs.mkdirSync(roaming, { recursive: true });
fs.mkdirSync(local, { recursive: true });
const recovery = path.join(roaming, "dev.vyomdhvani.studio", "recovery-studio");
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const env = { ...process.env, USERPROFILE: home, APPDATA: roaming, LOCALAPPDATA: local, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: "--remote-debugging-port=9345", VYOM_NO_AUTOPLAY: "1" };

let child, page, ended;
async function launch(...args) {
  child = spawn(exe, args, { stdio: "ignore", env });
  ended = false;
  const mine = child;
  mine.on("exit", () => { if (child === mine) ended = true; });
  page = null;
  for (let i = 0; i < 80 && !page; i++) {
    await wait(400);
    try { page = (await (await puppeteer.connect({ browserURL: "http://127.0.0.1:9345", defaultViewport: null })).pages()).find((p) => p.url().includes("tauri.localhost") && !p.url().includes("splash")); } catch { /* not up yet */ }
  }
  if (!page) throw new Error("the window did not come up");
  await page.waitForSelector("nav button", { timeout: 20000 });
  await wait(3500);
}
const invoke = (cmd, args) => page.evaluate((c, a) => window.__TAURI_INTERNALS__.invoke(c, a), cmd, args ?? {});
const goto = async (n) => { await page.evaluate((n) => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith(n)).click(), n); await wait(500); };
const click = async (sel, re) => {
  const hit = await page.evaluate((sel, re) => { const el = [...document.querySelectorAll(sel)].find((x) => [x.getAttribute("aria-label"), x.textContent].some((t) => t && new RegExp(re, "i").test(t.trim()))); el?.click(); return !!el; }, sel, re);
  if (!hit) throw new Error(`nothing to click: ${sel} ${re}`);
  await wait(500);
};
/** Everything written and every control's value, page by page. Live readings are not part of the work. */
async function pages() {
  const out = {};
  for (const n of ["08", "01", "02", "03", "04", "05", "06", "07"]) {
    await goto(n);
    await wait(500);
    out[n] = await page.evaluate(() => {
      const m = document.querySelector("main") ?? document.body;
      const controls = [...m.querySelectorAll("input,select,[role=slider],[role=switch],[role=radio],[aria-pressed]")].map((e) => [e.getAttribute("aria-label") ?? "", e.value ?? "", e.getAttribute("aria-valuenow") ?? "", e.getAttribute("aria-checked") ?? "", e.getAttribute("aria-pressed") ?? ""].join("|"));
      return [...m.innerText.split("\n").map((t) => t.trim()).filter(Boolean), ...controls];
    });
  }
  return out;
}
const differs = (a, b) => Object.keys(a).flatMap((n) => {
  const x = a[n].filter((t) => !b[n].includes(t)), y = b[n].filter((t) => !a[n].includes(t));
  return x.length || y.length ? [`${n}: was ${JSON.stringify(x.slice(0, 4))} now ${JSON.stringify(y.slice(0, 4))}`] : [];
});
const same = (name, now) => { const d = differs(first, now); check(name, d.length === 0, d.join(" ; ").slice(0, 900)); };
const asked = () => page.evaluate(() => document.querySelector("#leave-title")?.textContent ?? null);
const recoveryAsked = () => page.evaluate(() => [...document.querySelectorAll("[role=alertdialog],[role=dialog]")].map((d) => d.innerText).join(" | "));
const close = async () => { page.evaluate(() => window.__TAURI_INTERNALS__.invoke("plugin:window|close", { label: "main" })).catch(() => {}); await wait(1500); };
const gone = async () => { for (let i = 0; i < 30 && !ended; i++) await wait(300); return ended; };
const kept = () => (fs.existsSync(recovery) ? fs.readdirSync(recovery).filter((f) => f !== "open.json").length : 0);
async function busy() {
  await goto("01");
  await click("[role=radiogroup][aria-label=Mode] [role=radio]", "^3d");
  await goto("02");
  await invoke("studio_import", { paths: [second], at: null });
  await wait(400);
}

let first;
try {
  await launch();
  first = await pages();
  await close();
  check("with nothing done, closing closes at once", await gone());

  // a file, a mode, and what an earlier version left behind with work in it
  await launch(song);
  await busy();
  await page.evaluate(() => localStorage.setItem("vyomdhvani.settings.v1", JSON.stringify({ params: { gainDb: -11 }, mode: { kind: "upmix" }, queue: ["C:\\x.wav"], layoutActive: true })));
  const dirty = await pages();
  check("the pages show the work", differs(first, dirty).length >= 3, `${differs(first, dirty).length} pages changed`);

  await close();
  check("closing with unsaved work asks", /Save/.test((await asked()) ?? "") && !ended, (await asked()) ?? "not asked");
  check("the work is kept while it is being asked", kept() > 0, `${kept()} autosaves`);
  await page.screenshot({ path: path.join(home, "ask.png") });
  await page.keyboard.press("Escape"); await wait(500);
  check("Escape stays, with the work still there", !ended && (await asked()) === null && (await invoke("studio_state")).tracks.length === 2);

  await goto("02");
  await click("main button", "^new session$"); await wait(700);
  check("New session asks", (await asked()) !== null);
  await click("[role=alertdialog] button", "^discard$"); await wait(1500);
  same("New session and Discard: every page is as on the first launch", await pages());
  check("the discarded work is not kept for recovery", kept() === 0, `${kept()} autosaves`);

  await busy();
  await close();
  await click("[role=alertdialog] button", "^discard$").catch(() => {});
  check("closing and Discard closes", await gone());
  check("nothing is left to recover", kept() === 0, `${kept()} autosaves`);

  await launch();
  check("the next launch offers nothing", (await recoveryAsked()) === "", await recoveryAsked());
  same("the next launch: every page is as on the first", await pages());

  // Save: the session has a file, so no dialog of Windows is needed
  const file = path.join(home, "Song.vydsession");
  await busy();
  await invoke("studio_save", { path: file });
  const before = fs.readFileSync(file, "utf8");
  await invoke("studio_import", { paths: [song], at: null });
  await goto("02");
  await click("main button", "^new session$"); await wait(700);
  await click("[role=alertdialog] button", "^save$"); await wait(1800);
  check("New session and Save writes the file first", fs.readFileSync(file, "utf8") !== before && JSON.parse(fs.readFileSync(file, "utf8")) !== null);
  same("New session and Save: every page is as on the first launch", await pages());

  await busy();
  await invoke("studio_save", { path: file });
  await close();
  check("closing with saved work does not ask", await gone());

  // ended while it was asking: the work is offered, and Discard starts afresh
  await launch();
  same("after a saved close: every page is as on the first launch", await pages());
  await busy();
  await close();
  child.kill(); await gone(); await wait(800);
  await launch();
  check("work the user never answered about is offered again", /discard/i.test(await recoveryAsked()), (await recoveryAsked()).replace(/\s+/g, " ").slice(0, 120));
  await click("[role=alertdialog] button,[role=dialog] button", "^discard"); await wait(1500);
  same("Discard at start: every page is as on the first launch", await pages());
  await close();
  check("and it closes", await gone());
} catch (e) {
  check("the run finished", false, String(e));
} finally { if (!ended) child.kill(); }
console.log(bad ? `${bad} failed` : "all passed");
process.exit(bad ? 1 : 0);
