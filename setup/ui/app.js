// Vyomdhvani Setup: the screens. State lives in `S`; every screen is a function that renders into #view.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (s, r = document) => r.querySelector(s);
const view = $("#view");
const shell = $("#shell");
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

const S = {
  info: null,
  opts: { dir: "", desktop: true, start: true, assoc: false },
  choice: "repair",
  keep: "keep", // uninstall: "keep" or "complete"
  launch: true,
  from: "install",
  flow: "install",
  verify: null,
  steps: [],
};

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
  tick: '<svg viewBox="0 0 24 24" width="30" height="30" fill="none"><path d="M5 12.5l4.6 4.6L19 7.5" stroke="#5BC4B0" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"/></svg>',
  cross: '<svg viewBox="0 0 24 24" width="30" height="30" fill="none"><path d="M7 7l10 10M17 7L7 17" stroke="#FF7A6B" stroke-width="2.2" stroke-linecap="round"/></svg>',
  warn: '<svg viewBox="0 0 24 24" width="30" height="30" fill="none"><path d="M12 7v6M12 16.8v.2" stroke="#FF7A6B" stroke-width="2.4" stroke-linecap="round"/></svg>',
};

// ---------------------------------------------------------------- hero artwork: one vector composition per moment
const artHost = $("#art");
let artName = "";
function showArt(name) {
  if (name === artName) return;
  artName = name;
  const layer = document.createElement("div");
  layer.className = "layer";
  layer.innerHTML = VyArt.scenes[name]();
  const old = [...artHost.children];
  artHost.appendChild(layer);
  requestAnimationFrame(() => requestAnimationFrame(() => layer.classList.add("in")));
  old.forEach((o) => {
    o.classList.remove("in");
    setTimeout(() => o.remove(), 900);
  });
}
function fillWave(pct) {
  const clip = $("#clip-rib");
  if (clip) clip.setAttribute("width", Math.max(0, pct * 4.4 - 10));
  const play = $("#play");
  if (play) play.setAttribute("transform", `translate(${pct * 4.2} 0)`);
}

// ---------------------------------------------------------------- helpers
const clock = (s) => { s = Math.max(0, Math.round(s)); return s < 60 ? `${s} s` : `${Math.floor(s / 60)} min ${String(s % 60).padStart(2, "0")} s`; };
const mb = (n) => (n ? `${n} MB` : "");
function set(html, cls = "") {
  view.className = "view " + cls;
  view.innerHTML = html;
}
function toggle(key, label, hint, on) {
  return `<div class="row"><div class="t"><b>${label}</b>${hint ? `<span>${hint}</span>` : ""}</div><button class="switch" role="switch" aria-checked="${on}" aria-label="${label}" data-act="toggle" data-key="${key}"></button></div>`;
}
function opts(mode) {
  return { dir: S.opts.dir, desktop: S.opts.desktop, start_menu: S.opts.start, assoc: S.opts.assoc, mode };
}

// ---------------------------------------------------------------- screens
function welcome() {
  showArt("orbit");
  const i = S.info;
  set(
    `<div class="eyebrow">SETUP · VERSION ${esc(i.payload_version)}</div>
     <h1>A space<br>for <em>sound.</em></h1>
     <p class="lead">Vyomdhvani is a professional spatial audio workstation by Deadserpent Studios, made for sound designers and engineers.</p>
     <ul class="feats">
       <li><div class="ic">${I.spatial}</div><div><b>Spatial rendering</b><span>Binaural, 5.1 and 7.1, and custom speaker arrays.</span></div></li>
       <li><div class="ic">${I.wave}</div><div><b>Mastering and metering</b><span>Loudness, true peak, vectorscope and spectrogram.</span></div></li>
       <li><div class="ic">${I.export}</div><div><b>Studio export</b><span>WAV and FLAC, stems per channel, true-peak limited.</span></div></li>
     </ul>
     <div class="drawer ${S.customOpen ? "open" : ""}" id="drawer"><div class="panel">
       <div class="field"><input id="dir" value="${esc(S.opts.dir)}" spellcheck="false" aria-label="Install location" /><button class="btn ghost small" data-act="browse">Browse</button></div>
       ${toggle("desktop", "Desktop shortcut", "", S.opts.desktop)}
       ${toggle("start", "Start Menu shortcut", "", S.opts.start)}
       ${toggle("assoc", "Open audio files with Vyomdhvani", "WAV, FLAC, AIFF, OGG, Opus and M4A. MP3 stays with your current player.", S.opts.assoc)}
     </div></div>
     <div class="spacer"></div>
     <div class="actions"><button class="btn primary" data-act="install">Install</button><button class="btn ghost" data-act="customize">Customize</button></div>
     <div class="note"><span>FOR YOUR ACCOUNT</span><span>${i.payload_mb ? `ABOUT ${i.payload_mb} MB OF DISK SPACE` : ""}</span><span>NO ADMINISTRATOR RIGHTS</span></div>`,
    S.customOpen ? "custom" : ""
  );
}

