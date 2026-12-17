// Full A/B slot workflow against the running desktop app. See slots-check.mjs for the launch recipe.
import { page, browser, wait, nav, bar, click, clickSlot, shot, check, results, OUT } from "./slots-check.mjs";
import fs from "node:fs";

// Record every parameter set that reaches the engine over Tauri's IPC transport (invoke itself is frozen).
await page.evaluate(() => {
  window.__spy = { sets: [], errors: [] };
  if (window.__hooked) return;
  window.__hooked = true;
  const of = window.fetch.bind(window);
  window.fetch = (u, o) => {
    const url = String(u?.url ?? u);
    const isSet = /set_params/.test(url);
    if (isSet && typeof o?.body === "string") { try { window.__spy.sets.push(JSON.parse(o.body).params); } catch { window.__spy.errors.push("unparsable body"); } }
    const p = of(u, o);
    if (isSet) p.then((r) => { if (!r.ok) window.__spy.errors.push("HTTP " + r.status); }, (e) => window.__spy.errors.push(String(e)));
    return p;
  };
});

const engineLast = () => page.evaluate(() => { const s = window.__spy.sets.at(-1); return s ? { gainDb: s.gainDb, eq: s.eq.map((b) => b.gainDb), comp: s.fx?.comp?.enabled } : null; });
const engineErrors = () => page.evaluate(() => window.__spy.errors.length);
const uiGain = () => page.evaluate(() => document.querySelector(".fader [role=slider]")?.getAttribute("aria-valuetext"));
const uiEqActive = () => page.evaluate(() => [...document.querySelectorAll(".chip")].map((c) => c.textContent.trim()).find((t) => /active|flat/i.test(t)));
const uiComp = () => page.evaluate(() => document.querySelector("button[role=switch][aria-label^='Compressor']")?.getAttribute("aria-checked"));
const preset = (name) => page.evaluate((n) => [...document.querySelectorAll("button")].find((b) => b.textContent.trim().toLowerCase() === n)?.click(), name);
const key = async (k, n = 1) => { for (let i = 0; i < n; i++) { await page.keyboard.press(k); await wait(30); } };
const setGain = async (db) => { await page.focus(".fader [role=slider]"); for (let i = 0; i < 80; i++) { const v = parseFloat((await uiGain()).replace("−", "-")); if (Math.abs(v - db) < 0.05) return; await page.keyboard.press(v < db ? "ArrowUp" : "ArrowDown"); await wait(15); } };
const toggleComp = async () => { await nav("05"); await wait(500); await page.evaluate(() => document.querySelector("button[role=switch][aria-label^='Compressor']").click()); await wait(300); await nav("04"); await wait(500); };
const setComp = async (want) => { await nav("05"); await wait(400); const cur = await uiComp(); await nav("04"); await wait(300); if ((cur === "true") !== want) await toggleComp(); };
const undo = () => page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /undo/i.test(b.title + b.getAttribute("aria-label")))?.click());
const redo = () => page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /redo/i.test(b.title + b.getAttribute("aria-label")))?.click());
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const state = async () => { await wait(250); return { engine: await engineLast(), gain: await uiGain(), eq: await uiEqActive() }; };
const sameState = (x, y) => same(x.engine, y.engine) && x.gain === y.gain && x.eq === y.eq;
const log = (...a) => console.log("   ", ...a);

await nav("04"); await wait(600);
await click("Clear both"); await wait(200);
await preset("flat"); await setGain(0); await setComp(false);

// --- build configuration A
await preset("warm"); await setGain(3); await setComp(true);
const SA = await state(); log("A =", JSON.stringify(SA));
await click("Store the current settings in A"); await wait(200);
let b = await bar();
check("Store A: A becomes active, no edit marker", b.a.on && b.a.text === "A" && !b.b.on, JSON.stringify([b.a, b.b]));
check("Store A: A≠B readout empty while B is empty", b.diff === "");

// --- build configuration B
await preset("bright"); await setGain(-4); await setComp(false);
const SB = await state(); log("B =", JSON.stringify(SB));
b = await bar();
check("Editing after storing A shows the edit marker on A", b.a.text === "A*", b.a.text);
await click("Store the current settings in B"); await wait(200);
b = await bar();
check("Store B: B active, A inactive, no markers", b.b.on && b.b.text === "B" && !b.a.on && b.a.text === "A", JSON.stringify([b.a, b.b]));
check("A and B hold different settings (distinct states built)", !sameState(SA, SB));
check("A≠B readout lists EQ, effects and gain", /EQ/.test(b.diff) && /effects/.test(b.diff) && /gain/.test(b.diff), b.diff);
await nav("04"); await wait(400); await shot("eq-slotbar-both-stored");

// --- edit after storing must not mutate the snapshot
await preset("cinema"); await wait(200);
b = await bar();
check("Edit after storing B shows B*", b.b.text === "B*", b.b.text);
check("Edit after storing B shows B* and leaves A readout intact", /A≠B/.test(b.diff), b.diff);

