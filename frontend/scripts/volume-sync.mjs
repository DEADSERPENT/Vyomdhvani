// Two-way system volume sync in the running app. usage: node scripts/volume-sync.mjs  (app on :9333, no VYOM_DEVICE pin)
import { execFileSync } from "node:child_process";
import puppeteer from "puppeteer-core";

const ps = (set) => Number(execFileSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "../tools/sysvol.ps1", ...(set == null ? [] : ["-Set", String(set)])]).toString().trim());
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const browser = await puppeteer.connect({ browserURL: "http://127.0.0.1:9333", defaultViewport: null });
const page = (await browser.pages()).find((p) => p.url().includes("tauri.localhost"));
const knob = () => page.evaluate(() => { const k = document.querySelector("[role=slider][aria-label*='ystem']") ?? document.querySelector("[title*='Windows volume'] [role=slider]"); return k ? { v: k.getAttribute("aria-valuenow"), text: k.getAttribute("aria-valuetext"), dis: k.getAttribute("aria-disabled") } : null; });
const original = ps();
console.log("Windows volume at start:", original, "UI:", JSON.stringify(await knob()));
let ok = true; const check = (n, c, d) => { ok &&= c; console.log(c ? "PASS" : "FAIL", n, d ?? ""); };
ps(37); await wait(800); let k = await knob();
check("Windows → app: Windows set to 37", k && Math.abs(Number(k.v) - 37) <= 1 || /37/.test(k?.text ?? ""), JSON.stringify(k));
ps(62); await wait(800); k = await knob();
check("Windows → app: Windows set to 62", k && Math.abs(Number(k.v) - 62) <= 1 || /62/.test(k?.text ?? ""), JSON.stringify(k));
await page.focus("[title*='Windows volume'] [role=slider]");
for (let i = 0; i < 5; i++) { await page.keyboard.press("ArrowDown"); await wait(60); }
await wait(600); const w = ps(); k = await knob();
check("App → Windows: knob moved down, Windows follows", w < 62 && Math.abs(Number(k?.v) * 100 - w) <= 1, `windows=${w} ui=${JSON.stringify(k)}`);
ps(original); await wait(600);
console.log("restored Windows volume to", ps());
await browser.disconnect();
process.exit(ok ? 0 : 1);
