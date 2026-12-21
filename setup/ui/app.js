// Vyomdhvani Setup, redesigned: the screens. Same commands and events as the current setup/ui/app.js
// (get_info, launch_mode, pick_folder, check_running, close_running, run_install, run_uninstall, run_verify,
// launch_app, open_document, show_main, boot, win_minimize, quit; events "progress" and "done"), so the Rust side
// does not change. State lives in `S`; every screen is a function that renders into #view.
//
// What is new: one living backdrop (sky.js) that re-forms per moment, a step rail in the title bar, a raised
// content panel, and motion: screens leave and arrive in a short staggered move, progress eases toward the
// reported value, steps tick off with their own times, the result badge draws itself.
//
// Without Tauri (opened in a browser) it runs a demo backend, so the whole flow can be clicked through.
//   index.html?screen=installing&p=37   opens a screen directly (welcome, customize, installing, installed,
//                                        issues, manage, verified, modify, uninstall, confirm, removing,
//                                        removed, open, failure)
//   &still=1                            no entrance motion (used for the stills)
//   &frame=1                            time is driven by window.VY.tick(ms) (used for the video renders)
//   &rm=1                               behave as if the system asks for reduced motion

const Q = new URLSearchParams(location.search);
const T = window.__TAURI__;
const $ = (s, r = document) => r.querySelector(s);
const view = $("#view");
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

// ---------------------------------------------------------------- time: real, or driven frame by frame for renders
const CLK = { frame: Q.has("frame"), t: 0, q: [], loops: new Set() };
const now = () => (CLK.frame ? CLK.t : performance.now());
const after = (ms, fn) => { if (CLK.frame) CLK.q.push({ at: CLK.t + ms, fn }); else setTimeout(fn, ms); };
const onFrame = (fn) => { CLK.loops.add(fn); return () => CLK.loops.delete(fn); };
const REDUCE = Q.has("rm") || (window.matchMedia && matchMedia("(prefers-reduced-motion: reduce)").matches);
if (REDUCE) document.documentElement.classList.add("rm");
if (!CLK.frame) { const loop = () => { const n = now(); CLK.loops.forEach((f) => f(n)); requestAnimationFrame(loop); }; requestAnimationFrame(loop); }

// ---------------------------------------------------------------- backend: Tauri, or a demo that behaves like it
const bus = {};
const emit = (ev, payload) => (bus[ev] || []).forEach((f) => f({ payload }));
const DEMO = { installed: Q.get("screen") && /manage|verified|modify|uninstall|confirm|removing|removed|open/.test(Q.get("screen")) };
const demoInfo = () => ({ installed: DEMO.installed, has_payload: true, payload_version: "0.1.0", version: "0.1.0", compare: 0, payload_mb: 84, size_mb: 84,
  dir: DEMO.installed ? "C:\\Users\\Studio\\AppData\\Local\\Vyomdhvani" : "", default_dir: "C:\\Users\\Studio\\AppData\\Local\\Vyomdhvani", desktop: true, start_menu: true, assoc: false });
function demoRun(steps, total, doneEv) {
  let p = 0; const t0 = now();
  const tick = () => {
    const el = (now() - t0) / 1000; p = Math.min(100, Math.round((el / total) * 100));
    const st = steps.find((s) => p < s[2]) || steps[steps.length - 1];
    emit("progress", { percent: p, stage: p >= 100 ? "done" : st[0], message: st[1] + ": app" });
    if (p >= 100) return after(500, () => emit("done", doneEv));
    after(120, tick);
  };
  after(300, tick);
}
const demo = {
  get_info: () => demoInfo(), launch_mode: () => "install", boot: () => 0, show_main: () => 0, win_minimize: () => 0, quit: () => 0, launch_app: () => 0, open_document: () => 0,
  pick_folder: () => "D:\\Audio\\Apps", check_running: () => false, close_running: () => 0, run_verify: () => [],
  run_install: () => { demoRun([["prepare", "Preparing installation", 4], ["application", "Installing application", 58], ["audio", "Installing audio components", 80], ["resources", "Resources and documentation", 90], ["register", "Registering with Windows", 95], ["verify", "Verifying installation", 101]], 9, { ok: true, problems: [] }); DEMO.installed = true; return 0; },
  run_uninstall: ({ complete }) => { demoRun([["prepare", "Preparing removal", 8], ["files", "Removing application files", 70], ["shortcuts", "Removing shortcuts and file types", 80]].concat(complete ? [["register", "Cleaning up registration", 90], ["data", "Removing saved settings", 101]] : [["register", "Cleaning up registration", 101]]), 6, { ok: true, problems: [] }); DEMO.installed = false; return 0; },
};
const invoke = T ? T.core.invoke : async (cmd, args) => demo[cmd](args || {});
const listen = T ? T.event.listen : (ev, f) => { (bus[ev] = bus[ev] || []).push(f); };