// --- recall A, recall B
await clickSlot("A"); const RA = await state();
b = await bar();
check("Recall A: controls and engine match what was stored", sameState(RA, SA), JSON.stringify({ RA, SA }));
check("Recall A: A active without marker", b.a.on && b.a.text === "A" && b.b.text === "B");
await clickSlot("B"); const RB = await state();
b = await bar();
check("Recall B: equals the B stored before the later 'Cinema' edit (snapshot not mutated)", sameState(RB, SB), JSON.stringify({ RB, SB }));
check("Recall B: B active without marker", b.b.on && b.b.text === "B");

// --- undo / redo after recall
await clickSlot("A"); await wait(300);
await undo(); const U = await state();
check("Undo after recalling A returns to the previous settings (B)", sameState(U, SB), JSON.stringify({ U, SB }));
await redo(); const R = await state();
check("Redo re-applies A", sameState(R, SA), JSON.stringify({ R, SA }));

// --- copy A -> B
await click("Copy A to B"); await wait(200);
b = await bar();
check("Copy A→B: A≠B readout clears", b.diff === "", b.diff);
await clickSlot("B"); const CB = await state();
check("Copy A→B: B now recalls A's settings", sameState(CB, SA), JSON.stringify({ CB, SA }));

// --- swap
await preset("bright"); await setGain(-4); await setComp(false);
await click("Store the current settings in B"); await wait(200);          // B = SB again, A = SA
await click("Swap A and B"); await wait(200);
b = await bar();
check("Swap: active marker moves to the other slot", b.a.on && !b.b.on, JSON.stringify([b.a.on, b.b.on]));
await clickSlot("A"); const SW_A = await state();
await clickSlot("B"); const SW_B = await state();
check("Swap: A now holds B's settings", sameState(SW_A, SB), JSON.stringify({ SW_A, SB }));
check("Swap: B now holds A's settings", sameState(SW_B, SA), JSON.stringify({ SW_B, SA }));

// --- Bench: recall while the processed-vs-original toggle is on
await clickSlot("A"); await wait(300);                                     // A holds SB now
await nav("01"); await wait(600);
const benchB = () => page.evaluate(() => [...document.querySelectorAll("[aria-label='A/B comparison'] button")].find((x) => x.textContent.trim() === "B"));
await page.evaluate(() => [...document.querySelectorAll("[aria-label='A/B comparison'] button")].find((x) => x.textContent.trim() === "B").click());
await wait(5000);
const abOn = await page.evaluate(() => [...document.querySelectorAll("[aria-label='A/B comparison'] button")].find((x) => x.textContent.trim() === "B").getAttribute("aria-pressed"));
const abText = await page.evaluate(() => document.querySelector("[aria-label='A/B comparison']").textContent);
check("Bench B (original) engaged with measured match", abOn === "true" && /dB match/.test(abText), abText);
const rawGain = await page.evaluate(() => window.__spy.sets.at(-1).gainDb);
await shot("bench-ab-on");
await nav("04"); await wait(500);
b = await bar();
check("While on Bench B the slot bar shows no slot as active", !b.a.on && !b.b.on, JSON.stringify([b.a.on, b.b.on]));
await clickSlot("B"); const AB_R = await state();                          // B holds SA
check("Recall slot while on Bench B: leaves B and applies the slot (not the original)", sameState(AB_R, SA), JSON.stringify({ AB_R, SA, rawGain }));
await nav("01"); await wait(500);
const abAfter = await page.evaluate(() => [...document.querySelectorAll("[aria-label='A/B comparison'] button")].find((x) => x.textContent.trim() === "B").getAttribute("aria-pressed"));
check("Bench toggle returns to A after recalling a slot", abAfter === "false", abAfter);
// storing while on B must keep the processed settings, not the original
await page.evaluate(() => [...document.querySelectorAll("[aria-label='A/B comparison'] button")].find((x) => x.textContent.trim() === "B").click());
await wait(5000);
await nav("04"); await wait(500);
await click("Store the current settings in A"); await wait(300);
await clickSlot("A"); const STB = await state();
check("Store while on Bench B stores the processed settings, not the original", sameState(STB, SA), JSON.stringify({ STB, SA }));

// --- clear
await click("Clear both"); await wait(200);
b = await bar();
check("Clear: both slots empty and disabled, readout empty", b.a.disabled && b.b.disabled && !b.a.on && !b.b.on && b.diff === "" && b.copyDisabled && b.swapDisabled && b.clearDisabled, JSON.stringify(b));

check("No engine errors across the whole run", (await engineErrors()) === 0, String(await engineErrors()));
console.log("\n" + results.filter((r) => r.ok).length + "/" + results.length + " passed");
fs.writeFileSync(OUT + "/results.json", JSON.stringify(results, null, 1));
await browser.disconnect();