const INSTALL_STEPS = [["prepare", "Preparing installation"], ["application", "Installing application"], ["audio", "Installing audio components"], ["resources", "Resources and documentation"], ["register", "Registering with Windows"], ["verify", "Verifying installation"]];
const REMOVE_STEPS = [["prepare", "Preparing removal"], ["files", "Removing application files"], ["shortcuts", "Removing shortcuts and file types"], ["register", "Cleaning up registration"]];
const STAGE_INDEX = { prepare: 0, application: 1, audio: 2, resources: 3, register: 4, shortcuts: 4, associations: 4, verify: 5, files: 1, data: 3, done: 99 };

function progress(label, title, steps) {
  showArt(S.flow === "remove" ? "dissolve" : "ribbons");
  S.steps = steps;
  S.t0 = performance.now();
  shell.classList.add("working");
  fillWave(0);
  set(
    `<div class="eyebrow">${label}</div>
     <h2>${title}</h2>
     <div class="big"><span class="n" id="pct">0</span><span class="u">%</span></div>
     <div class="bar"><i id="bar"></i></div>
     <ul class="steps">${steps.map(([id, t], n) => `<li data-n="${n}"><span class="dot"></span>${t}</li>`).join("")}</ul>
     <div class="current mono" id="cur">&nbsp;</div>
     <div class="meta mono" id="meta"><span id="m-size">&nbsp;</span><span id="m-time">&nbsp;</span></div>
     <div class="spacer"></div>`
  );
}
function onProgress({ percent, stage, message }) {
  const pct = $("#pct");
  if (!pct) return;
  pct.textContent = percent;
  $("#bar").style.width = percent + "%";
  fillWave(percent);
  const idx = Math.min(STAGE_INDEX[stage] ?? 0, S.steps.length - 1);
  document.querySelectorAll(".steps li").forEach((li) => {
    const n = +li.dataset.n;
    li.className = stage === "done" || n < idx ? "done" : n === idx ? "active" : "";
  });
  // The status line names the stage only; file names are never shown.
  $("#cur").textContent = message.split(": ")[0];
  const secs = (performance.now() - S.t0) / 1000;
  const total = S.info?.payload_mb;
  $("#m-size").textContent = total && stage !== "done" ? `${Math.min(total, Math.round((percent / 100) * total))} of ${total} MB` : "";
  $("#m-time").textContent = percent >= 100 || stage === "done" ? `Finished in ${clock(secs)}`
    : percent >= 8 && secs > 1.5 ? `${clock(secs)} elapsed · about ${clock(secs * (100 - percent) / percent)} remaining` : `${clock(secs)} elapsed`;
}