// ---------------------------------------------------------------- state
const S = { info: null, opts: { dir: "", desktop: true, start: true, assoc: false }, choice: "repair", keep: "keep", launch: true, from: "install", flow: "install", verify: null, steps: [], customOpen: false };

const I = {
  spatial: '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"><circle cx="12" cy="12" r="8"/><circle cx="12" cy="12" r="2" fill="currentColor"/><circle cx="17.5" cy="6.5" r="1.6" fill="currentColor"/></svg>',
  wave: '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M4 10v4M8 6v12M12 3v18M16 7v10M20 10v4"/></svg>',
  export: '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><path d="M12 15V4M7.5 8.5L12 4l4.5 4.5M5 14v4a2 2 0 002 2h10a2 2 0 002-2v-4"/></svg>',
  update: '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19V6M6.5 11.5L12 6l5.5 5.5M5 20h14"/></svg>',
  repair: '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M14.5 6.5a4 4 0 00-5 5L4 17l3 3 5.5-5.5a4 4 0 005-5l-2.5 2.5-2.5-.5-.5-2.5z"/></svg>',
  modify: '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><path d="M5 7h9M18 7h1M5 17h1M10 17h9"/><circle cx="16" cy="7" r="2"/><circle cx="8" cy="17" r="2"/></svg>',
  verify: '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3l7 3v5c0 4.5-3 8-7 10-4-2-7-5.5-7-10V6z"/><path d="M9 12l2.2 2.2L15.5 10"/></svg>',
  remove: '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M5 7h14M9 7V4h6v3M7 7l1 13h8l1-13"/></svg>',
  keep: '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12l4.5 4.5L19 7"/></svg>',
  folder: '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"><path d="M3.5 7.5a2 2 0 012-2h4l2 2h7a2 2 0 012 2v8a2 2 0 01-2 2h-13a2 2 0 01-2-2z"/></svg>',
  shortcut: '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><rect x="4" y="4" width="16" height="16" rx="3"/><path d="M10 14l5-5M11 9h4v4"/></svg>',
  file: '<svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linejoin="round"><path d="M7 3.5h7l4 4v13H7z"/><path d="M10 15v-3M12.5 17v-7M15 14.5v-2" stroke-linecap="round"/></svg>',
  ext: '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6h9v9M18 6L7 17"/></svg>',
  tickS: '<svg viewBox="0 0 24 24" width="13" height="13" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.5l4.5 4.5L19 7.5"/></svg>',
  shield: '<svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3l7 3v5c0 4.5-3 8-7 10-4-2-7-5.5-7-10V6z"/></svg>',
  tick: '<svg viewBox="0 0 24 24" width="26" height="26" fill="none"><path class="draw" d="M5 12.5l4.6 4.6L19 7.5" stroke="#6FCDBF" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/></svg>',
  cross: '<svg viewBox="0 0 24 24" width="24" height="24" fill="none"><path class="draw" d="M7 7l10 10M17 7L7 17" stroke="#F25D60" stroke-width="2.4" stroke-linecap="round"/></svg>',
  warn: '<svg viewBox="0 0 24 24" width="24" height="24" fill="none"><path class="draw" d="M12 6.5v7.5M12 17.6v.2" stroke="#F0B84A" stroke-width="2.6" stroke-linecap="round"/></svg>',
  danger: '<svg viewBox="0 0 24 24" width="18" height="18" fill="none"><path class="draw" d="M12 6.5v7.5M12 17.6v.2" stroke="#F25D60" stroke-width="2.6" stroke-linecap="round"/></svg>',
};

// ---------------------------------------------------------------- the backdrop and the step rail
const sky = VySky.create($("#sky"), { layout: "setup", reduceMotion: REDUCE });
if (CLK.frame) onFrame((n) => sky.renderAt(n / 1000)); else sky.start();
function scene(name) { if (sky.sceneName !== name) sky.scene(name); }

const RAILS = { install: ["Welcome", "Install", "Finish"], manage: ["Choose", "Apply", "Finish"], remove: ["Confirm", "Remove", "Finish"] };
function rail(kind, at) {
  const names = RAILS[kind];
  $("#rail").innerHTML = names.map((n, i) => `${i ? `<span class="ln ${i <= at ? "ok" : ""}"></span>` : ""}<span class="st ${i < at ? "ok" : i === at ? "on" : ""}" ${i === at ? 'aria-current="step"' : ""}><i><b>${i + 1}</b></i>${n}</span>`).join("");
}

