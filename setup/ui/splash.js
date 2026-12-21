// Vyomdhvani Setup splash: follows the real start-up stages and gathers the dust into the mark.
// A separate file because Setup's content security policy allows scripts from 'self' only.
// Progress is the real start-up: the backend announces each stage as it begins (boot_state, then "boot" events).
// The bar eases toward the reported value and never past it; the message follows the bar.
const Q = new URLSearchParams(location.search), FRAME = Q.has("frame");
const REDUCE = Q.has("rm") || matchMedia("(prefers-reduced-motion: reduce)").matches;
let vt = 0; const now = () => (FRAME ? vt : performance.now());
const sky = VySky.create(document.getElementById("sky"), { layout: "splash", reduceMotion: REDUCE });
sky.scene("rest");
const steps = [{ percent: 0, message: "Checking your system" }];
let shown = 0, reported = 0, last = 0, t0 = null;
const show = (b) => {
  reported = Math.max(reported, b.percent);
  if (!steps.some((s) => s.percent === b.percent)) steps.push({ percent: b.percent, message: b.message });
  steps.sort((a, c) => a.percent - c.percent);
  if (b.version) document.getElementById("ver").textContent = b.version;
};
function paint(n) {
  if (t0 === null) { t0 = n; last = n; }
  const dt = Math.min(0.1, (n - last) / 1000); last = n;
  if (sky.sceneName === "rest" && n - t0 > 500) sky.scene("sky");
  shown = REDUCE ? reported : Math.min(reported, shown + Math.max(dt * 30, (reported - shown) * (1 - Math.exp(-dt * 5))));
  const at = steps.filter((s) => s.percent <= shown + 0.001).pop() || steps[0];
  document.getElementById("bar").style.width = (shown / 100) * 300 + "px";
  document.getElementById("pct").textContent = Math.floor(shown) + "%";
  document.getElementById("status").textContent = at.message === "Ready" ? "Ready" : at.message + "…";
}
const T = window.__TAURI__;
if (T) { T.core.invoke("boot_state").then(show).catch(() => {}); T.event.listen("boot", (e) => show(e.payload)); }
const STAGES = [[300, 12, "Checking your system"], [1300, 30, "Reading the installation"], [2300, 70, "Preparing the interface"], [3400, 100, "Ready"]];
if (FRAME) {
  // renders: ?p= sets a stage for a still; without it the four real stages play on a fixed clock
  const p = Q.has("p") ? +Q.get("p") : null;
  window.VY = { ready: true, tick(ms) {
    if (p !== null) { if (vt === 0) { STAGES.filter((s) => s[1] <= p).forEach((s) => show({ percent: s[1], message: s[2] })); reported = shown = p; sky.settle("sky", 0, ms / 1000); t0 = -1e9; } }
    else STAGES.forEach((s) => { if (ms - 41500 >= s[0]) show({ percent: s[1], message: s[2] }); });
    vt = ms; if (p === null && t0 === null) t0 = ms; paint(ms); sky.renderAt(ms / 1000);
  } };
} else {
  if (!T) STAGES.forEach((s) => setTimeout(() => show({ percent: s[1], message: s[2] }), s[0]));
  sky.start();
  const loop = (n) => { paint(n); requestAnimationFrame(loop); }; requestAnimationFrame(loop);
}
