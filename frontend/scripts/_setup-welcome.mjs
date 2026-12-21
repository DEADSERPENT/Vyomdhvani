import puppeteer from "puppeteer-core";
import path from "node:path";
const chrome = ["C:/Program Files/Google/Chrome/Application/chrome.exe", "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe"].find((p) => { try { return true; } catch { return true; } });
const b = await puppeteer.launch({ executablePath: process.env.CHROME ?? chrome, headless: true, defaultViewport: { width: 960, height: 600 } });
const p = await b.newPage();
const out = path.resolve(process.argv[2]);
for (const s of ["welcome", "customize"]) {
  await p.goto(`file:///E:/PROJECTS/Vyomdhvani/setup/ui/index.html?screen=${s}`);
  await new Promise((r) => setTimeout(r, 2500));
  await p.screenshot({ path: path.join(out, `demo-${s}.png`) });
  console.log(s, /administrator|your account only|\bMB\b/i.test(await p.evaluate(() => document.body.innerText)) ? "HAS notes/MB" : "clean");
}
await b.close();