// ---------------------------------------------------------------- moving between screens
// Out: the old content lifts 8 px and fades in 180 ms. In: each block rises 14 px and fades in, 380 ms, 45 ms apart.
const EASE = "cubic-bezier(.2,.7,.2,1)";
let firstPaint = !Q.has("still");
function set(html, cls = "") {
  const old = [...view.children];
  const layer = document.createElement("div");
  layer.className = "layer " + cls;
  layer.innerHTML = html;
  view.appendChild(layer);
  if (REDUCE || Q.has("still")) { old.forEach((o) => o.remove()); return layer; }
  old.forEach((o) => { o.style.pointerEvents = "none"; o.animate([{ opacity: 1, transform: "none" }, { opacity: 0, transform: "translateY(-8px)" }], { duration: 180, easing: "ease-in", fill: "forwards" }); after(200, () => o.remove()); });
  const delay0 = old.length ? 120 : firstPaint ? 260 : 0;
  [...layer.children].forEach((c, i) => {
    if (c.classList.contains("spacer")) return;
    c.animate([{ opacity: 0, transform: "translateY(14px)" }, { opacity: 1, transform: "none" }], { duration: 380, delay: delay0 + i * 45, easing: EASE, fill: "backwards" });
  });
  layer.querySelectorAll("path.draw").forEach((p) => p.animate([{ strokeDashoffset: 30 }, { strokeDashoffset: 0 }], { duration: 420, delay: delay0 + 160, easing: EASE, fill: "backwards" }));
  return layer;
}
function enterPanel() {
  if (REDUCE || Q.has("still")) return;
  $(".panel").animate([{ opacity: 0, transform: "translateX(28px)" }, { opacity: 1, transform: "none" }], { duration: 520, easing: EASE, fill: "backwards" });
  $(".lockup").animate([{ opacity: 0, transform: "translateY(10px)" }, { opacity: 1, transform: "none" }], { duration: 700, delay: 300, easing: EASE, fill: "backwards" });
  $(".titlebar").animate([{ opacity: 0 }, { opacity: 1 }], { duration: 400, easing: "ease-out", fill: "backwards" });
}

