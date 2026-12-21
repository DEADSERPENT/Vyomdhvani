// Vyomdhvani Setup: "Setup Sky", the living backdrop behind every Setup screen and the Setup splash.
//
// One field of star dust that re-forms for each moment of Setup, so the whole flow reads as one
// continuous scene instead of a new picture per screen:
//
//   sky      welcome and options   a star rising over the limb of a planet, the horizon below it
//                                  ringing as a waveform, two orbit arcs above (the Vyomdhvani mark,
//                                  drawn in dust)
//   signal   installing            the dust leaves the planet and lines up as a long waveform. Up to
//                                  the playhead it is settled and glowing signal orange; ahead of the
//                                  playhead it still hovers loose. The playhead follows the real progress.
//   orbit    manage, modify        three tilted orbits turning around a small star, sources riding them
//   resonance  installed           the star at full glow, rings of dust spreading out from it
//   dissolve   removing, removed   the mark drifting apart; progress sets how far
//   rest     failure, app open     the planet alone, dimmed, the star nearly out
//
// Plain script (Setup's interface has no bundler): it defines window.VySky.
//
//   const sky = VySky.create(canvasEl, { layout: "setup" });   // or layout: "splash" (800 x 440)
//   sky.scene("sky");             // switch formation; the dust flies to the new shape over about 1.5 s
//   sky.progress(0.37);           // 0..1, for "signal" and "dissolve"
//   sky.start(); sky.stop(); sky.destroy();
//   sky.renderAt(seconds)         // deterministic: step the simulation to a time and draw (used for renders)
//
// Reduced motion: when the system asks for less motion, the dust is placed straight on its shape and
// one still frame is drawn per scene change. No drifting, no flying between shapes.
// Cost: about 3,000 specks at 30 fps on a 960 x 564 canvas; pauses while the window is hidden.