function done(problems) {
  shell.classList.remove("working");
  const i = S.info;
  const ok = !problems.length;
  showArt(ok ? "resonance" : "failure");
  set(
    `<div class="check ${ok ? "" : "bad"}">${ok ? I.tick : I.warn}</div>
     <h1>Vyomdhvani is<br><em>installed.</em></h1>
     <p class="lead">Version ${esc(i.payload_version)} is ready. Open Devices in Vyomdhvani to choose your output and run the channel test.</p>
     <div class="chips"><span class="chip ${ok ? "ok" : "bad"}">${ok ? "ALL FILES VERIFIED" : problems.length + " ITEM(S) TO REVIEW"}</span><span class="chip">${esc(S.opts.dir)}</span></div>
     ${ok ? "" : `<ul class="issues">${problems.map((p) => `<li>${esc(p)}</li>`).join("")}</ul>`}
     <div class="links"><button class="link" data-act="doc" data-name="docs/Vyomdhvani-screens.pdf">Interface reference</button><button class="link" data-act="doc" data-name="docs/RELEASE-NOTES.txt">Release notes</button></div>
     <div class="spacer"></div>
     <div class="panel" style="margin-bottom:6px">${toggle("launch", "Launch Vyomdhvani", "", S.launch)}</div>
     <div class="actions"><button class="btn primary" data-act="finish">Finish</button></div>`
  );
}

function maintenance() {
  showArt("console");
  const i = S.info;
  const newer = i.compare > 0;
  const older = i.compare < 0;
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
    `<div class="eyebrow">VERSION ${esc(i.version)} INSTALLED</div>
     <h2>Manage <em style="font-style:italic;color:var(--accent)">Vyomdhvani</em></h2>
     <div class="path">${v ? (v.ok ? `<span class="st-ok">VERIFIED</span> &nbsp;Every program file matches its checksum.` : `<span class="st-bad">${v.problems.length} ITEM(S) NEED ATTENTION</span> &nbsp;Choose Repair to restore them.`) : `${esc(i.dir)}${i.size_mb ? " · " + mb(i.size_mb) : ""}`}</div>
     <div class="choices" role="radiogroup">${rows
       .map(([id, ic, t, d, off]) => `<button class="choice" role="radio" aria-checked="${S.choice === id}" aria-disabled="${off}" data-act="choose" data-id="${id}"><div class="ic">${ic}</div><div><b>${t}</b><span class="d">${d}</span></div>${id === "update" && !newer ? '<span class="tag-ok">UP TO DATE</span>' : '<span class="tick"></span>'}</button>`)
       .join("")}</div>
     ${v && !v.ok ? `<ul class="issues">${v.problems.map((p) => `<li>${esc(p)}</li>`).join("")}</ul>` : ""}
     <div class="spacer"></div>
     <div class="actions"><button class="btn primary" data-act="go">${label}</button></div>`
  );
}

function modify() {
  showArt("console");
  const i = S.info;
  S.opts = { ...S.opts, dir: i.dir, desktop: i.desktop, start: i.start_menu, assoc: i.assoc };
  set(
    `<div class="eyebrow">MODIFY</div>
     <h2>Shortcuts and <em style="font-style:italic;color:var(--accent)">file types</em></h2>
     <p class="lead">No program files are copied. Changes apply when you press Apply.</p>
     <div class="panel" style="margin-top:22px">
       ${toggle("desktop", "Desktop shortcut", "", S.opts.desktop)}
       ${toggle("start", "Start Menu shortcut", "", S.opts.start)}
       ${toggle("assoc", "Open audio files with Vyomdhvani", "WAV, FLAC, AIFF, OGG, Opus and M4A. MP3 stays with your current player.", S.opts.assoc)}
     </div>
     <div class="spacer"></div>
     <div class="actions"><button class="btn primary" data-act="apply">Apply</button><button class="btn ghost" data-act="back">Back</button></div>`
  );
}