// ---------------------------------------------------------------- helpers
const clock = (s) => { s = Math.max(0, Math.round(s)); return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${String(s % 60).padStart(2, "0")} s`; };
const mb = (n) => (n ? `${n} MB` : "");
const sw = (key, on, label) => `<button class="switch" role="switch" aria-checked="${on}" aria-label="${esc(label)}" data-act="toggle" data-key="${key}"></button>`;
function optRow(icon, key, label, hint, on) {
  return `<div class="row"><div class="tile">${icon}</div><div class="t"><b>${label}</b>${hint ? `<span>${hint}</span>` : ""}</div>${sw(key, on, label)}</div>`;
}
function opts(mode) { return { dir: S.opts.dir, desktop: S.opts.desktop, start_menu: S.opts.start, assoc: S.opts.assoc, mode }; }
const eyebrow = (html) => `<div class="eyebrow">${html}</div>`;

// ---------------------------------------------------------------- screens
function welcome() {
  scene("sky"); rail("install", 0);
  const i = S.info, open = S.customOpen;
  const feats = `<ul class="well feats">
       <li><div class="tile">${I.spatial}</div><div><b>Spatial rendering</b><span>Binaural, 5.1 and 7.1, and custom speaker arrays.</span></div></li>
       <li><div class="tile">${I.wave}</div><div><b>Mastering and metering</b><span>Loudness, true peak, vectorscope and spectrogram.</span></div></li>
       <li><div class="tile">${I.export}</div><div><b>Studio export</b><span>WAV and FLAC, stems per channel, true-peak limited.</span></div></li>
     </ul>`;
  const options = `<div class="well opt">
       <div class="row"><div class="t"><div class="lochead"><b>Install location</b><button class="btn small" data-act="browse">${I.folder.replace(/18/g, "14")}Browse</button></div><div class="field"><input id="dir" value="${esc(S.opts.dir)}" spellcheck="false" aria-label="Install location" /></div></div></div>
       ${optRow(I.shortcut, "desktop", "Desktop shortcut", "", S.opts.desktop)}
       ${optRow(I.shortcut, "start", "Start Menu shortcut", "", S.opts.start)}
       ${optRow(I.file, "assoc", "Open audio files with Vyomdhvani", "WAV, FLAC, AIFF, OGG, Opus and M4A. MP3 stays with your player.", S.opts.assoc)}
     </div>`;
  set(
    `${eyebrow(`Setup · version <span class="mono">${esc(i.payload_version)}</span>`)}
     <h1>A space<br>for <em>sound.</em></h1>
     <p class="lead">${open ? "Choose where Vyomdhvani goes and how Windows opens it. You can change these later from Apps and features." : "Vyomdhvani is a professional spatial audio workstation by Deadserpent Studios, made for sound designers and engineers."}</p>
     ${open ? options : feats}
     <div class="spacer"></div>
     ${open ? "" : `<div class="path" style="margin:0 0 14px">Installs to <span style="color:var(--bone-dim)">${esc(S.opts.dir)}</span></div>`}
     <div class="actions"><button class="btn primary" data-act="install">Install</button><button class="btn" data-act="customize">${open ? "Hide options" : "Customize"}</button></div>
`
  );
}

const INSTALL_STEPS = [["prepare", "Preparing installation"], ["application", "Installing application"], ["audio", "Installing audio components"], ["resources", "Resources and documentation"], ["register", "Registering with Windows"], ["verify", "Verifying installation"]];
const REMOVE_STEPS = [["prepare", "Preparing removal"], ["files", "Removing application files"], ["shortcuts", "Removing shortcuts and file types"], ["register", "Cleaning up registration"]];
// stage names as ops.rs sends them. Install: prepare, application, audio, resources, register, shortcuts, associations,
// verify. Removal: prepare, files, shortcuts, register, data.
const INSTALL_INDEX = { prepare: 0, application: 1, audio: 2, resources: 3, register: 4, shortcuts: 4, associations: 4, verify: 5, done: 99 };
const REMOVE_INDEX = { prepare: 0, files: 1, shortcuts: 2, associations: 2, register: 3, data: 4, done: 99 };
const stageIndex = (st) => (S.flow === "remove" ? REMOVE_INDEX : INSTALL_INDEX)[st];

// progress: the bar and number ease toward the reported value and never pass it
const P = { target: 0, shown: 0, last: 0, idx: -1, stepT: [], off: null, events: [], seen: 0 };
// The work itself can take two seconds. The window takes about this long to show it (install, removal), so it can be followed.
const RUN_MS = { install: 30000, remove: 22000 };
function progress(label, title, steps) {
  const removing = S.flow === "remove";
  scene(removing ? "dissolve" : "signal"); sky.progress(0);
  rail(S.flow === "remove" ? "remove" : S.flow === "manage" ? "manage" : "install", 1);
  S.steps = steps; S.t0 = now();
  Object.assign(P, { target: 0, shown: 0, last: now(), idx: -1, stepT: [], events: [], seen: 0 });
  set(
    `${eyebrow(label)}
     <h2>${title}</h2>
     <div class="readout"><div class="big"><span class="n mono" id="pct">0</span><span class="u">%</span></div>
       <div class="meta"><div id="m-size">&nbsp;</div><div id="m-time">&nbsp;</div></div></div>
     <div class="bar ${removing ? "dz" : ""}"><i id="bar"></i></div>
     <ul class="well steps">${steps.map(([id, t], n) => `<li data-n="${n}"><span class="ix"></span>${t}<span class="tm mono"></span></li>`).join("")}</ul>
     <div class="spacer"></div>
     <div class="footbar"><span class="chip mono" title="${removing ? "Removing from" : "Installing to"}">${I.folder.replace(/18/g, "13")}<span>${esc(S.opts.dir || S.info.dir)}</span></span></div>`
  );
  if (P.off) P.off();
  P.off = onFrame(paintProgress);
}
function paintProgress(n) {
  const dt = Math.min(0.1, (n - P.last) / 1000); P.last = n;
  const run = RUN_MS[S.flow === "remove" ? "remove" : "install"];
  const cap = REDUCE ? P.target : Math.min(P.target, ((n - S.t0) / run) * 100);
  P.shown = REDUCE ? P.target : Math.min(cap, P.shown + Math.max(dt * 4, (cap - P.shown) * (1 - Math.exp(-dt * 3))));
  const pct = $("#pct"); if (!pct) return;
  // the stage list follows what is shown, not what the engine has already reported
  while (P.seen < P.events.length && (REDUCE || P.events[P.seen].percent <= P.shown + 0.01 || (P.events[P.seen].stage === "done" && P.shown >= 99.5))) { const e = P.events[P.seen++]; onProgress(e); }
  pct.textContent = Math.floor(P.shown);
  const w = $(".bar").clientWidth - 2; $("#bar").style.width = Math.max(0, (P.shown / 100) * w) + "px";
  sky.progress(P.shown / 100);
  document.querySelectorAll(".steps li").forEach((li) => {
    const k = +li.dataset.n, tm = li.querySelector(".tm");
    if (P.stepT[k] && P.stepT[k].end) tm.textContent = ((P.stepT[k].end - P.stepT[k].start) / 1000).toFixed(1) + " s";
    else if (P.stepT[k]) tm.textContent = ((n - P.stepT[k].start) / 1000).toFixed(1) + " s";
  });
}
function onProgress({ percent, stage, message }) {
  if (!$("#pct")) return;
  const idx = stage === "done" ? S.steps.length : Math.min(stageIndex(stage) ?? 0, S.steps.length - 1);
  if (idx !== P.idx) {
    const t = now();
    for (let k = 0; k < S.steps.length; k++) {
      if (k < idx && P.stepT[k] && !P.stepT[k].end) P.stepT[k].end = t;
      if (k < idx && !P.stepT[k]) P.stepT[k] = { start: t, end: t };
      if (k === idx && !P.stepT[k]) P.stepT[k] = { start: t };
    }
    P.idx = idx;
    document.querySelectorAll(".steps li").forEach((li) => { const k = +li.dataset.n; li.className = k < idx ? "done" : k === idx ? "active" : ""; });
  }
  const secs = (now() - S.t0) / 1000, total = S.info?.payload_mb;
  $("#m-size").innerHTML = total && stage !== "done" && S.flow !== "remove" ? `<b>${Math.min(total, Math.round((percent / 100) * total))}</b> of ${total} MB` : "&nbsp;";
  $("#m-time").textContent = percent >= 100 || stage === "done" ? `Finished in ${clock(secs)}` : percent >= 8 && secs > 1.5 ? `${clock(secs)} elapsed · about ${clock((secs * (100 - percent)) / percent)} left` : `${clock(secs)} elapsed`;
}

function done(problems) {
  if (P.off) P.off();
  const i = S.info, ok = !problems.length;
  scene(ok ? "resonance" : "rest"); rail("install", 3);
  set(
    `<div class="badge ${ok ? "" : "warn"}">${ok ? I.tick : I.warn}</div>
     <h1 style="margin-top:20px">Vyomdhvani is<br><em>installed.</em></h1>
     <p class="lead">Version <span class="mono">${esc(i.payload_version)}</span> is ready. Open Devices in Vyomdhvani to choose your output and run the channel test.</p>
     <div class="chips"><span class="chip ${ok ? "ok" : "warn"}">${ok ? I.tickS + "All files verified" : `${problems.length} item${problems.length > 1 ? "s" : ""} to review`}</span><span class="chip mono">${I.folder.replace(/18/g, "13")}<span>${esc(S.opts.dir)}</span></span></div>
     ${ok ? "" : `<ul class="well issues">${problems.map((p) => `<li>${esc(p)}</li>`).join("")}</ul>`}
     <div class="links"><button class="link" data-act="doc" data-name="docs/Vyomdhvani-screens.pdf">Interface reference ${I.ext}</button><button class="link" data-act="doc" data-name="docs/RELEASE-NOTES.txt">Release notes ${I.ext}</button></div>
     <div class="spacer"></div>
     <div class="footbar"><label class="inline-switch">${sw("launch", S.launch, "Launch Vyomdhvani")}Launch Vyomdhvani</label><span class="grow"></span><button class="btn primary" data-act="finish">Finish</button></div>`
  );
}

function maintenance() {
  scene("orbit"); rail("manage", 0);
  const i = S.info, newer = i.compare > 0, older = i.compare < 0;
  if (!["update", "repair", "modify", "verify", "uninstall"].includes(S.choice) || (S.choice === "update" && !newer)) S.choice = newer ? "update" : older ? "verify" : "repair";
  const rows = [
    ["update", I.update, "Update", newer ? `Install version ${esc(i.payload_version)} over ${esc(i.version)}. Settings and library stay.` : "You have the latest version.", !newer],
    ["repair", I.repair, "Repair", "Restore missing or damaged program files at the installed version.", older],
    ["modify", I.modify, "Modify", "Change shortcuts and file types. No program files are copied.", false],
    ["verify", I.verify, "Verify", "Check every program file against its checksum. Nothing is changed.", false],
    ["uninstall", I.remove, "Uninstall", "Remove Vyomdhvani. You choose what happens to your saved data.", false],
  ];
  const label = { update: "Update", repair: "Repair", modify: "Modify", verify: "Verify", uninstall: "Continue" }[S.choice];
  const v = S.verify;
  set(
    `${eyebrow(`Version <span class="mono">${esc(i.version)}</span> installed`)}
     <h2>Manage <em>Vyomdhvani</em></h2>
     <div class="path">${v ? (v.ok ? `<span class="ok">Verified.</span> Every program file matches its checksum.` : `<span class="bad">${v.problems.length} item(s) need attention.</span> Choose Repair to restore them.`) : `${esc(i.dir)}${i.size_mb ? " · " + mb(i.size_mb) : ""}`}</div>
     <div class="choices" role="radiogroup">${rows.map(([id, ic, t, d, off]) => `<button class="choice ${id === "uninstall" ? "dz" : ""}" role="radio" aria-checked="${S.choice === id}" aria-disabled="${off}" data-act="choose" data-id="${id}"><div class="tile">${ic}</div><div><b>${t}</b><span class="d">${d}</span></div>${id === "update" && !newer ? '<span class="tag">Up to date</span>' : '<span class="radio"></span>'}</button>`).join("")}</div>
     ${v && !v.ok ? `<ul class="well issues">${v.problems.map((p) => `<li>${esc(p)}</li>`).join("")}</ul>` : ""}
     <div class="spacer"></div>
     <div class="actions"><button class="btn primary" data-act="go">${label}</button></div>`
  );
}

function modify() {
  scene("orbit"); rail("manage", 0);
  const i = S.info;
  S.opts = { ...S.opts, dir: i.dir, desktop: i.desktop, start: i.start_menu, assoc: i.assoc };
  set(
    `${eyebrow("Modify")}
     <h2>Shortcuts and <em>file types</em></h2>
     <p class="lead">No program files are copied. Changes apply when you press Apply.</p>
     <div class="well opt">
       ${optRow(I.shortcut, "desktop", "Desktop shortcut", "", S.opts.desktop)}
       ${optRow(I.shortcut, "start", "Start Menu shortcut", "", S.opts.start)}
       ${optRow(I.file, "assoc", "Open audio files with Vyomdhvani", "WAV, FLAC, AIFF, OGG, Opus and M4A. MP3 stays with your player.", S.opts.assoc)}
     </div>
     <div class="spacer"></div>
     <div class="actions"><button class="btn primary" data-act="apply">Apply</button><button class="btn" data-act="back">Back</button></div>`
  );
}

function uninstall() {
  scene("dissolve"); sky.progress(0); rail("remove", 0);
  const i = S.info, keep = S.keep === "keep";
  set(
    `${eyebrow("Remove")}
     <h2>Remove <em>Vyomdhvani</em></h2>
     <div class="path">Version <span class="mono">${esc(i.version)}</span>${i.size_mb ? " · " + mb(i.size_mb) : ""}<br>${esc(i.dir)}</div>
     <div class="choices" role="radiogroup">
       <button class="choice" role="radio" aria-checked="${keep}" data-act="keepchoice" data-id="keep"><div class="tile">${I.keep}</div><div><b>Remove the application</b><span class="d">Keeps your settings, library list, queue and presets for a later install.</span></div><span class="radio"></span></button>
       <button class="choice dz" role="radio" aria-checked="${!keep}" data-act="keepchoice" data-id="complete"><div class="tile">${I.remove}</div><div><b>Complete removal</b><span class="d">Also deletes saved settings, library list, queue, presets and logs.</span></div><span class="radio"></span></button>
     </div>
     <div class="callout">${I.shield}<div><b>Your audio files are never touched.</b> Recordings, exports and projects stay exactly where they are; the library only lists them.</div></div>
     <div class="spacer"></div>
     <div class="actions"><button class="btn ${keep ? "primary" : "danger"}" data-act="remove">Remove</button>${S.from === "maintenance" ? '<button class="btn" data-act="back">Back</button>' : '<button class="btn" data-act="close">Cancel</button>'}</div>`
  );
}

function removed() {
  if (P.off) P.off();
  scene("dissolve"); sky.progress(1); rail("remove", 3);
  set(
    `<div class="badge">${I.tick}</div>
     <h1 style="margin-top:20px">Vyomdhvani has<br>been <em>removed.</em></h1>
     <p class="lead">${S.keep === "complete" ? "The application and its saved settings are gone." : "The application is gone. Your settings are kept, so a later install picks up where you left off."} Your audio files were not touched.</p>
     <div class="spacer"></div>
     <div class="actions"><button class="btn primary" data-act="close">Close</button></div>`
  );
}

function running(next) {
  scene("rest"); S.afterClose = next;
  set(
    `${eyebrow("One moment")}
     <h2>Vyomdhvani is <em>open.</em></h2>
     <p class="lead">Close it to continue. Anything you were working on should be saved first.</p>
     <div class="spacer"></div>
     <div class="actions"><button class="btn primary" data-act="closeapp">Close Vyomdhvani and continue</button><button class="btn" data-act="back">Cancel</button></div>`
  );
}

function failure(msg, retry) {
  if (P.off) P.off();
  scene("rest"); S.retry = retry;
  set(
    `<div class="badge bad">${I.cross}</div>
     <h2 style="margin-top:20px">Setup could not finish.</h2>
     <p class="lead">${esc(msg)}</p>
     <div class="spacer"></div>
     <div class="actions">${retry ? '<button class="btn primary" data-act="retry">Try again</button>' : ""}<button class="btn" data-act="close">Close</button></div>`
  );
}

function confirmRemove() {
  const m = document.createElement("div");
  m.className = "scrim";
  m.innerHTML = `<div class="modal" role="dialog" aria-modal="true" aria-labelledby="mh3"><div class="mh"><div class="badge bad">${I.danger}</div><h3 id="mh3">Delete saved settings too?</h3></div><p>Your settings, library list, queue, presets and logs will be deleted. This cannot be undone. Your audio files are not affected.</p><div class="actions"><button class="btn" data-act="cancelmodal">Cancel</button><button class="btn danger" data-act="confirmremove">Delete everything</button></div></div>`;
  $(".shell").appendChild(m);
  if (!REDUCE && !Q.has("still")) {
    m.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 200, easing: "ease-out", fill: "backwards" });
    m.firstChild.animate([{ opacity: 0, transform: "translateY(10px) scale(.97)" }, { opacity: 1, transform: "none" }], { duration: 320, easing: EASE, fill: "backwards" });
  }
}

// ---------------------------------------------------------------- flows
async function ensureClosed(next) {
  if (await invoke("check_running", { dir: S.info.dir || S.opts.dir })) return running(next);
  next();
}
function startInstall(mode) {
  S.flow = mode === "install" ? "install" : "manage";
  progress(mode === "modify" ? "Applying" : mode === "install" ? "Installing" : mode === "update" ? "Updating" : "Repairing",
    mode === "modify" ? "Applying changes" : mode === "install" ? "Installing Vyomdhvani" : mode === "update" ? "Updating Vyomdhvani" : "Repairing Vyomdhvani", INSTALL_STEPS);
  invoke("run_install", { options: opts(mode) });
}
function startRemove() {
  S.flow = "remove";
  progress("Removing", "Removing Vyomdhvani", S.keep === "complete" ? [...REMOVE_STEPS, ["data", "Removing saved settings"]] : REMOVE_STEPS);
  invoke("run_uninstall", { complete: S.keep === "complete" });
}

const actions = {
  customize() { const f = $("#dir"); if (f) S.opts.dir = f.value.trim(); S.customOpen = !S.customOpen; welcome(); },
  async browse() {
    const p = await invoke("pick_folder");
    if (p) { S.opts.dir = /vyomdhvani$/i.test(p) ? p : p.replace(/[\\/]$/, "") + "\\Vyomdhvani"; $("#dir").value = S.opts.dir; }
  },
  toggle(el) {
    const k = el.dataset.key, on = el.getAttribute("aria-checked") !== "true";
    el.setAttribute("aria-checked", on);
    if (k === "launch") S.launch = on; else S.opts[k] = on;
  },
  install() { const f = $("#dir"); if (f) S.opts.dir = f.value.trim(); S.info.dir = ""; startInstall("install"); },
  doc(el) { invoke("open_document", { dir: S.opts.dir || S.info.dir, name: el.dataset.name }); },
  finish() { if (S.launch) invoke("launch_app", { dir: S.opts.dir }); invoke("quit"); },
  close() { invoke("quit"); },
  back() { S.flow = "manage"; maintenance(); },
  choose(el) { S.choice = el.dataset.id; S.verify = null; document.querySelectorAll(".choice[data-act=choose]").forEach((c) => c.setAttribute("aria-checked", c === el)); $(".actions .btn").textContent = { update: "Update", repair: "Repair", modify: "Modify", verify: "Verify", uninstall: "Continue" }[S.choice]; },
  async go() {
    const dir = S.info.dir;
    S.opts = { dir, desktop: S.info.desktop, start: true, assoc: S.info.assoc };
    if (S.choice === "update" || S.choice === "repair") return ensureClosed(() => startInstall(S.choice));
    if (S.choice === "modify") return modify();
    if (S.choice === "verify") { const problems = await invoke("run_verify", { dir }); S.verify = { ok: !problems.length, problems }; return maintenance(); }
    S.from = "maintenance"; uninstall();
  },
  apply() { ensureClosed(() => startInstall("modify")); },
  keepchoice(el) {
    S.keep = el.dataset.id;
    document.querySelectorAll(".choice[data-act=keepchoice]").forEach((c) => c.setAttribute("aria-checked", c === el));
    const b = $("[data-act=remove]"); b.classList.toggle("danger", S.keep === "complete"); b.classList.toggle("primary", S.keep !== "complete");
  },
  remove() { if (S.keep === "complete") return confirmRemove(); ensureClosed(startRemove); },
  cancelmodal() { $(".scrim")?.remove(); },
  confirmremove() { $(".scrim")?.remove(); ensureClosed(startRemove); },
  async closeapp() { await invoke("close_running", { dir: S.info.dir || S.opts.dir }); S.afterClose(); },
  retry() { S.retry ? S.retry() : welcome(); },
};

document.addEventListener("click", (e) => {
  const el = e.target.closest("[data-act]");
  if (el && actions[el.dataset.act]) actions[el.dataset.act](el);
});
$("#btn-min").addEventListener("click", () => invoke("win_minimize"));
$("#btn-close").addEventListener("click", () => invoke("quit"));
document.addEventListener("contextmenu", (e) => e.preventDefault());

listen("progress", (e) => { P.events.push(e.payload); P.target = Math.max(P.target, e.payload.percent); });
listen("done", (e) => finished(e.payload));
async function finished(d) {
  S.info = await invoke("get_info");
  if (!d.ok) {
    if (d.error === "app_running") return running(S.flow === "remove" ? startRemove : () => startInstall(S.flow === "install" && S.info.installed ? "repair" : "install"));
    return failure(d.error, () => (S.info.installed ? maintenance() : welcome()));
  }
  P.target = 100;
  P.events.push({ percent: 100, stage: "done", message: "" });
  while (!REDUCE && P.shown < 99.5 && $("#pct")) await new Promise((r) => setTimeout(r, 100));   // the bar fills before the result
  after(REDUCE ? 0 : 700, () => (S.flow === "remove" ? removed() : done(d.problems)));
}

// ---------------------------------------------------------------- open a screen directly (stills and review)
async function openScreen(name) {
  if (CLK.frame) CLK.t = 41500;
  const p = +(Q.get("p") || 37);
  const fakeProgress = (steps, pct) => {
    const stages = S.flow === "remove" ? [[8, "prepare"], [70, "files"], [88, "shortcuts"], [101, "register"]] : [[4, "prepare"], [58, "application"], [80, "audio"], [90, "resources"], [95, "register"], [101, "verify"]];
    const st = stages.find((s) => pct < s[0])[1];
    // give the finished steps believable times for the still
    const t = now(); const idx = stageIndex(st);
    P.stepT = []; const dur = [0.4, 4.9, 2.0, 0.9, 0.5, 0.6];
    let acc = t - 14000; for (let k = 0; k < idx; k++) { P.stepT[k] = { start: acc, end: acc + dur[k] * 1000 }; acc += dur[k] * 1000; }
    P.stepT[idx] = { start: t - 2600 }; P.idx = -1; S.t0 = t - 14000;
    onProgress({ percent: pct, stage: st, message: "" }); P.stepT[idx] = { start: t - 2600 };
    P.shown = pct; sky.settle(S.flow === "remove" ? "dissolve" : "signal", pct / 100, 40);
  };
  const map = {
    welcome: () => welcome(),
    customize: () => { S.customOpen = true; welcome(); },
    installing: () => { S.flow = "install"; progress("Installing", "Installing Vyomdhvani", INSTALL_STEPS); fakeProgress(INSTALL_STEPS, p); },
    installed: () => { S.opts.dir = S.info.default_dir; done([]); },
    issues: () => { S.opts.dir = S.info.default_dir; done(["resources\\hrtf\\default.sofa: size does not match", "licenses\\steam-audio.txt: missing"]); },
    manage: () => maintenance(),
    verified: () => { S.verify = { ok: true, problems: [] }; S.choice = "verify"; maintenance(); },
    modify: () => modify(),
    uninstall: () => { S.from = "maintenance"; uninstall(); },
    confirm: () => { S.from = "maintenance"; S.keep = "complete"; uninstall(); confirmRemove(); },
    removing: () => { S.flow = "remove"; S.keep = "keep"; progress("Removing", "Removing Vyomdhvani", REMOVE_STEPS); fakeProgress(REMOVE_STEPS, p); },
    removed: () => { S.keep = "keep"; removed(); },
    open: () => { S.info.installed = true; rail("manage", 1); running(() => 0); },
    failure: () => { rail("install", 1); failure("Not enough free space on drive C:. Setup needs about 84 MB. Free some space or choose another folder, then try again.", () => welcome()); },
  };
  (map[name] || map.welcome)();
  const sceneOf = { welcome: "sky", customize: "sky", installed: "resonance", issues: "rest", manage: "orbit", verified: "orbit", modify: "orbit", uninstall: "dissolve", confirm: "dissolve", removed: "dissolve", open: "rest", failure: "rest" };
  if (sceneOf[name]) sky.settle(sceneOf[name], name === "removed" ? 1 : 0, 40);
}

// ---------------------------------------------------------------- frame-driven rendering (videos)
window.VY = {
  ready: false, actions, S,
  tick(ms) { // advance virtual time to ms, run due timers, freeze every animation at the right moment, draw
    CLK.t = ms;
    for (;;) { CLK.q.sort((a, b) => a.at - b.at); const j = CLK.q[0]; if (!j || j.at > ms) break; CLK.q.shift(); j.fn(); }
    for (const a of document.getAnimations()) {
      if (a._v0 === undefined) { a._v0 = ms; a.pause(); }
      a.currentTime = ms - a._v0;
    }
    CLK.loops.forEach((f) => f(ms));
  },
  click(sel) { const el = $(sel); if (el) el.click(); },
  settle(name, p, t) { sky.settle(name, p, t); },
};

// ---------------------------------------------------------------- start
(async () => {
  S.info = await invoke("get_info");
  await invoke("boot", { percent: 70, message: "Preparing the interface" });
  S.opts.dir = S.info.installed ? S.info.dir : S.info.default_dir;
  await document.fonts.ready;
  if (Q.get("screen")) { await openScreen(Q.get("screen")); window.VY.ready = true; return; }
  const mode = await invoke("launch_mode");
  enterPanel();
  if (mode === "uninstall" && S.info.installed) { S.from = "direct"; uninstall(); }
  else if (!S.info.has_payload && mode !== "maintenance") failure("This copy of Setup does not contain the application. Download Setup again.");
  else if (S.info.installed) maintenance();
  else welcome();
  firstPaint = false;
  window.VY.ready = true;
  after(Math.max(0, 2100 - performance.now()), () => invoke("show_main"));
})();