(function () {
  const TAU = Math.PI * 2;
  const SIGNAL = [255, 90, 54], BONE = [233, 228, 216], TEAL = [111, 205, 191], DANGER = [242, 93, 96];
  const clamp = (v, a, b) => (v < a ? a : v > b ? b : v);
  const mix = (a, b, t) => a + (b - a) * t;
  function rng(seed) { return () => { seed |= 0; seed = (seed + 0x6d2b79f5) | 0; let t = Math.imul(seed ^ (seed >>> 15), 1 | seed); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 4294967296; }; }
  const gauss = (u) => { const a = clamp(u, 1e-4, 1 - 1e-4); return Math.sqrt(-2 * Math.log(a)) * Math.cos(TAU * ((a * 7.31) % 1)); };

  // Where things sit, per window. Units are CSS pixels of the canvas.
  const LAYOUTS = {
    // main Setup window, 960 x 600: canvas covers 960 x 564 under the title bar; the content panel covers the right 456 px
    setup: (W, H) => ({ fx: 238, limbTop: H * 0.50, Rl: 385, sc: 0.87, x0: 30, x1: 466, bandY: H * 0.42, clipX: 500 }),
    // the same scene as the main window, with nothing kept clear on the right: full-window background artwork
    backdrop: (W, H) => ({ fx: 238, limbTop: H * 0.50, Rl: 385, sc: 0.87, x0: 30, x1: 466, bandY: H * 0.42, clipX: W }),
    // the scene centred, for a tall artwork panel such as 420 x 600
    art: (W, H) => ({ fx: W * 0.5, limbTop: H * 0.56, Rl: W * 0.9, sc: W / 480, x0: W * 0.05, x1: W * 0.95, bandY: H * 0.46, clipX: W }),
    // splash 800 x 440: the scene on the right, text on the left
    splash: (W, H) => ({ fx: W * 0.69, limbTop: H * 0.60, Rl: 330, sc: 0.74, x0: W * 0.4, x1: W * 0.96, bandY: H * 0.5, clipX: W }),
  };

  // Per scene: the glow and planet settings the look eases toward.
  const LOOK = {
    sky:       { starA: 1.0, starR: 1.0, limbA: 1.0, limbDy: 0,   ringA: 0 },
    signal:    { starA: 0.0, starR: 0.6, limbA: 0.0, limbDy: 120, ringA: 0 },
    orbit:     { starA: 0.6, starR: 0.6, limbA: 0.55, limbDy: 70, ringA: 0 },
    resonance: { starA: 1.0, starR: 1.35, limbA: 0.7, limbDy: 50, ringA: 1 },
    dissolve:  { starA: 0.5, starR: 0.8, limbA: 0.6, limbDy: 0,   ringA: 0 },
    rest:      { starA: 0.12, starR: 0.6, limbA: 0.5, limbDy: 20, ringA: 0 },
  };

  function create(canvas, options = {}) {
    const o = Object.assign({ layout: "setup", density: 1, fps: 30, seed: 7, dpr: 0, reduceMotion: null }, options);
    const ctx = canvas.getContext("2d");
    const glowC = document.createElement("canvas"), gctx = glowC.getContext("2d");
    let W = 1, H = 1, D = 1, L = null, parts = [], R = rng(o.seed);
    let sceneName = "sky", prog = 0, progShown = 0, simT = 0, raf = 0, running = false, lastNow = 0, lastDraw = -1;
    const look = Object.assign({}, LOOK.sky);
    const reduce = () => (o.reduceMotion !== null ? o.reduceMotion : window.matchMedia && matchMedia("(prefers-reduced-motion: reduce)").matches);

    function resize() {
      const r = canvas.getBoundingClientRect();
      D = o.dpr || window.devicePixelRatio || 1; W = Math.max(1, r.width); H = Math.max(1, r.height);
      canvas.width = Math.round(W * D); canvas.height = Math.round(H * D);
      glowC.width = Math.max(1, canvas.width >> 1); glowC.height = Math.max(1, canvas.height >> 1);
      L = LAYOUTS[o.layout](W, H);
      if (!parts.length) seed();
    }
    function seed() {
      R = rng(o.seed); parts = [];
      const n = Math.round((o.layout === "splash" ? 2600 : 3000) * o.density);
      for (let i = 0; i < n; i++) parts.push({ k: R(), q: R(), r: R(), r2: R(), s: Math.pow(R(), 2.4), rate: 2.2 + 2.8 * R(), x: R() * W, y: R() * H, a: 0, c: 0, t: 0 });
    }

    // ---------------------------------------------------------------- formations: target for one speck at time t
    const T = { x: 0, y: 0, a: 0, c: 0, t: 0, d: 0 };
    function starPos() { return [L.fx, L.limbTop - 48 * L.sc + look.limbDy * L.sc * 0.4]; }

    function fSky(p, t, g, out, dim) {
      const sc = L.sc, lt = L.limbTop + look.limbDy * L.sc, cy = lt + L.Rl;
      out.d = 0;
      if (g < 0.40) { // the limb of the planet
        const u = (p.q * 2 - 1), th = Math.sign(u) * Math.pow(Math.abs(u), 1.25) * Math.asin(Math.min(1, 330 * sc / L.Rl));
        let d = Math.abs(gauss(p.r)) * 4.5 * sc; if (p.r2 < 0.22) d += Math.abs(gauss(p.r2 * 4.3)) * 28 * sc;
        out.x = L.fx + (L.Rl - d) * Math.sin(th); out.y = cy - (L.Rl - d) * Math.cos(th);
        const top = Math.exp(-((th / 0.22) ** 2));
        out.c = 0.75 * top; out.t = 0;
        out.a = (0.32 + 0.6 * Math.pow(Math.cos(th), 14)) * (0.78 + 0.22 * Math.sin(th * 9 - t * 1.1)) * (d > 8 * sc ? 0.45 : 1);
      } else if (g < 0.55) { // the horizon ringing as a waveform under the limb
        const j = Math.floor(p.q * 17) - 8, env = Math.exp(-((j / 4.6) ** 2));
        const h = (8 + 74 * env * (0.55 + 0.45 * Math.sin(t * 3.1 + j * 0.9 + Math.sin(t * 1.3 + j) * 0.8))) * sc;
        out.x = L.fx + j * 11 * sc + gauss(p.r2) * 0.5; out.y = lt + 72 * sc + (p.r - 0.5) * h;
        out.c = env * 0.55; out.t = 0; out.a = 0.55 + 0.4 * env;
      } else if (g < 0.70) { // the star
        const [sx, sy] = starPos(); const pulse = 1 + 0.06 * Math.sin(t * 1.7);
        if (p.q < 0.8) {
          const ray = Math.floor(p.q / 0.2), len = [74, 50, 60, 60][ray] * sc * pulse * look.starR, s = Math.pow(p.r, 2.3) * len;
          const w = (1.6 * (1 - s / len) + 0.35) * gauss(p.r2);
          const dx = [0, 0, -1, 1][ray], dy = [-1, 1, 0, 0][ray];
          out.x = sx + dx * s - dy * w; out.y = sy + dy * s + dx * w; out.a = 0.95 - 0.5 * (s / len);
        } else { out.x = sx + gauss(p.r) * 3.2 * sc; out.y = sy + gauss(p.r2) * 3.2 * sc; out.a = 1; }
        out.c = 0.92 - 0.35 * Math.exp(-((out.x - sx) ** 2 + (out.y - sy) ** 2) / 30); out.t = 0;
        out.a *= look.starA;
      } else if (g < 0.80) { // two orbit arcs over the star, gap at the top, a source riding the outer one
        const [sx, sy] = starPos(); const ring = p.r < 0.45 ? 0 : 1, rad = (ring ? 164 : 122) * sc;
        let ang;
        if (p.q < 0.07 && ring) { ang = 1.5 * Math.PI - 0.7 + 1.4 * ((t * 0.045 + 0.2) % 1); out.c = 1; out.a = 1; }
        else {
          const side = p.q < 0.535 ? -1 : 1, u = (p.q % 0.465) / 0.465;
          ang = 1.5 * Math.PI + side * (0.06 + u * 0.66);
          out.c = 0; out.a = (0.5 + 0.35 * Math.sin(ang * 6 + t * 0.9)) * (1 - 0.6 * u);
        }
        out.x = sx + Math.cos(ang) * rad + gauss(p.r2) * 0.6; out.y = sy + 30 * sc + Math.sin(ang) * rad + gauss(p.r2 * 0.7) * 0.6;
        out.t = 0;
      } else dust(p, t, out);
      if (dim !== undefined) out.a *= dim;
    }
    function dust(p, t, out) {
      out.x = p.q * W * 1.02 + 18 * Math.sin(t * 0.07 + p.k * 6.2); out.y = p.r * H + 12 * Math.cos(t * 0.05 + p.k * 9.1);
      out.a = (0.07 + 0.3 * p.s) * (0.6 + 0.4 * Math.sin(t * 0.9 + p.k * 20)); out.c = p.k < 0.08 ? 0.8 : 0; out.t = p.k > 0.93 ? 0.6 : 0; out.d = 0;
    }
    function fSignal(p, t, g, out) {
      const sc = L.sc; out.d = 0;
      if (g < 0.72) {
        const si = Math.floor(p.r * 7), u = p.q, x = L.x0 + u * (L.x1 - L.x0);
        const f = 1.1 + si * 0.23, ph = si * 1.7, w = 0.55 + 0.12 * si;
        const env = Math.pow(Math.sin(Math.PI * u), 1.3) * (0.7 + 0.3 * Math.sin(t * 0.6 + si));
        const y = L.bandY + env * 84 * sc * Math.sin(TAU * u * f - t * w * 2 + ph) * (si % 2 ? 1 : -0.8);
        const px = L.x0 + progShown * (L.x1 - L.x0);
        if (x <= px) { // settled: on the line, glowing
          const behind = (px - x) / (L.x1 - L.x0);
          out.x = x + gauss(p.r2) * 0.6; out.y = y + gauss(p.k) * 1.1;
          out.c = 0.95 - 0.55 * Math.min(1, behind * 1.6); out.t = 0; out.a = 0.75 + 0.25 * Math.exp(-behind * 8);
        } else { // still loose ahead of the playhead
          const loose = 3 + 13 * Math.min(1, (x - px) / 140);
          out.x = x + gauss(p.r2) * 3; out.y = y + gauss(p.k) * loose + 6 * Math.sin(t * 1.3 + p.k * 30);
          out.c = 0; out.t = 0; out.a = 0.26;
        }
      } else if (g < 0.80) { // the playhead
        const px = L.x0 + progShown * (L.x1 - L.x0), v = (p.q * 2 - 1);
        out.x = px + gauss(p.r) * 0.9; out.y = L.bandY + v * 118 * sc; out.c = 1; out.t = 0; out.a = 0.85 * (1 - Math.abs(v) ** 3);
      } else dust(p, t, out);
    }
    function fResonance(p, t, g, out) {
      const sc = L.sc; out.d = 0;
      if (g < 0.15) return fSky(p, t, 0.55 + (g / 0.15) * 0.15, out); // the star
      if (g < 0.62) {
        const [sx, sy] = starPos(); const n = 6, idx = Math.floor(p.r * n);
        const fr = ((idx / n) + t * 0.085) % 1, rr = (34 + fr * 330) * sc, ang = p.q * TAU;
        out.x = sx + Math.cos(ang) * rr + gauss(p.r2) * 0.8; out.y = sy + 10 * sc + Math.sin(ang) * rr * 0.38 + gauss(p.k) * 0.8;
        out.a = Math.pow(1 - fr, 1.6) * 0.95 * (0.7 + 0.3 * Math.sin(ang * 3 + t)); out.c = (1 - fr) * 0.95; out.t = fr * 0.55;
        return;
      }
      if (g < 0.86) return fSky(p, t, (g - 0.62) / 0.24 * 0.4, out, 0.6); // the limb
      dust(p, t, out);
    }
    function fOrbit(p, t, g, out) {
      const sc = L.sc; out.d = 0;
      if (g < 0.10) return fSky(p, t, 0.55 + (g / 0.10) * 0.15, out);
      if (g < 0.68) {
        const [sx, sy] = starPos(); const oi = Math.floor(p.r * 3);
        const rx = [92, 150, 212][oi] * sc, tilt = [-0.2, 0.14, -0.06][oi], w = [0.26, -0.17, 0.11][oi];
        let ang = p.q * TAU + t * w;
        if (p.r2 < 0.06) { ang = t * w * 1.6 + oi * 2.1 + gauss(p.k) * 0.05; out.c = 1; out.a = 1; } else { out.c = 0; out.a = 0.3 + 0.4 * (0.5 + 0.5 * Math.sin(ang)); }
        const ex = Math.cos(ang) * rx, ey = Math.sin(ang) * rx * 0.34;
        out.x = sx + ex * Math.cos(tilt) - ey * Math.sin(tilt) + gauss(p.k) * 0.6;
        out.y = sy + 26 * sc + ex * Math.sin(tilt) + ey * Math.cos(tilt) + gauss(p.r2 * 0.9) * 0.6; out.t = oi === 1 && p.r2 > 0.06 ? 0.35 : 0;
        return;
      }
      if (g < 0.86) return fSky(p, t, (g - 0.68) / 0.18 * 0.4, out, 0.55);
      dust(p, t, out);
    }
    function fDissolve(p, t, g, out) {
      fSky(p, t, g, out);
      if (g >= 0.80) return;
      const P = clamp(progShown * 0.92 + 0.08, 0, 1), sc = L.sc;
      const dx = (p.k * 2 - 1), dy = -(0.25 + p.r2 * 0.9), n = Math.hypot(dx, dy) || 1, far = P * (0.35 + p.s + p.r * 0.6);
      out.x += (dx / n) * far * 300 * sc + 14 * Math.sin(t * 0.4 + p.k * 40) * P;
      out.y += (dy / n) * far * 220 * sc + 10 * Math.cos(t * 0.3 + p.r * 40) * P;
      out.a *= 1 - 0.78 * P * (0.4 + p.r);
    }
    function fRest(p, t, g, out) {
      fSky(p, t, g, out);
      if (g >= 0.55 && g < 0.80) { out.a *= 0.1; out.c *= 0.4; }
      else if (g < 0.55) out.a *= 0.55;
    }
    const FORM = { sky: fSky, signal: fSignal, resonance: fResonance, orbit: fOrbit, dissolve: fDissolve, rest: fRest };

    // ---------------------------------------------------------------- simulation
    const DT = 1 / 30;
    function step(t, snap) {
      const f = FORM[sceneName] || fSky, lk = LOOK[sceneName] || LOOK.sky, e = snap ? 1 : 1 - Math.exp(-DT * 2.2);
      for (const k in lk) look[k] = mix(look[k], lk[k], e);
      progShown = snap ? prog : progShown + (prog - progShown) * (1 - Math.exp(-DT * 5));
      for (const p of parts) {
        f(p, t, p.k, T, undefined);
        const m = snap ? 1 : 1 - Math.exp(-DT * p.rate);
        p.x += (T.x - p.x) * m; p.y += (T.y - p.y) * m;
        if (!snap) { p.x += gauss(R()) * 0.25; p.y += gauss(R()) * 0.25; }
        const ma = snap ? 1 : 1 - Math.exp(-DT * 3);
        p.a += (T.a - p.a) * ma; p.c += (T.c - p.c) * ma; p.t += (T.t - p.t) * ma;
      }
    }
    function advance(t) {
      if (t < simT - 0.5 || t - simT > 6) simT = t - DT; // a jump: just catch up from here (dust gathers from where it is)
      while (simT < t) { step(simT, false); simT += DT; }
    }

    // ---------------------------------------------------------------- drawing
    const canBlur = (() => { try { const c = document.createElement("canvas"); c.width = c.height = 5; const x = c.getContext("2d"); x.filter = "blur(1px)"; x.fillStyle = "#fff"; x.fillRect(2, 2, 1, 1); return x.getImageData(0, 2, 1, 1).data[3] > 0; } catch (e) { return false; } })();
    const rgba = (c, a) => `rgba(${c[0] | 0},${c[1] | 0},${c[2] | 0},${a})`;
    function radial(x, y, r, col, a, sx = 1, sy = 1) {
      ctx.save(); ctx.translate(x, y); ctx.scale(sx, sy);
      const g = ctx.createRadialGradient(0, 0, 0, 0, 0, r); g.addColorStop(0, rgba(col, a)); g.addColorStop(0.35, rgba(col, a * 0.35)); g.addColorStop(1, rgba(col, 0));
      ctx.fillStyle = g; ctx.fillRect(-r, -r, 2 * r, 2 * r); ctx.restore();
    }
    function paint(t) {
      const sc = L.sc, lt = L.limbTop + look.limbDy * sc, [sx, sy] = starPos();
      ctx.setTransform(D, 0, 0, D, 0, 0); ctx.globalCompositeOperation = "source-over"; ctx.globalAlpha = 1; ctx.clearRect(0, 0, W, H);
      // the planet: a body a shade warmer than the ink, lit along its rim
      if (look.limbA > 0.01) {
        const cy = lt + L.Rl, g = ctx.createLinearGradient(0, lt, 0, lt + 260 * sc);
        g.addColorStop(0, `rgba(40,30,24,${0.55 * look.limbA})`); g.addColorStop(1, "rgba(13,12,10,0)");
        ctx.fillStyle = g; ctx.beginPath(); ctx.arc(L.fx, cy, L.Rl, 0, TAU); ctx.fill();
        radial(L.fx, lt, 260 * sc, SIGNAL, 0.11 * look.limbA, 1.3, 0.32);
      }
      // the dust
      ctx.globalCompositeOperation = "lighter";
      for (const p of parts) {
        if (p.a < 0.01) continue;
        const c0 = BONE[0] + (SIGNAL[0] - BONE[0]) * p.c + (TEAL[0] - BONE[0]) * p.t;
        const c1 = BONE[1] + (SIGNAL[1] - BONE[1]) * p.c + (TEAL[1] - BONE[1]) * p.t;
        const c2 = BONE[2] + (SIGNAL[2] - BONE[2]) * p.c + (TEAL[2] - BONE[2]) * p.t;
        ctx.fillStyle = `rgba(${c0 | 0},${c1 | 0},${c2 | 0},${clamp(p.a, 0, 1) * (0.55 + 0.45 * p.s + 0.25)})`;
        const z = (1.1 + p.s * 1.3) * Math.max(0.8, sc);
        ctx.fillRect(p.x - z / 2, p.y - z / 2, z, z);
      }
      // bloom: a half-size blurred copy laid back over the dust, so glows are rendered light, not flat gradients
      if (canBlur) {
        gctx.setTransform(1, 0, 0, 1, 0, 0); gctx.clearRect(0, 0, glowC.width, glowC.height);
        gctx.filter = `blur(${(5 * D) / 2}px)`; gctx.drawImage(canvas, 0, 0, glowC.width, glowC.height); gctx.filter = "none";
        ctx.save(); ctx.setTransform(1, 0, 0, 1, 0, 0); ctx.globalAlpha = 0.9; ctx.drawImage(glowC, 0, 0, canvas.width, canvas.height); ctx.restore();
      }
      // the star's light: core, halo and an anamorphic streak
      if (look.starA > 0.01) {
        const a = look.starA, r = look.starR;
        radial(sx, sy, 110 * sc * r, SIGNAL, 0.32 * a);
        radial(sx, sy, 22 * sc * r, [255, 214, 196], 0.85 * a);
        radial(sx, sy, 220 * sc * r, SIGNAL, 0.22 * a, 1, 0.035);
        radial(sx, sy, 120 * sc * r, SIGNAL, 0.14 * a, 0.05, 1);
      }
      if (look.ringA > 0.01) radial(sx, sy + 10 * sc, 300 * sc, SIGNAL, 0.06 * look.ringA, 1, 0.42);
      // installing: the playhead's light and a ruler under the waveform
      if (sceneName === "signal") {
        const px = L.x0 + progShown * (L.x1 - L.x0);
        radial(px, L.bandY, 120 * sc, SIGNAL, 0.22, 0.35, 1);
        radial(px, L.bandY, 18 * sc, [255, 214, 196], 0.6);
        ctx.globalCompositeOperation = "source-over";
        const ry = L.bandY + 150 * sc;
        for (let x = L.x0, i = 0; x <= L.x1 + 0.5; x += (L.x1 - L.x0) / 40, i++) {
          ctx.fillStyle = x <= px ? "rgba(255,90,54,0.75)" : "rgba(233,228,216,0.18)";
          const h = i % 10 === 0 ? 9 : i % 5 === 0 ? 6 : 3; ctx.fillRect(x, ry - h, 1, h);
        }
      }
      // keep the right edge clean under the content panel
      if (L.clipX < W) {
        ctx.globalCompositeOperation = "destination-out";
        const g = ctx.createLinearGradient(L.clipX - 40, 0, L.clipX + 20, 0); g.addColorStop(0, "rgba(0,0,0,0)"); g.addColorStop(1, "rgba(0,0,0,1)");
        ctx.fillStyle = g; ctx.fillRect(L.clipX - 40, 0, W, H);
      }
      ctx.globalCompositeOperation = "source-over";
    }

    // ---------------------------------------------------------------- control
    function renderAt(t) { if (!L) resize(); advance(t); paint(t); }
    function still(t) { if (!L) resize(); step(t, true); paint(t); }
    function frame(now) {
      if (!running) return;
      raf = requestAnimationFrame(frame);
      if (document.hidden) return;
      if (now - lastDraw < 1000 / o.fps - 2) return;
      lastDraw = now; renderAt(now / 1000);
    }
    const onVis = () => { if (!document.hidden && reduce()) still(performance.now() / 1000); };
    const ro = window.ResizeObserver ? new ResizeObserver(() => { resize(); if (reduce()) still(performance.now() / 1000); }) : null;
    resize(); if (ro) ro.observe(canvas); document.addEventListener("visibilitychange", onVis);

    return {
      scene(name) { if (!FORM[name]) return; sceneName = name; if (reduce()) still(performance.now() / 1000); },
      get sceneName() { return sceneName; },
      progress(v) { prog = clamp(+v || 0, 0, 1); if (reduce()) still(performance.now() / 1000); },
      start() { if (reduce()) { still(performance.now() / 1000); return; } if (running) return; running = true; raf = requestAnimationFrame(frame); },
      stop() { running = false; cancelAnimationFrame(raf); },
      destroy() { this.stop(); if (ro) ro.disconnect(); document.removeEventListener("visibilitychange", onVis); },
      renderAt, still, resize,
      settle(name, p, t) { sceneName = name; prog = progShown = p || 0; for (const k in LOOK[name]) look[k] = LOOK[name][k]; step(t, true); simT = t; },
    };
  }

  window.VySky = { create, scenes: ["sky", "signal", "orbit", "resonance", "dissolve", "rest"] };
})();