function uninstall() {
  showArt("dissolve");
  const i = S.info;
  const keep = S.keep === "keep";
  set(
    `<div class="eyebrow">REMOVE</div>
     <h2>Remove <em style="font-style:italic;color:var(--accent)">Vyomdhvani</em></h2>
     <div class="path">VERSION ${esc(i.version)}${i.size_mb ? " · " + mb(i.size_mb) : ""}<br>${esc(i.dir)}</div>
     <div class="choices" role="radiogroup">
       <button class="choice" role="radio" aria-checked="${keep}" data-act="keepchoice" data-id="keep"><div class="ic">${I.keep}</div><div><b>Remove the application</b><span class="d">Keeps your settings, library list, queue and presets for a later install.</span></div><span class="tick"></span></button>
       <button class="choice" role="radio" aria-checked="${!keep}" data-act="keepchoice" data-id="complete"><div class="ic">${I.remove}</div><div><b>Complete removal</b><span class="d">Also deletes saved settings, library list, queue, presets and logs.</span></div><span class="tick"></span></button>
     </div>
     <div class="callout"><b>Your audio files are never touched.</b> Recordings, exports and projects stay exactly where they are; the library only lists them.</div>
     <div class="spacer"></div>
     <div class="actions"><button class="btn ${keep ? "primary" : "danger"}" data-act="remove">Remove</button>${S.from === "maintenance" ? '<button class="btn ghost" data-act="back">Back</button>' : '<button class="btn ghost" data-act="close">Cancel</button>'}</div>`
  );
}

function removed() {
  shell.classList.remove("working");
  showArt("dissolve");
  set(
    `<div class="check">${I.tick}</div>
     <h1>Vyomdhvani has<br>been <em>removed.</em></h1>
     <p class="lead">${S.keep === "complete" ? "The application and its saved settings are gone." : "The application is gone. Your settings are kept, so a later install picks up where you left off."} Your audio files were not touched.</p>
     <div class="spacer"></div>
     <div class="actions"><button class="btn primary" data-act="close">Close</button></div>`
  );
}

function running(next) {
  showArt("orbit");
  S.afterClose = next;
  set(
    `<div class="eyebrow">ONE MOMENT</div>
     <h2>Vyomdhvani is <em style="font-style:italic;color:var(--accent)">open.</em></h2>
     <p class="lead">Close it to continue. Anything you were working on should be saved first.</p>
     <div class="spacer"></div>
     <div class="actions"><button class="btn primary" data-act="closeapp">Close Vyomdhvani and continue</button><button class="btn ghost" data-act="back">Cancel</button></div>`
  );
}

function failure(msg, retry) {
  shell.classList.remove("working");
  showArt("failure");
  S.retry = retry;
  set(
    `<div class="check bad">${I.cross}</div>
     <h2>Setup could not finish.</h2>
     <p class="lead">${esc(msg)}</p>
     <div class="spacer"></div>
     <div class="actions">${retry ? '<button class="btn primary" data-act="retry">Try again</button>' : ""}<button class="btn ghost" data-act="close">Close</button></div>`
  );
}

// ---------------------------------------------------------------- flows
async function ensureClosed(next) {
  if (await invoke("check_running", { dir: S.info.dir || S.opts.dir })) return running(next);
  next();
}

function startInstall(mode) {
  S.flow = "install";
  progress(mode === "modify" ? "APPLYING" : mode === "install" ? "INSTALLING" : mode.toUpperCase().replace("UPDATE", "UPDATING").replace("REPAIR", "REPAIRING"), mode === "modify" ? "Applying changes" : mode === "install" ? "Installing Vyomdhvani" : mode === "update" ? "Updating Vyomdhvani" : "Repairing Vyomdhvani", INSTALL_STEPS);
  invoke("run_install", { options: opts(mode) });
}

function startRemove() {
  S.flow = "remove";
  progress("REMOVING", "Removing Vyomdhvani", S.keep === "complete" ? [...REMOVE_STEPS, ["data", "Removing saved settings"]] : REMOVE_STEPS);
  invoke("run_uninstall", { complete: S.keep === "complete" });
}

