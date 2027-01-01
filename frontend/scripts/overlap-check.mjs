// Questions and notices never overlap anything they should not: one question at a time, above every pop-up, inside the window.
//   npx vite --port 1420   then   node scripts/overlap-check.mjs [folder for screenshots]
import puppeteer from "puppeteer-core";
import path from "node:path";
const out = process.argv[2], URL = process.env.URL ?? "http://localhost:1420";
const b = await puppeteer.launch({ executablePath: process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe", headless: true });
let bad = 0;
const check = (n, ok, d = "") => { console.log(`${ok ? "pass" : "FAIL"}  ${n}${d ? `  (${d})` : ""}`); if (!ok) bad++; };
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
try {
  const page = await b.newPage();
  await page.goto(URL); await page.waitForSelector("nav button"); await wait(1500);
  const set = (s) => page.evaluate(async (s) => { const m = await import("/src/lib/store.ts"); m.store.set(s); }, s);
  const long = "A_very_long_project_name_without_any_spaces_".repeat(4);
  const studio = { name: long, savedAt: 1798799304, tracks: 1, clips: 0, path: "x", missing: 3 };
  const pages = { savedAt: 1798799304, session: { name: long, queue: [] } };
  const leaving = { name: long, why: "close" };
  // stand-ins with the real classes of everything that floats, over the middle of the window
  await page.evaluate(() => { for (const c of ["cs-panel", "sends-pop", "bus-menu", "sb-ghost", "rt-wire"]) { const e = document.createElement("div"); e.className = c; e.style.cssText = "position:fixed;left:30%;top:30%;bottom:auto;width:40%;height:40%"; e.textContent = c; document.body.append(e); } });
  for (const [w, h] of [[1280, 680], [1707, 902], [2560, 1380]]) {
    await page.setViewport({ width: w, height: h });
    for (const [name, state, title] of [
      ["studio recovery", { recovery: null, studioRecovery: studio, leaving: null }, "studio-recovery-title"],
      ["both recoveries", { recovery: pages, studioRecovery: studio, leaving: null }, "recovery-title"],
      ["leaving, with both waiting", { recovery: pages, studioRecovery: studio, leaving }, "leave-title"],
    ]) {
      await set(state); await wait(250);
      const r = await page.evaluate(() => {
        const q = [...document.querySelectorAll('[role="alertdialog"]')], box = q[0]?.firstElementChild, k = box?.getBoundingClientRect();
        const top = []; if (k) for (let i = 1; i < 10; i++) for (let j = 1; j < 10; j++) top.push(box.contains(document.elementFromPoint(k.left + k.width * i / 10, k.top + k.height * j / 10)));
        const parts = box ? [...box.querySelectorAll("h2, p, button")].map((e) => e.getBoundingClientRect()) : [];
        const hit = parts.some((a, i) => parts.some((c, j) => j > i && a.left < c.right - 1 && c.left < a.right - 1 && a.top < c.bottom - 1 && c.top < a.bottom - 1));
        return { n: q.length, title: q[0]?.getAttribute("aria-labelledby"), top: top.every(Boolean), inside: !!k && k.left >= 0 && k.top >= 0 && k.right <= innerWidth && k.bottom <= innerHeight, wide: box ? box.scrollWidth <= box.clientWidth : false, hit, focus: !!box?.contains(document.activeElement) };
      });
      check(`${w} x ${h}: ${name}`, r.n === 1 && r.title === title && r.top && r.inside && r.wide && !r.hit && r.focus, JSON.stringify(r));
      if (out) await page.screenshot({ path: path.join(out, `q-${w}-${name.replace(/\W+/g, "-")}.png`) });
    }
  }
} catch (e) { check("run", false, String(e)); } finally { await b.close(); }
console.log(bad ? `${bad} failed` : "all passed"); process.exit(bad ? 1 : 0);
