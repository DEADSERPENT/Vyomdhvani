// Vyomdhvani artwork: every illustration is generated as vector SVG, so it is sharp at any size and display scale.
// One composition per moment (orbit, ribbons, resonance, console, dissolve) and a wide one for the splash (aurora).
// Shared by Setup and the workstation's splash. Deadserpent Studios.
(function () {
  const C = { bg: "#11100F", surf: "#1A1917", border: "#39332E", ivory: "#F1E9DC", muted: "#A49B8E", dim: "#5B544B", accent: "#F15A3A", hot: "#FF8A66", ok: "#5BC4B0", bad: "#FF7A6B" };
  const f = (n) => Math.round(n * 100) / 100;
  const rnd = (seed) => () => ((seed = (seed * 1664525 + 1013904223) >>> 0) / 4294967296);
  const pt = (cx, cy, r, deg) => [cx + r * Math.cos((deg * Math.PI) / 180), cy + r * Math.sin((deg * Math.PI) / 180)];
  const arc = (cx, cy, r, a0, a1) => {
    const [x0, y0] = pt(cx, cy, r, a0), [x1, y1] = pt(cx, cy, r, a1);
    return `M${f(x0)} ${f(y0)} A${r} ${r} 0 ${Math.abs(a1 - a0) > 180 ? 1 : 0} 1 ${f(x1)} ${f(y1)}`;
  };
  const svg = (inner, vb = "0 0 420 420") => `<svg class="scene" viewBox="${vb}" xmlns="http://www.w3.org/2000/svg" overflow="visible" aria-hidden="true">${inner}</svg>`;

  // 1. Welcome: a listening room. Five speakers and a subwoofer around a listener, wavefronts, one source in orbit.
  function orbit() {
    const cx = 210, cy = 210;
    let s = `<defs>
      <radialGradient id="ob"><stop offset="0" stop-color="${C.hot}"/><stop offset="1" stop-color="${C.accent}"/></radialGradient>
      <filter id="oblur" x="-200%" y="-200%" width="500%" height="500%"><feGaussianBlur stdDeviation="8"/></filter>
      <linearGradient id="otrail" gradientUnits="userSpaceOnUse" x1="210" y1="38" x2="60" y2="130"><stop offset="0" stop-color="${C.accent}" stop-opacity=".95"/><stop offset="1" stop-color="${C.accent}" stop-opacity="0"/></linearGradient>
    </defs>`;
    [58, 104, 148].forEach((r, i) => (s += `<circle cx="${cx}" cy="${cy}" r="${r}" fill="none" stroke="${i === 2 ? C.dim : C.border}" stroke-width="1" ${i === 1 ? 'stroke-dasharray="2 6"' : ""}/>`));
    s += `<circle cx="${cx}" cy="${cy}" r="172" fill="none" stroke="${C.ivory}" stroke-opacity=".92" stroke-width="1.5"/>`;
    // speakers: FL FR C SL SR and LFE, each with three wavefronts toward the listener
    const spk = [[-30, "L"], [30, "R"], [0, "C"], [-112, "SL"], [112, "SR"]];
    spk.forEach(([a]) => {
      const [x, y] = pt(cx, cy, 172, a - 90 + 180 * 0);
      const ang = a - 90;
      const [sx, sy] = pt(cx, cy, 172, ang);
      s += `<g transform="translate(${f(sx)} ${f(sy)}) rotate(${ang + 90})"><rect x="-9" y="-6" width="18" height="12" rx="3" fill="${C.surf}" stroke="${C.ivory}" stroke-opacity=".85" stroke-width="1.2"/><circle cx="0" cy="0" r="2.6" fill="${C.ivory}" fill-opacity=".9"/></g>`;
      [34, 56, 80].forEach((d, k) => {
        const rr = 172 - d;
        s += `<path d="${arc(cx, cy, rr, ang - 11, ang + 11)}" fill="none" stroke="${C.ivory}" stroke-opacity="${0.5 - k * 0.14}" stroke-width="1.2" stroke-linecap="round"/>`;
      });
      void x; void y;
    });
    const [lx, ly] = pt(cx, cy, 172, 90 + 40);
    s += `<g transform="translate(${f(lx)} ${f(ly)})"><circle r="7" fill="${C.surf}" stroke="${C.muted}" stroke-width="1.2"/><circle r="2" fill="${C.muted}"/></g>`;
    // the listener
    s += `<circle cx="${cx}" cy="${cy}" r="22" fill="${C.surf}" stroke="${C.ivory}" stroke-opacity=".5"/><circle cx="${cx}" cy="${cy}" r="9" fill="${C.ivory}"/><path d="M${cx - 18} ${cy - 6}a6 9 0 000 12M${cx + 18} ${cy - 6}a6 9 0 010 12" stroke="${C.muted}" stroke-width="1.4" fill="none" stroke-linecap="round"/>`;
    // the source, on its own orbit, with a fading trail
    s += `<g class="spin" style="transform-origin:${cx}px ${cy}px"><path d="${arc(cx, cy, 172, -90 - 38, -90)}" fill="none" stroke="url(#otrail)" stroke-width="3" stroke-linecap="round"/><circle cx="${cx}" cy="38" r="17" fill="${C.accent}" filter="url(#oblur)" opacity=".8"/><circle cx="${cx}" cy="38" r="9.5" fill="url(#ob)"/></g>`;
    return svg(s);
  }

  // 2. Installing: signal ribbons. The bright part follows the progress; `clip-rib` and `play` are moved by the UI.
  function ribbons() {
    const r = rnd(7), N = 26, W = 420;
    const paths = [];
    for (let i = 0; i < N; i++) {
      const A = 14 + r() * 62, fq = 0.012 + r() * 0.028, ph = r() * 6.28, f2 = fq * (1.6 + r()), a2 = A * 0.35, y0 = 210 + (i - N / 2) * 2.4;
      let d = "";
      for (let x = 0; x <= W; x += 6) {
        const t = x / W, env = Math.sin(Math.PI * t) ** 1.15;
        const y = y0 + (Math.sin(x * fq + ph) * A + Math.sin(x * f2 + ph * 2) * a2) * env;
        d += (x ? "L" : "M") + f(x) + " " + f(y);
      }
      paths.push([d, 0.35 + r() * 0.65]);
    }
    const draw = (stroke, op) => paths.map(([d, o]) => `<path d="${d}" fill="none" stroke="${stroke}" stroke-opacity="${f(o * op)}" stroke-width="1.1" stroke-linecap="round"/>`).join("");
    return svg(`<defs>
      <linearGradient id="rg" x1="0" x2="1"><stop offset="0" stop-color="${C.ivory}"/><stop offset=".55" stop-color="${C.hot}"/><stop offset="1" stop-color="${C.accent}"/></linearGradient>
      <clipPath id="rclip"><rect id="clip-rib" x="-10" y="0" width="0" height="420"/></clipPath>
      <filter id="rglow" x="-20%" y="-20%" width="140%" height="140%"><feGaussianBlur stdDeviation="3"/></filter>
    </defs>
    <g stroke="${C.border}" stroke-width="1" opacity=".6"><path d="M0 210H420M0 120H420M0 300H420" stroke-dasharray="2 7"/></g>
    <g>${draw(C.dim, 0.75)}</g>
    <g clip-path="url(#rclip)"><g filter="url(#rglow)" opacity=".7">${draw("url(#rg)", 1)}</g>${draw("url(#rg)", 1)}</g>
    <g id="play" transform="translate(0 0)"><line x1="0" y1="86" x2="0" y2="334" stroke="${C.accent}" stroke-width="1.4"/><circle cx="0" cy="210" r="4.5" fill="${C.accent}"/><circle cx="0" cy="210" r="11" fill="${C.accent}" opacity=".25"/></g>
    <g font-family="Cascadia Mono, Consolas, monospace" font-size="8.5" fill="${C.dim}" letter-spacing="2"><text x="0" y="372">0 : 00</text><text x="420" y="372" text-anchor="end">SIGNAL PATH</text></g>`);
  }

  // 3. Done: resonance. Rings radiate from the centre; a tick scale turns around them like a dial.
  function resonance(ok = true) {
    const col = ok ? C.ok : C.bad, cx = 210, cy = 210;
    let s = `<defs><radialGradient id="rc${ok ? 1 : 0}"><stop offset="0" stop-color="${col}" stop-opacity=".32"/><stop offset="1" stop-color="${col}" stop-opacity="0"/></radialGradient>
      <linearGradient id="rl${ok ? 1 : 0}" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="${C.ivory}"/><stop offset="1" stop-color="${col}"/></linearGradient></defs>`;
    s += `<circle cx="${cx}" cy="${cy}" r="120" fill="url(#rc${ok ? 1 : 0})"/>`;
    for (let i = 1; i <= 9; i++) s += `<circle class="ring" style="animation-delay:${f(-i * 0.45)}s;transform-origin:${cx}px ${cy}px" cx="${cx}" cy="${cy}" r="${i * 19 + 8}" fill="none" stroke="url(#rl${ok ? 1 : 0})" stroke-opacity="${f(0.95 - i * 0.095)}" stroke-width="${i === 1 ? 1.8 : 1}"/>`;
    let ticks = "";
    for (let a = 0; a < 360; a += 3) {
      const major = a % 15 === 0, [x0, y0] = pt(cx, cy, 190, a), [x1, y1] = pt(cx, cy, major ? 204 : 198, a);
      ticks += `<line x1="${f(x0)}" y1="${f(y0)}" x2="${f(x1)}" y2="${f(y1)}" stroke="${major ? C.ivory : C.muted}" stroke-opacity="${major ? 0.85 : 0.4}" stroke-width="${major ? 1.4 : 1}"/>`;
    }
    s += `<g class="spin slow" style="transform-origin:${cx}px ${cy}px">${ticks}<circle cx="${cx}" cy="${cy - 207}" r="3.4" fill="${col}"/></g>`;
    s += ok
      ? `<circle cx="${cx}" cy="${cy}" r="34" fill="${C.surf}" stroke="${col}" stroke-width="1.6"/><path d="M${cx - 13} ${cy + 1}l9 9 18-20" stroke="${col}" stroke-width="3" fill="none" stroke-linecap="round" stroke-linejoin="round"/>`
      : `<circle cx="${cx}" cy="${cy}" r="34" fill="${C.surf}" stroke="${col}" stroke-width="1.6"/><path d="M${cx} ${cy - 14}v16M${cx} ${cy + 12}v.5" stroke="${col}" stroke-width="3" stroke-linecap="round"/>`;
    return svg(s);
  }

  // 4. Maintenance: a console. Six dials and a meter bridge.
  function console_() {
    const names = ["SPATIAL", "EQ", "DYNAMICS", "OUTPUT", "LIMIT", "GAIN"], vals = [0.72, 0.45, 0.6, 0.85, 0.3, 0.55], r = rnd(3);
    let s = `<defs><linearGradient id="kn" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#2E2A26"/><stop offset="1" stop-color="#191715"/></linearGradient>
      <linearGradient id="kv" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="${C.hot}"/><stop offset="1" stop-color="${C.accent}"/></linearGradient></defs>
      <rect x="6" y="46" width="408" height="258" rx="18" fill="${C.surf}" stroke="${C.border}"/>
      <rect x="14" y="54" width="392" height="242" rx="12" fill="none" stroke="${C.border}" stroke-opacity=".55" stroke-dasharray="1 5"/>`;
    names.forEach((n, i) => {
      const col = i % 3, row = (i / 3) | 0, cx = 76 + col * 134, cy = 118 + row * 110, v = vals[i];
      s += `<path d="${arc(cx, cy, 35, 135, 405)}" fill="none" stroke="${C.border}" stroke-width="4" stroke-linecap="round"/>`;
      s += `<path d="${arc(cx, cy, 35, 135, 135 + 270 * v)}" fill="none" stroke="url(#kv)" stroke-width="4" stroke-linecap="round"/>`;
      s += `<circle cx="${cx}" cy="${cy}" r="25" fill="url(#kn)" stroke="#4a443d"/><circle cx="${cx}" cy="${cy}" r="20" fill="none" stroke="#ffffff10"/>`;
      const [x1, y1] = pt(cx, cy, 8, 135 + 270 * v), [x2, y2] = pt(cx, cy, 21, 135 + 270 * v);
      s += `<line x1="${f(x1)}" y1="${f(y1)}" x2="${f(x2)}" y2="${f(y2)}" stroke="${C.ivory}" stroke-width="2.4" stroke-linecap="round"/>`;
      s += `<text x="${cx}" y="${cy + 54}" text-anchor="middle" font-family="Cascadia Mono, Consolas, monospace" font-size="8.5" letter-spacing="2" fill="${C.muted}">${n}</text>`;
    });
    let m = "";
    for (let i = 0; i < 28; i++) {
      const h = 6 + r() * 36 * Math.sin((Math.PI * (i + 1)) / 29) + 4;
      m += `<rect class="mt" style="animation-delay:${f(-r() * 2)}s" x="${28 + i * 13.4}" y="${346 - h}" width="8" height="${f(h)}" rx="2" fill="${i > 22 ? C.accent : i > 17 ? C.hot : C.ivory}" fill-opacity="${i > 17 ? 0.95 : 0.5}"/>`;
    }
    return svg(s + `<g transform-origin="210 346">${m}</g><line x1="22" y1="352" x2="398" y2="352" stroke="${C.border}"/>`);
  }

  // 5. Removal: the orbit comes apart and drifts away.
  function dissolve() {
    const r = rnd(11), cx = 210, cy = 210;
    let s = `<defs><radialGradient id="dg"><stop offset="0" stop-color="${C.muted}" stop-opacity=".25"/><stop offset="1" stop-color="${C.muted}" stop-opacity="0"/></radialGradient></defs><circle cx="${cx}" cy="${cy}" r="170" fill="url(#dg)"/>`;
    [150, 104, 58].forEach((rr, i) => (s += `<circle cx="${cx}" cy="${cy}" r="${rr}" fill="none" stroke="${C.muted}" stroke-opacity="${0.55 - i * 0.14}" stroke-width="1.2" stroke-dasharray="${i === 0 ? "1 7" : i === 1 ? "14 10" : "3 5"}"/>`));
    s += `<circle cx="${cx}" cy="${cy}" r="172" fill="none" stroke="${C.ivory}" stroke-opacity=".5" stroke-width="1.4" stroke-dasharray="90 14 30 14 4 14"/>`;
    for (let i = 0; i < 110; i++) {
      const a = r() * 360, d0 = 60 + r() * 120, sz = 0.8 + r() * 2.6, dist = 26 + r() * 70, [x, y] = pt(cx, cy, d0, a), [dx, dy] = pt(0, 0, dist, a);
      s += `<circle class="dust" style="--dx:${f(dx)}px;--dy:${f(dy)}px;animation-delay:${f(-r() * 6)}s;animation-duration:${f(4 + r() * 5)}s" cx="${f(x)}" cy="${f(y)}" r="${f(sz)}" fill="${r() > 0.82 ? C.accent : C.ivory}" fill-opacity="${f(0.25 + r() * 0.6)}"/>`;
    }
    s += `<circle cx="${cx}" cy="${cy}" r="6" fill="${C.ivory}" fill-opacity=".85"/><circle cx="${cx + 120}" cy="${cy - 124}" r="7" fill="${C.accent}" fill-opacity=".8"/><circle cx="${cx + 120}" cy="${cy - 124}" r="18" fill="${C.accent}" fill-opacity=".14"/>`;
    return svg(s);
  }

  // Setup splash: the sound-field landscape. A calm sun over ridges drawn as waveforms that swell toward it and carry its ripples.
  function aurora(w = 486, h = 438) {
    const r = rnd(21), sx = w * 0.52, sy = h * 0.36, horizon = h * 0.62;
    let s = `<defs>
      <linearGradient id="sky" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#0c0b0a"/><stop offset=".55" stop-color="#171110"/><stop offset=".84" stop-color="#3d1910"/><stop offset="1" stop-color="#8f3220"/></linearGradient>
      <radialGradient id="sun"><stop offset="0" stop-color="#F7A98C"/><stop offset=".5" stop-color="#EE7A59"/><stop offset="1" stop-color="#D84A2C"/></radialGradient>
      <radialGradient id="halo"><stop offset="0" stop-color="${C.accent}" stop-opacity=".42"/><stop offset="1" stop-color="${C.accent}" stop-opacity="0"/></radialGradient>
      <linearGradient id="rim" x1="0" x2="1"><stop offset="0" stop-color="${C.ivory}" stop-opacity="0"/><stop offset=".5" stop-color="${C.ivory}" stop-opacity=".75"/><stop offset="1" stop-color="${C.ivory}" stop-opacity="0"/></linearGradient>
    </defs><rect width="${w}" height="${h}" fill="url(#sky)"/>`;
    for (let i = 0; i < 44; i++) s += `<circle cx="${f(r() * w)}" cy="${f(r() * h * 0.5)}" r="${f(0.4 + r() * 0.9)}" fill="${C.ivory}" fill-opacity="${f(0.12 + r() * 0.38)}"/>`;
    s += `<circle cx="${sx}" cy="${sy}" r="190" fill="url(#halo)"/>`;
    [128, 102, 80].forEach((rr, i) => (s += `<circle cx="${sx}" cy="${sy}" r="${rr}" fill="none" stroke="${C.ivory}" stroke-opacity="${0.42 - i * 0.1}" stroke-width="1"/>`));
    s += `<circle cx="${sx}" cy="${sy}" r="60" fill="url(#sun)" fill-opacity=".94"/>`;
    s += `<ellipse cx="${sx}" cy="${sy}" rx="${w * 0.58}" ry="${h * 0.14}" fill="none" stroke="url(#rim)" stroke-width="1.2" transform="rotate(-15 ${sx} ${sy})"/>`;
    s += `<circle cx="${f(sx - w * 0.4)}" cy="${f(sy - 22)}" r="4.5" fill="${C.ivory}" fill-opacity=".9"/>`;
    // ridges: waveforms whose amplitude swells toward the sun, as if the sound were travelling through them
    const tones = ["#34150e", "#2a110b", "#200e08", "#170b07", "#100806", "#0b0504"];
    tones.forEach((tone, k) => {
      const base = horizon + k * h * 0.075, amp = 14 + k * 9, fq = 0.019 + k * 0.005, ph = r() * 6;
      let d = `M0 ${h} L0 ${f(base)}`;
      for (let x = 0; x <= w; x += 4) {
        const swell = 0.42 + 0.58 * Math.exp(-(((x - sx) / (w * 0.34)) ** 2));
        d += ` L${x} ${f(base - Math.abs(Math.sin(x * fq + ph) * amp * swell) - Math.sin(x * fq * 2.6 + ph) * amp * 0.2 * swell)}`;
      }
      s += `<path d="${d} L${w} ${h} Z" fill="${tone}"/>`;
      if (k < 4) s += `<path d="${d}" fill="none" stroke="${C.accent}" stroke-opacity="${f(0.42 - k * 0.09)}" stroke-width="1"/>`;
      if (k === 2) {
        // the sun's ripples reaching the ridges: flattened rings centred under the sun
        for (let i = 1; i <= 6; i++) s += `<ellipse cx="${sx}" cy="${f(horizon + 26)}" rx="${40 + i * 46}" ry="${f((40 + i * 46) * 0.13)}" fill="none" stroke="${C.hot}" stroke-opacity="${f(0.26 - i * 0.032)}" stroke-width="1"/>`;
      }
    });
    return svg(s, `0 0 ${w} ${h}`);
  }

  // Workstation splash: a spatial field. A source at the centre of nested spheres (horizon rings, meridians), speakers placed by
  // azimuth and elevation around it, with measurement ticks. Foreshortened ellipses give the depth.
  function wavefront(w = 486, h = 438) {
    const r = rnd(5), cx = w * 0.43, cy = h * 0.53;
    let s = `<defs>
      <linearGradient id="wbg" x1="0" y1="1" x2="1" y2="0"><stop offset="0" stop-color="#27100a"/><stop offset=".5" stop-color="#130d0b"/><stop offset="1" stop-color="#0b0a09"/></linearGradient>
      <radialGradient id="wsrc"><stop offset="0" stop-color="#FFD2BE"/><stop offset=".3" stop-color="${C.hot}"/><stop offset="1" stop-color="${C.accent}"/></radialGradient>
      <radialGradient id="whalo"><stop offset="0" stop-color="${C.accent}" stop-opacity=".5"/><stop offset="1" stop-color="${C.accent}" stop-opacity="0"/></radialGradient>
      <filter id="wb" x="-200%" y="-200%" width="500%" height="500%"><feGaussianBlur stdDeviation="9"/></filter>
    </defs><rect width="${w}" height="${h}" fill="url(#wbg)"/>`;
    for (let i = 0; i < 60; i++) s += `<circle cx="${f(r() * w)}" cy="${f(r() * h)}" r="${f(0.4 + r() * 0.8)}" fill="${C.ivory}" fill-opacity="${f(0.06 + r() * 0.26)}"/>`;
    s += `<circle cx="${cx}" cy="${cy}" r="${h * 0.58}" fill="url(#whalo)" opacity=".65"/>`;
    // the field: horizon rings (flattened) and meridians (narrow vertical ellipses) of three nested spheres
    [64, 118, 176].forEach((R, i) => {
      const op = 0.78 - i * 0.2;
      s += `<ellipse cx="${cx}" cy="${cy}" rx="${R}" ry="${f(R * 0.3)}" fill="none" stroke="${C.ivory}" stroke-opacity="${f(op)}" stroke-width="${i === 2 ? 1.2 : 1}"/>`;
      s += `<circle cx="${cx}" cy="${cy}" r="${R}" fill="none" stroke="${C.ivory}" stroke-opacity="${f(op * 0.5)}" stroke-width="1" ${i === 1 ? 'stroke-dasharray="3 6"' : ""}/>`;
      [0.42, 0.78].forEach((k) => (s += `<ellipse cx="${cx}" cy="${cy}" rx="${f(R * k)}" ry="${R}" fill="none" stroke="${C.ivory}" stroke-opacity="${f(op * 0.26)}" stroke-width="1"/>`));
    });
    // propagation: wavefronts leaving the source, dashed, fading outward
    for (let i = 1; i <= 5; i++) s += `<circle cx="${cx}" cy="${cy}" r="${f(176 + i * 26)}" fill="none" stroke="${C.hot}" stroke-opacity="${f(0.3 - i * 0.05)}" stroke-width="1" stroke-dasharray="${i % 2 ? "2 7" : "10 9"}"/>`;
    // azimuth scale on the outer horizon ring, and the axes through the source
    s += `<line x1="${cx - 196}" y1="${cy}" x2="${cx + 196}" y2="${cy}" stroke="${C.ivory}" stroke-opacity=".18"/><line x1="${cx}" y1="${cy - 186}" x2="${cx}" y2="${cy + 98}" stroke="${C.ivory}" stroke-opacity=".18"/>`;
    for (let a = 0; a < 360; a += 15) {
      const rad = (a * Math.PI) / 180, x1 = cx + 176 * Math.cos(rad), y1 = cy + 176 * 0.3 * Math.sin(rad), x2 = cx + 183 * Math.cos(rad), y2 = cy + 183 * 0.3 * Math.sin(rad);
      s += `<line x1="${f(x1)}" y1="${f(y1)}" x2="${f(x2)}" y2="${f(y2)}" stroke="${C.ivory}" stroke-opacity="${a % 90 === 0 ? 0.8 : 0.35}"/>`;
    }
    s += `<g font-family="Cascadia Mono, Consolas, monospace" font-size="7.5" fill="${C.muted}" letter-spacing="1.2"><text x="${f(cx + 190)}" y="${f(cy + 3)}">0°</text><text x="${f(cx - 6)}" y="${f(cy + 62)}">AZ</text><text x="${f(cx + 6)}" y="${f(cy - 176)}">EL +90°</text><text x="${f(cx - 210)}" y="${f(cy + 3)}">180°</text></g>`;
    // speakers: azimuth, elevation (stem to the floor plane), colour for the active one
    [[-132, 38, 0], [-66, 30, 0], [-22, 34, 1], [30, 30, 0], [72, 26, 0], [118, 28, 0]].forEach(([az, rr, hot], k) => {
      const R = 128 + (k % 2) * 30, el = [30, 44, 22, 38, 18, 34][k], rad = (az * Math.PI) / 180;
      const fx = cx + R * Math.cos(rad), fy = cy + R * 0.3 * Math.sin(rad), ty = fy - el;
      void rr;
      s += `<line x1="${f(fx)}" y1="${f(fy)}" x2="${f(fx)}" y2="${f(ty)}" stroke="${C.ivory}" stroke-opacity=".3" stroke-dasharray="2 3"/><ellipse cx="${f(fx)}" cy="${f(fy)}" rx="5" ry="1.6" fill="none" stroke="${C.ivory}" stroke-opacity=".4"/>`;
      s += `<g transform="translate(${f(fx)} ${f(ty)})"><rect x="-7" y="-9" width="14" height="18" rx="3" fill="${C.surf}" stroke="${C.ivory}" stroke-opacity=".85"/><circle r="2.8" fill="${hot ? C.accent : C.ivory}"/></g>`;
      s += `<line x1="${cx}" y1="${cy}" x2="${f(fx)}" y2="${f(ty)}" stroke="${C.ivory}" stroke-opacity=".12"/>`;
    });
    // the source: a defined core, a crisp ring and a cross-hair, with a soft bloom behind it
    s += `<circle cx="${cx}" cy="${cy}" r="30" fill="${C.accent}" opacity=".3" filter="url(#wb)"/>`;
    s += `<circle cx="${cx}" cy="${cy}" r="21" fill="none" stroke="${C.ivory}" stroke-opacity=".85" stroke-width="1.2"/><circle cx="${cx}" cy="${cy}" r="13.5" fill="url(#wsrc)"/><circle cx="${cx}" cy="${cy}" r="13.5" fill="none" stroke="#FFE3D6" stroke-opacity=".6"/>`;
    [[-1, 0], [1, 0], [0, -1], [0, 1]].forEach(([dx, dy]) => (s += `<line x1="${f(cx + dx * 24)}" y1="${f(cy + dy * 24)}" x2="${f(cx + dx * 31)}" y2="${f(cy + dy * 31)}" stroke="${C.ivory}" stroke-opacity=".9" stroke-width="1.2"/>`));
    return svg(s, `0 0 ${w} ${h}`);
  }


  // 8. The workstation's splash: a polar spectrum. Each ring is a band of the audible range (bass inside, treble outside),
  // each bar a slice of time, a playhead sweeping slowly around it. Teal to ember, all vector.
  function polar(w = 486, h = 438) {
    const r = rnd(11), cx = w * 0.5, cy = h * 0.5;
    const rings = [[54, 78, 20], [88, 102, 24], [122, 126, 27], [156, 150, 29]];
    const tone = ["#5BC4B0", "#8FC9B4", "#E8B48C", "#F15A3A"];
    let s = `<defs>
      <radialGradient id="pg" cx="50%" cy="50%" r="50%"><stop offset="0" stop-color="#F15A3A" stop-opacity=".16"/><stop offset=".6" stop-color="#5BC4B0" stop-opacity=".05"/><stop offset="1" stop-color="#11100F" stop-opacity="0"/></radialGradient>
      <linearGradient id="psweep" gradientUnits="userSpaceOnUse" x1="${cx}" y1="${cy}" x2="${f(cx + 192)}" y2="${cy}"><stop offset="0" stop-color="#F15A3A" stop-opacity="0"/><stop offset="1" stop-color="#FF8A66" stop-opacity=".95"/></linearGradient>
      <filter id="pblur" x="-100%" y="-100%" width="300%" height="300%"><feGaussianBlur stdDeviation="9"/></filter>
    </defs>`;
    s += `<circle cx="${cx}" cy="${cy}" r="${f(Math.min(w, h) * 0.52)}" fill="url(#pg)"/>`;
    // sound leaving the source: three soft wavefronts, a few seconds apart
    [0, 1.4, 2.8].forEach((d) => (s += `<circle class="wave" cx="${cx}" cy="${cy}" r="190" fill="none" stroke="#F1E9DC" stroke-width="1" vector-effect="non-scaling-stroke" style="transform-origin:${cx}px ${cy}px;animation-delay:${d}s"/>`));
    // one smooth musical envelope shared by every ring, then per-ring detail on top
    const env = (a, k) => 0.55 + 0.28 * Math.sin(a * 3 + k) + 0.2 * Math.sin(a * 7 + k * 2.1) + 0.12 * Math.sin(a * 13 - k);
    rings.forEach(([rad, n, len], k) => {
      s += `<circle cx="${cx}" cy="${cy}" r="${rad}" fill="none" stroke="#F1E9DC" stroke-opacity="${f(0.1 + k * 0.02)}" stroke-width="1"/>`;
      let d = "";
      for (let i = 0; i < n; i++) {
        const a = (i / n) * Math.PI * 2;
        const amp = Math.max(0.1, Math.min(1, env(a, k) * (0.7 + 0.3 * r()))) * len;
        const x0 = cx + (rad + 3) * Math.cos(a), y0 = cy + (rad + 3) * Math.sin(a);
        const x1 = cx + (rad + 3 + amp) * Math.cos(a), y1 = cy + (rad + 3 + amp) * Math.sin(a);
        d += `M${f(x0)} ${f(y0)}L${f(x1)} ${f(y1)}`;
      }
      s += `<path d="${d}" stroke="${tone[k]}" stroke-width="${k === 3 ? 1.9 : 1.6}" stroke-linecap="round" stroke-opacity="${f(0.95 - k * 0.04)}" fill="none"/>`;
    });
    // the frequency scale, up the top of the disc
    [["20", 54], ["200", 88], ["2k", 122], ["20k", 156]].forEach(([t, rad]) => {
      s += `<line x1="${cx}" y1="${f(cy - rad)}" x2="${cx}" y2="${f(cy - rad - 7)}" stroke="#F1E9DC" stroke-opacity=".5"/>`;
      s += `<text x="${f(cx + 6)}" y="${f(cy - rad - 1.5)}" fill="#A49B8E" font-family="Cascadia Mono, Consolas, monospace" font-size="7" letter-spacing=".08em" stroke="#11100F" stroke-width="3" paint-order="stroke">${t}</text>`;
    });

    // the playhead: a bloom and a line, turning once in fourteen seconds
    s += `<g class="sweep" style="transform-origin:${cx}px ${cy}px;transform:rotate(-52deg)"><line x1="${cx}" y1="${cy}" x2="${f(cx + 192)}" y2="${cy}" stroke="url(#psweep)" stroke-width="1.4"/><circle cx="${f(cx + 192)}" cy="${cy}" r="3" fill="#FF8A66"/></g>`;
    // start-up progress: a ring around the disc that fills as the engine comes up (the splash sets stroke-dasharray)
    s += `<circle cx="${cx}" cy="${cy}" r="205" fill="none" stroke="#F1E9DC" stroke-opacity=".08" stroke-width="2"/>`;
    s += `<circle class="prog" cx="${cx}" cy="${cy}" r="205" fill="none" stroke="#F15A3A" stroke-width="2" stroke-linecap="round" pathLength="100" stroke-dasharray="0 100" transform="rotate(-90 ${cx} ${cy})"/>`;
    // the core
    s += `<circle cx="${cx}" cy="${cy}" r="24" fill="#F15A3A" opacity=".35" filter="url(#pblur)"/><circle cx="${cx}" cy="${cy}" r="30" fill="none" stroke="#F1E9DC" stroke-opacity=".7" stroke-width="1.2"/><circle cx="${cx}" cy="${cy}" r="5" fill="#F1E9DC"/>`;
    return svg(s, `0 0 ${w} ${h}`);
  }

  const SCENES = { polar, wavefront, orbit, ribbons, resonance, console: console_, dissolve, aurora, failure: () => resonance(false) };
  window.VyArt = { scenes: SCENES, colors: C };
})();
