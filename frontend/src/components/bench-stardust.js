// Vyomdhvani: Bench empty-state backdrop, "Star Dust".
//
// Drawn from the name. Vyom (व्योम) is the sky, the ether that in Indian thought carries sound.
// Dhvani (ध्वनि) is sound and the resonance that lingers after it. Here thousands of specks of
// star dust drift in the dark ether and settle onto the still lines of a resonating tone, the way
// sand gathers on a singing plate. Every few seconds the tone changes: the dust lifts, scatters,
// and re-forms into the next pattern, each one turned a little differently.
//
// Open and full-bleed, no frame, no text. The canvas covers the whole main area of the Bench page;
// the left side fades out so the headline and Open File button stay clean.
//
//   import { createStarDust } from "./bench-stardust.js";
//   const sd = createStarDust(canvasEl);   // options below
//   sd.start();    // animate (24 fps, pauses while the window is hidden, still frame if reduce-motion is on)
//   sd.stop();  sd.destroy();
//   sd.setLevel(v) // 0..1, brightness of the dust (feed it the meter once a file is loaded)

const DEF = {
  signal: [255, 90, 54],   // #FF5A36
  teal: [118, 194, 174],   // the Bench teal
  bone: [233, 228, 216],   // #E9E4D8
  fps: 24,
  dpr: 0,                  // 0 = devicePixelRatio
  density: 1,              // 1 = about 15,000 specks in a 1440x762 area; lower it on slow machines
  clearLeft: 0.34,         // fraction of the width kept clear for the headline
  level: 1,
  seed: 11,
  // the tones, one pattern each: [n, m, turn (radians), sign, size]
  //   n, m  : how many times the ether rings across and down (higher = finer lace)
  //   sign  : -1 or +1 picks one of the two families of figures for that tone
  //   size  : 1 = the default scale; smaller packs more cells on screen
  modes: [
    [3, 7, -0.18, -1, 1.0], [2, 5, 0.0, 1, 0.8], [4, 9, 0.42, -1, 1.0], [1, 6, 0.6, 1, 0.75],
    [5, 8, 0.15, -1, 1.0], [3, 10, -0.4, -1, 1.1], [6, 7, 0.3, 1, 1.0], [2, 9, -0.66, -1, 1.0],
    [4, 5, 0.78, 1, 0.85], [1, 8, -0.2, -1, 0.9], [5, 11, 0.5, 1, 1.15], [3, 4, -0.75, 1, 0.8],
  ],
  hold: 2.4,               // seconds per pattern (a full cycle = hold x number of patterns = 28.8 s)
  speed: 1,                // how fast the dust moves to a new pattern (1 = default, 1.5 = snappier)
};
const TAU = Math.PI * 2;
const clamp = (v, a, b) => (v < a ? a : v > b ? b : v);
const sm = (a, b, x) => { const t = clamp((x - a) / (b - a), 0, 1); return t * t * (3 - 2 * t); };
const rgba = (c, a) => `rgba(${c[0] | 0},${c[1] | 0},${c[2] | 0},${a})`;
function rng(seed) { return () => { seed |= 0; seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }

export function createStarDust(canvas, options = {}) {
  const o = { ...DEF };
  for (const [k, v] of Object.entries(options)) if (v !== undefined) o[k] = v; // skip undefined props
  const ctx = canvas.getContext("2d");
  const glow = document.createElement("canvas"), gctx = glow.getContext("2d");
  let W = 1, H = 1, D = 1, raf = 0, run = false, t0 = 0, last = -1;
  let N = 0, px = null, py = null, pk = null, ps = null, bucketOf = null, order = null, stars = null, simT = 0, R = rng(o.seed), M = [];
  const DT = 1 / 30;
  const SETTLE = 3; // seconds of motion simulated before the dust is first shown; spread over the first frames, never in one go
  const cycle = () => o.hold * o.modes.length;

  // colour buckets: the dust is drawn in 6 x 6 x 6 groups (warmth, coolness, brightness) so each group is one fill style
  const QO = 6, QT = 6, QA = 6, NB = QO * QT * QA;
  const counts = new Uint32Array(NB + 1);
  let styles = null;
  const buildStyles = () => {
    styles = new Array(NB);
    for (let a = 0; a < QO; a++) for (let b = 0; b < QT; b++) for (let c = 0; c < QA; c++) {
      const wo = Math.min(0.95, ((a + 0.5) / QO) * 0.95), wt = Math.min(0.85, ((b + 0.5) / QT) * 0.85);
      const col = [0, 1, 2].map((j) => o.bone[j] + (o.signal[j] - o.bone[j]) * wo + (o.teal[j] - o.bone[j]) * wt);
      styles[(a * QT + b) * QA + c] = rgba(col, Math.min(1, ((c + 0.5) / QA) * o.level));
    }
  };

  function resize() {
    const r = canvas.getBoundingClientRect();
    // the dust is soft by nature: past 1.25x the extra pixels cost a lot and show nothing
    D = o.dpr || Math.min(window.devicePixelRatio || 1, 1.25); W = Math.max(1, r.width); H = Math.max(1, r.height);
    canvas.width = Math.round(W * D); canvas.height = Math.round(H * D);
    glow.width = Math.max(1, Math.round(canvas.width / 4)); glow.height = Math.max(1, Math.round(canvas.height / 4));
    N = 0; stars = null;
    // per pattern constants, so a point of the field costs four cosines and four sines
    M = o.modes.map((m) => ({ L: H * 0.7 * m[4], c: Math.cos(m[2]), s: Math.sin(m[2]), pn: Math.PI * m[0], pm: Math.PI * m[1], sg: m[3] }));
  }

  // the resonating ether: a Chladni figure, cos(n.pi.u)cos(m.pi.v) + sign cos(m.pi.u)cos(n.pi.v); value and gradient in one go
  let fv = 0, fx = 0, fy = 0, fa = null, fb = null, fs = 0;
  function chl(x, y, m) {
    const dx = x - W * 0.7, dy = y - H * 0.5, iL = 1 / m.L;
    const u = (dx * m.c - dy * m.s) * iL, v = (dx * m.s + dy * m.c) * iL;
    const an = m.pn * u, am = m.pm * u, bn = m.pn * v, bm = m.pm * v;
    const cAn = Math.cos(an), sAn = Math.sin(an), cAm = Math.cos(am), sAm = Math.sin(am);
    const cBn = Math.cos(bn), sBn = Math.sin(bn), cBm = Math.cos(bm), sBm = Math.sin(bm);
    fv = cAn * cBm + m.sg * cAm * cBn;
    const du = -m.pn * sAn * cBm - m.sg * m.pm * sAm * cBn;
    const dv = -m.pm * cAn * sBm - m.sg * m.pn * cAm * sBn;
    fx = (du * m.c + dv * m.s) * iL; fy = (-du * m.s + dv * m.c) * iL;
  }
  function phase(t) {
    const cy = cycle(), ph = (((t % cy) + cy) % cy) / o.hold, i = Math.floor(ph);
    fs = sm(0.68, 1.0, ph - i); fa = M[i]; fb = M[(i + 1) % M.length];
  }
  function field(x, y) {
    if (fs <= 0) return chl(x, y, fa);
    if (fs >= 1) return chl(x, y, fb);
    chl(x, y, fa); const v0 = fv, x0 = fx, y0 = fy;
    chl(x, y, fb);
    fv = v0 * (1 - fs) + fv * fs; fx = x0 * (1 - fs) + fx * fs; fy = y0 * (1 - fs) + fy * fs;
  }

  function seed(t) {
    R = rng(o.seed);
    N = Math.round(((W * H) / 70) * o.density);
    px = new Float32Array(N); py = new Float32Array(N); pk = new Float32Array(N); ps = new Float32Array(N);
    bucketOf = new Uint8Array(N); order = new Uint32Array(N);
    for (let i = 0; i < N; i++) { px[i] = W * (0.3 + 0.75 * R()); py[i] = H * (-0.05 + 1.1 * R()); pk[i] = R(); ps[i] = Math.pow(R(), 2.5); }
    stars = []; const ns = Math.round((W * H) / 2600);
    for (let i = 0; i < ns; i++) stars.push({ x: R() * W, y: R() * H, s: Math.pow(R(), 3), p: R() * TAU });
    simT = t - SETTLE;
    if (!styles) buildStyles();
  }
  function step(t, dt) {
    const K = H * 3.4 * o.speed, cap = 380 * o.speed;
    phase(t);
    for (let i = 0; i < N; i++) {
      field(px[i], py[i]);
      // slide toward the still lines; shake harder where the ether is loud
      let vx = -fv * fx * K, vy = -fv * fy * K;
      const sp = Math.hypot(vx, vy);
      if (sp > cap) { vx *= cap / sp; vy *= cap / sp; }
      const shake = 8 + 140 * Math.abs(fv);
      let x = px[i] + (vx + (R() - 0.5) * shake) * dt, y = py[i] + (vy + (R() - 0.5) * shake) * dt;
      if (x < W * 0.25 || x > W * 1.08 || y < -H * 0.08 || y > H * 1.08) { x = W * (0.3 + 0.75 * R()); y = H * R(); }
      px[i] = x; py[i] = y;
    }
  }
  // move the dust forward to time t in fixed steps: for one exact frame (a still, an export)
  function advance(t) {
    if (!N || t < simT - DT || t - simT > SETTLE + 2) seed(t);
    while (simT < t) { step(simT, DT); simT += DT; }
  }

  // canvas filters are missing on some WebKit builds; without blur the glow pass would only double the dots
  const canBlur = (() => { try { const c = document.createElement("canvas"); c.width = c.height = 5; const x = c.getContext("2d"); x.filter = "blur(1px)"; x.fillStyle = "#fff"; x.fillRect(2, 2, 1, 1); return x.getImageData(0, 2, 1, 1).data[3] > 0; } catch (e) { return false; } })();
  function bloom(alpha, blur) {
    if (!canBlur) return;
    gctx.setTransform(1, 0, 0, 1, 0, 0); gctx.clearRect(0, 0, glow.width, glow.height);
    gctx.filter = `blur(${(blur * D) / 4}px)`; gctx.drawImage(canvas, 0, 0, glow.width, glow.height); gctx.filter = "none";
    ctx.save(); ctx.setTransform(1, 0, 0, 1, 0, 0); ctx.globalCompositeOperation = "lighter"; ctx.globalAlpha = alpha;
    ctx.drawImage(glow, 0, 0, canvas.width, canvas.height); ctx.restore();
  }
  function maskEdges() {
    ctx.save(); ctx.setTransform(D, 0, 0, D, 0, 0); ctx.globalCompositeOperation = "destination-in";
    let g = ctx.createLinearGradient(W * o.clearLeft, 0, W * (o.clearLeft + 0.28), 0);
    g.addColorStop(0, "rgba(0,0,0,0)"); g.addColorStop(1, "rgba(0,0,0,1)"); ctx.fillStyle = g; ctx.fillRect(0, 0, W, H);
    g = ctx.createLinearGradient(0, 0, 0, H);
    g.addColorStop(0, "rgba(0,0,0,0)"); g.addColorStop(0.05, "rgba(0,0,0,1)"); g.addColorStop(0.95, "rgba(0,0,0,1)"); g.addColorStop(1, "rgba(0,0,0,0)");
    ctx.fillStyle = g; ctx.fillRect(0, 0, W, H); ctx.restore();
  }

  function paint(t) {
    ctx.setTransform(D, 0, 0, D, 0, 0); ctx.globalCompositeOperation = "source-over"; ctx.globalAlpha = 1; ctx.clearRect(0, 0, W, H);
    // faint fixed stars behind the dust
    for (const s of stars) {
      const tw = 0.55 + 0.45 * Math.sin((TAU * t) / 4.8 + s.p);
      ctx.fillStyle = rgba(o.bone, (0.05 + 0.3 * s.s) * tw);
      ctx.beginPath(); ctx.arc(s.x, s.y, 0.45 + 0.9 * s.s, 0, TAU); ctx.fill();
    }
    // the dust: warm where the tone is strongest (upper middle), cooling to teal toward the lower right
    const hx = W * 0.74, hy = H * 0.36, cx = W * 0.92, cy = H * 0.86, rh = 2 * (H * 0.24) ** 2, rc = 2 * (H * 0.26) ** 2;
    counts.fill(0);
    for (let i = 0; i < N; i++) {
      const x = px[i], y = py[i];
      const wo = Math.exp(-((x - hx) ** 2 + (y - hy) ** 2) / rh), wt = Math.exp(-((x - cx) ** 2 + (y - cy) ** 2) / rc);
      const tw = 0.6 + 0.4 * Math.sin(TAU * (t / 2.4 + pk[i]));
      const a = (0.35 + 0.55 * ps[i]) * tw;
      const qo = Math.min(QO - 1, (wo * QO) | 0), qt = Math.min(QT - 1, ((wt * 0.85 * QT) / 0.85) | 0), qa = Math.min(QA - 1, (a * QA) | 0);
      const b = (qo * QT + qt) * QA + qa;
      bucketOf[i] = b; counts[b + 1]++;
    }
    for (let b = 0; b < NB; b++) counts[b + 1] += counts[b];
    const at = counts.slice(0, NB);
    for (let i = 0; i < N; i++) order[at[bucketOf[i]]++] = i;
    let j = 0;
    for (let b = 0; b < NB; b++) {
      const end = counts[b + 1];
      if (j >= end) continue;
      ctx.fillStyle = styles[b]; ctx.beginPath();
      for (; j < end; j++) { const i = order[j], sz = 1.4 + ps[i] * 1.2; ctx.rect(px[i] - sz / 2, py[i] - sz / 2, sz, sz); }
      ctx.fill();
    }
    bloom(0.85, 4);
    const g = ctx.createRadialGradient(hx, hy, 0, hx, hy, H * 0.5);
    g.addColorStop(0, rgba(o.signal, 0.1)); g.addColorStop(1, rgba(o.signal, 0));
    ctx.save(); ctx.globalCompositeOperation = "lighter"; ctx.fillStyle = g; ctx.fillRect(0, 0, W, H); ctx.restore();
    maskEdges();
  }

  function renderAt(t) { advance(t); paint(t); }
  // the running animation: one step per frame, as long as the frame really was, so the motion never jumps
  let settleLeft = 0;
  function frame(now) {
    if (!run) return; raf = requestAnimationFrame(frame);
    if (last >= 0 && now - last < 1000 / o.fps - 2) return;
    const el = last >= 0 ? Math.min(0.06, (now - last) / 1000) : 1 / o.fps; last = now;
    if (!N) { seed(0); settleLeft = SETTLE; }
    if (settleLeft > 0) {
      // the dust gathers into the first pattern over the first moments, a few steps per frame, never in one go
      const began = performance.now();
      while (settleLeft > 0 && performance.now() - began < 10) { step(simT, DT); simT += DT; settleLeft -= DT; }
    } else { step(simT, el); simT += el; }
    paint(simT);
  }
  function start() {
    if (run) return;
    if (window.matchMedia && matchMedia("(prefers-reduced-motion: reduce)").matches) { renderAt(2.6); return; }
    run = true; last = -1; raf = requestAnimationFrame(frame);
  }
  function stop() { run = false; cancelAnimationFrame(raf); }
  const onVis = () => (document.hidden ? stop() : start());
  document.addEventListener("visibilitychange", onVis);
  const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(() => { resize(); if (!run) renderAt(2.6); }) : null;
  if (ro) ro.observe(canvas);
  resize();
  return { start, stop, resize, renderAt, setLevel: (v) => { o.level = v; buildStyles(); }, destroy: () => { stop(); if (ro) ro.disconnect(); document.removeEventListener("visibilitychange", onVis); }, cycleSeconds: cycle() };
}
