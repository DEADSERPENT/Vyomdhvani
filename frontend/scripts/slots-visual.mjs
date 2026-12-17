// Screenshots both SlotBar locations (Equalizer header, DSP Signal Chain) at desktop and small window sizes.
//   node scripts/slots-visual.mjs [shotDir]   (app launched with --remote-debugging-port=9333)
import { page, browser, wait, nav, bar, click, shot } from "./slots-check.mjs";

const preset = (name) => page.evaluate((n) => [...document.querySelectorAll("button")].find((b) => b.textContent.trim().toLowerCase() === n)?.click(), name);
const session = await page.createCDPSession();
const { windowId } = await session.send("Browser.getWindowForTarget");
const size = async (width, height) => { await session.send("Browser.setWindowBounds", { windowId, bounds: { windowState: "normal", width, height } }); await wait(700); };

await size(1440, 900);
await nav("04"); await wait(600);
await click("Clear both"); await wait(200);
await preset("warm"); await click("Store the current settings in A"); await wait(200);
await preset("bright"); await click("Store the current settings in B"); await wait(200);
await preset("cinema"); await wait(300);                       // B* edited, A≠B shown

const report = {};
for (const [w, h] of [[1440, 900], [1100, 760], [900, 640]]) {
  await size(w, h);
  for (const [id, label] of [["04", "eq"], ["05", "dsp"]]) {
    await nav(id); await wait(600);
    const b = await bar();
    report[`${label}@${w}`] = b && { rect: [Math.round(b.rect.x), Math.round(b.rect.y), Math.round(b.rect.width), Math.round(b.rect.height)], overflow: b.scrollW > b.clientW, a: b.a.text, bb: b.b.text, diff: b.diff, winW: await page.evaluate(() => innerWidth), pageOverflowX: await page.evaluate(() => document.documentElement.scrollWidth > innerWidth) };
    await shot(`slotbar-${label}-${w}`);
  }
}
console.log(JSON.stringify(report, null, 1));
await size(1440, 900);
await browser.disconnect();