const actions = {
  customize() {
    S.customOpen = !S.customOpen;
    $("#drawer").classList.toggle("open", S.customOpen);
    view.classList.toggle("custom", S.customOpen);
  },
  async browse() {
    const p = await invoke("pick_folder");
    if (p) {
      S.opts.dir = /vyomdhvani$/i.test(p) ? p : p.replace(/[\\/]$/, "") + "\\Vyomdhvani";
      $("#dir").value = S.opts.dir;
    }
  },
  toggle(el) {
    const k = el.dataset.key;
    const on = el.getAttribute("aria-checked") !== "true";
    el.setAttribute("aria-checked", on);
    if (k === "launch") S.launch = on;
    else S.opts[k] = on;
  },
  install() {
    const f = $("#dir");
    if (f) S.opts.dir = f.value.trim();
    S.info.dir = "";
    startInstall("install");
  },
  doc(el) {
    invoke("open_document", { dir: S.opts.dir || S.info.dir, name: el.dataset.name });
  },
  finish() {
    if (S.launch) invoke("launch_app", { dir: S.opts.dir });
    invoke("quit");
  },
  close() {
    invoke("quit");
  },
  back() {
    maintenance();
  },
  choose(el) {
    S.choice = el.dataset.id;
    S.verify = null;
    maintenance();
  },
  async go() {
    const dir = S.info.dir;
    S.opts = { dir, desktop: S.info.desktop, start: true, assoc: S.info.assoc };
    if (S.choice === "update" || S.choice === "repair") return ensureClosed(() => startInstall(S.choice));
    if (S.choice === "modify") return modify();
    if (S.choice === "verify") {
      const problems = await invoke("run_verify", { dir });
      S.verify = { ok: !problems.length, problems };
      return maintenance();
    }
    S.from = "maintenance";
    uninstall();
  },
  apply() {
    ensureClosed(() => startInstall("modify"));
  },
  keepchoice(el) {
    S.keep = el.dataset.id;
    uninstall();
  },
  remove() {
    if (S.keep === "complete") {
      const m = document.createElement("div");
      m.className = "scrim";
      m.innerHTML = `<div class="modal" role="dialog" aria-modal="true"><h3>Delete saved settings too?</h3><p>Your settings, library list, queue, presets and logs will be deleted. This cannot be undone. Your audio files are not affected.</p><div class="actions"><button class="btn ghost" data-act="cancelmodal">Cancel</button><button class="btn danger" data-act="confirmremove">Delete everything</button></div></div>`;
      $(".stage").appendChild(m);
      return;
    }
    ensureClosed(startRemove);
  },
  cancelmodal() {
    $(".scrim")?.remove();
  },
  confirmremove() {
    $(".scrim")?.remove();
    ensureClosed(startRemove);
  },
  async closeapp() {
    await invoke("close_running", { dir: S.info.dir || S.opts.dir });
    S.afterClose();
  },
  retry() {
    S.retry ? S.retry() : welcome();
  },
};

view.addEventListener("click", (e) => {
  const el = e.target.closest("[data-act]");
  if (el && actions[el.dataset.act]) actions[el.dataset.act](el);
});
$(".stage").addEventListener("click", (e) => {
  const el = e.target.closest(".scrim [data-act]");
  if (el && actions[el.dataset.act]) actions[el.dataset.act](el);
});
$("#btn-min").addEventListener("click", () => invoke("win_minimize"));
$("#btn-close").addEventListener("click", () => invoke("quit"));
document.addEventListener("contextmenu", (e) => e.preventDefault());

listen("progress", (e) => onProgress(e.payload));
listen("done", async (e) => {
  const d = e.payload;
  S.info = await invoke("get_info");
  if (!d.ok) {
    if (d.error === "app_running") return running(S.flow === "remove" ? startRemove : () => startInstall(S.flow === "install" && S.info.installed ? "repair" : "install"));
    return failure(d.error, () => (S.info.installed ? maintenance() : welcome()));
  }
  S.flow === "remove" ? removed() : done(d.problems);
});

// ---------------------------------------------------------------- start
(async () => {
  S.info = await invoke("get_info");
  await invoke("boot", { percent: 70, message: "Preparing the interface" });
  S.opts.dir = S.info.installed ? S.info.dir : S.info.default_dir;
  const mode = await invoke("launch_mode");
  if (mode === "uninstall" && S.info.installed) {
    S.from = "direct";
    uninstall();
    return setTimeout(() => invoke("show_main"), Math.max(0, 2100 - performance.now()));
  }
  if (!S.info.has_payload && mode !== "maintenance") {
    failure("This copy of Setup does not contain the application. Download Setup again.");
    return invoke("show_main");
  }
  if (S.info.installed) maintenance();
  else welcome();
  setTimeout(() => invoke("show_main"), Math.max(0, 2100 - performance.now()));
})();
