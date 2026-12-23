// Browser-preview check of the Studio features: import, add a bus, send, route, automation lane, marker, loop. Screenshot at the end.
// BASE, W, H, OUT.
import puppeteer from "puppeteer-core";

const BASE = process.env.BASE ?? "http://127.0.0.1:1421";
const W = Number(process.env.W ?? 1600), H = Number(process.env.H ?? 900);
const CHROME = process.env.CHROME ?? "C:/Program Files/Google/Chrome/Application/chrome.exe";
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const browser = await puppeteer.launch({ executablePath: CHROME, headless: true, args: ["--no-sandbox"] });
const page = await browser.newPage();
await page.setViewport({ width: W, height: H, deviceScaleFactor: 1 });
const errors = [];
page.on("pageerror", (e) => errors.push(String(e).slice(0, 200)));
page.on("console", (m) => { if (m.type() === "error") errors.push(m.text().slice(0, 200)); });
await page.goto(BASE, { waitUntil: "domcontentloaded", timeout: 60000 });
await wait(2500);
// the pattern goes over as text: a RegExp does not survive being sent to the page
const click = (sel, re) => page.evaluate((sel, src) => {
  const rx = new RegExp(src, "i");
  const b = [...document.querySelectorAll(sel)].find((x) => rx.test(x.textContent));
  b?.click(); return !!b;
}, sel, re.source);
const clickLabel = (label) => page.evaluate((l) => { const b = document.querySelector(`[aria-label="${l}"]`); b?.click(); return !!b; }, label);
const results = [];
const ok = (name, v) => { results.push([name, !!v]); console.log(v ? "ok  " : "FAIL", name); };

await page.evaluate(() => [...document.querySelectorAll("nav button")].find((b) => (b.title || "").startsWith("02"))?.click());
await wait(800);
for (let i = 0; i < 3; i++) { await click("button", /import/i); await wait(350); }
ok("tracks imported", (await page.$$eval('[data-testid="timeline"] .tl-head', (e) => e.length)) >= 3);

// bus, send and route
await clickLabel("Add a bus"); await wait(200); await page.keyboard.press("Enter"); await wait(300);
ok("a bus strip", (await page.$$eval(".mx-strip", (e) => e.length)) >= 5);
await page.evaluate(() => document.querySelector('button[aria-label^="Sends of"]')?.click()); await wait(250);
ok("sends popover", await page.$('[role="dialog"][aria-label^="Sends of"]'));
await page.evaluate(() => document.querySelector('[role="dialog"] [role="checkbox"]')?.click()); await wait(300);
const sends = await page.evaluate(() => document.querySelector('[role="dialog"] [role="checkbox"]')?.getAttribute("aria-checked"));
ok("send created", sends === "true");
await page.keyboard.press("Escape"); await wait(150);
const outs = await page.$$('select[aria-label^="Output of"]');
const busId = await outs[1].evaluate((s) => [...s.options].find((o) => o.value)?.value);
await outs[1].select(busId);
await wait(300);
ok("route to the bus", (await (await page.$$('select[aria-label^="Output of"]'))[1].evaluate((s) => s.value)) === busId);

// automation lane: open, add two points
await page.evaluate(() => document.querySelector('button[aria-label^="Automation of"]')?.click()); await wait(300);
const lane = await page.$('canvas[aria-label^="Level automation of"]');
ok("lane open", !!lane);
const box = await lane.boundingBox();
await page.mouse.click(box.x + 120, box.y + 20); await wait(200);
await page.mouse.click(box.x + 360, box.y + 44); await wait(300);
ok("two points", /2 points/.test(await page.evaluate(() => document.querySelector(".tl-auto-head")?.textContent ?? "")));

// marker and loop
await click("button", /^\s*Marker\s*$/); await wait(300);
ok("a marker in the list", (await page.$$eval('ul[aria-label="Markers"] li', (e) => e.length)) === 1);
await clickLabel("Loop"); await wait(300);
ok("loop is on", (await page.$eval('[aria-label="Loop"]', (b) => b.getAttribute("aria-pressed"))) === "true");
// the clip editor: select a clip, open the editor, drag the gain line down
const clipCv = await page.$('canvas[aria-label$=": clips"]');
const cb = await clipCv.boundingBox();
await page.mouse.click(cb.x + 260, cb.y + 16); await wait(300);
await click("button", /^\s*Editor\s*$/); await wait(600);
const ed = await page.$('[data-testid="clip-editor"] canvas');
ok("clip editor open", !!ed);
const eb = await ed.boundingBox();
const y0 = eb.y + 10 + 0.25 * (eb.height - 20);
await page.mouse.move(eb.x + eb.width / 2, y0);
await page.mouse.down(); await page.mouse.move(eb.x + eb.width / 2, y0 + 20, { steps: 4 }); await page.mouse.move(eb.x + eb.width / 2, y0 + 40, { steps: 4 }); await page.mouse.up(); await wait(400);
const gainText = await page.evaluate(() => document.body.innerText.match(/Clip gain\s*([-+−]?\d+\.\d)/)?.[1] ?? "none");
ok(`gain line dragged (${gainText} dB)`, gainText !== "none" && Number(gainText.replace("−", "-")) < 0);
await click("button", /^\s*Fades\s*$/); await wait(300);
await page.screenshot({ path: process.env.OUT ?? "studio-features.png" });
// the Track panel: colour, folder, a new version, notes
await page.evaluate(() => document.querySelector('button[aria-label^="Select track"]')?.click()); await wait(400);
ok("track panel", !!(await page.$('[aria-label^="Colour of"]')));
await page.evaluate(() => document.querySelector('[aria-label^="Colour of"] button[aria-label="Colour #9cb4ff"]')?.click()); await wait(300);
ok("colour set", (await page.$eval('[aria-label^="Colour of"] button[aria-label="Colour #9cb4ff"]', (b) => b.getAttribute("aria-pressed"))) === "true");
const folderSel = await page.$('select[aria-label^="Folder of"]');
const busOpt = await folderSel.evaluate((s) => [...s.options].find((o) => o.value)?.value);
await folderSel.select(busOpt); await wait(300);
ok("folder set", (await page.$eval('select[aria-label^="Folder of"]', (s) => s.value)) === busOpt);
await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /^\s*New\s*$/.test(b.textContent))?.click()); await wait(400);
ok("a second version", (await page.$$eval('select[aria-label^="Version of"] option', (o) => o.length)) === 2);
await page.evaluate(() => document.querySelector('button[aria-label^="Fold the folder"]')?.click()); await wait(300);
ok("folder can be folded", !!(await page.$('button[aria-label^="Open the folder"]')));
await page.screenshot({ path: (process.env.OUT ?? "studio-features.png").replace(".png", "-track.png") });
ok("no page errors", errors.length === 0);
if (errors.length) console.log(errors.join("\n"));
await browser.close();
process.exit(results.every(([, v]) => v) ? 0 : 1);
