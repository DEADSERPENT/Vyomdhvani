// Browser-preview stand-in for the Rust host. Loaded only when not running inside Tauri, so the
// UI can be developed and inspected with plain `vite`. It simulates transport, meters and
// devices; it does not produce audio.

import { cloneFx } from "../lib/fxDefaults";
import type { StudioStrip } from "../lib/studio";
import { studioMock } from "./studioMock";
import type { Analysis, Band, ChannelTestEvent, Mode, Params, Sofa, Status, Track, Venue } from "./types";

type Cb = (p: unknown) => void;
const listeners = new Map<string, Set<Cb>>();
const emit = (ev: string, p: unknown) => listeners.get(ev)?.forEach((cb) => cb(p));

export async function mockListen(event: string, cb: Cb) {
  if (!listeners.has(event)) listeners.set(event, new Set());
  listeners.get(event)!.add(cb);
  ensureTicker();
  return () => void listeners.get(event)?.delete(cb);
}

const sim = {
  track: null as Track | null,
  state: "paused" as Status["state"],
  pos: 0,
  volume: 0.5,
  muted: false,
  mode: { kind: "bypass" } as Mode,
  output: "stereo",
  params: null as Params | null,
  t: 0,
};

let ticker: number | undefined;
function ensureTicker() {
  if (ticker) return;
  ticker = window.setInterval(() => {
    sim.t += 0.033;
    if (sim.state === "playing" && sim.track) {
      sim.pos += 0.033;
      if (sim.pos >= (sim.track.durationSecs ?? 0)) {
        sim.pos = sim.track.durationSecs ?? 0;
        sim.state = "stopped";
      }
    }
    if (!sim.track) return emit("engine-status", null);
    const n = sim.output === "7.1" ? 8 : sim.output === "5.1" ? 6 : 2;
    const playing = sim.state === "playing";
    const peaksDb = Array.from({ length: n }, (_, i) => {
      if (!playing) return -120;
      const lfe = n >= 6 && i === 3;
      const surround = n >= 6 && i >= 4;
      const base = lfe ? -200 : surround ? -26 : n >= 6 && i === 2 ? -12 : -9;
      const wob = Math.sin(sim.t * (3 + i * 0.7)) * 4 + Math.sin(sim.t * 11 + i) * 2 + Math.random() * 2;
      return Math.min(-0.2, base + wob);
    });
    const compOn = !!sim.params?.fx?.comp?.enabled;
    const compGr = playing && compOn ? Math.max(0, 2 + Math.sin(sim.t * 1.7) * 3 + Math.random() * 0.6) : 0;
    const rmsDb = peaksDb.map((p) => (p <= -100 ? -120 : p - 9 - Math.random()));
    const gr = playing && Math.sin(sim.t * 0.8) > 0.9 ? 1.4 + Math.random() : 0;
    const status: Status = {
      state: sim.state,
      positionSecs: sim.pos,
      durationSecs: sim.track.durationSecs,
      bufferedMs: 490 + Math.random() * 6,
      underruns: 0,
      finished: sim.state === "stopped" && sim.pos > 0,
      deviceLost: false,
      peaksDb,
      inputPeakDb: playing ? Math.min(-0.5, -7 + Math.sin(sim.t * 2.3) * 3) : -120,
      clippedSamples: 0,
      gainReductionDb: gr,
      compressorReductionDb: compGr,
      rmsDb,
      error: null,
      latencyFrames: sim.params?.limiterEnabled === false ? 0 : 72,
      stream: `Speakers (Realtek(R) Audio) | 48000 Hz, ${n} ch, 32-bit float`,
      orbitPhase: sim.mode.kind === "orbit" || sim.mode.kind === "binauralOrbit" ? (sim.t * 2 * Math.PI / (sim.mode.periodSecs || 20)) % (2 * Math.PI) : sim.mode.kind === "space3d" && sim.mode.motion === "rotate" ? (((sim.mode.turnDir === "left" ? -1 : 1) * sim.t * 2 * Math.PI / sim.mode.turnSecs) % (2 * Math.PI) + 2 * Math.PI) % (2 * Math.PI) : null,
    };
    emit("engine-status", status);
  }, 33);
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

function peaking(rate: number, f: number, g: number, q: number) {
  const a = 10 ** (g / 40), w = (2 * Math.PI * f) / rate, c = Math.cos(w), al = Math.sin(w) / (2 * q);
  const a0 = 1 + al / a;
  return [(1 + al * a) / a0, (-2 * c) / a0, (1 - al * a) / a0, (-2 * c) / a0, (1 - al / a) / a0];
}

function shelf(rate: number, f: number, g: number, q: number, high: boolean) {
  const a = 10 ** (g / 40), w = (2 * Math.PI * f) / rate, c = Math.cos(w), s = 2 * Math.sqrt(a) * (Math.sin(w) / (2 * q));
  if (!high) {
    const a0 = a + 1 + (a - 1) * c + s;
    return [(a * (a + 1 - (a - 1) * c + s)) / a0, (2 * a * (a - 1 - (a + 1) * c)) / a0, (a * (a + 1 - (a - 1) * c - s)) / a0,
      (-2 * (a - 1 + (a + 1) * c)) / a0, (a + 1 + (a - 1) * c - s) / a0];
  }
  const a0 = a + 1 - (a - 1) * c + s;
  return [(a * (a + 1 + (a - 1) * c + s)) / a0, (-2 * a * (a - 1 + (a + 1) * c)) / a0, (a * (a + 1 + (a - 1) * c - s)) / a0,
    (2 * (a - 1 - (a + 1) * c)) / a0, (a + 1 - (a - 1) * c - s) / a0];
}

function mockEq(bands: Band[], points: number, rate: number) {
  const cs = bands.filter((b) => b.enabled !== false && Math.abs(b.gainDb) > 1e-6).map((b) =>
    b.kind === "peaking" ? peaking(rate, b.freq, b.gainDb, b.q) : shelf(rate, b.freq, b.gainDb, b.q, b.kind === "highShelf"));
  return Array.from({ length: points }, (_, i) => {
    const f = 20 * 1000 ** (i / (points - 1)), w = (2 * Math.PI * f) / rate;
    let db = 0;
    for (const [b0, b1, b2, a1, a2] of cs) {
      const nr = b0 + b1 * Math.cos(w) + b2 * Math.cos(2 * w), ni = -(b1 * Math.sin(w) + b2 * Math.sin(2 * w));
      const dr = 1 + a1 * Math.cos(w) + a2 * Math.cos(2 * w), di = -(a1 * Math.sin(w) + a2 * Math.sin(2 * w));
      db += 10 * Math.log10((nr * nr + ni * ni) / (dr * dr + di * di));
    }
    return db;
  });
}

const trackFor = (path: string, output: string): Track => ({
  path, name: path.split(/[\\/]/).pop() ?? path, codec: "FLAC", sampleRate: 44100, channels: 2, layout: "stereo",
  bits: 24, durationSecs: 187.4, outputRate: 48000, outputLayout: output,
});

type VenueRow = [name: string, description: string, rt60: number, decay: number, predelay: number, damping: number, early: number, mix: number, eq: number[], width: number, bestOn: string];

// Preview only: the real list, with measured RT60, comes from the engine (list_venues).
const VENUE_ROWS: VenueRow[] = [
  ["Concert Hall", "Long, warm decay with a gentle high-frequency roll-off and a wide stage", 1.9, 2.4, 28, 0.55, 0.6, 0.22, [1.5, 0.5, 0, 0, -0.5, -1, -1.5], 1.15, "Speakers or headphones"],
  ["Opera House", "Shorter decay with clear early reflections that keep voices intelligible", 1.4, 1.8, 22, 0.5, 0.7, 0.18, [0.5, 0, 0, 0.5, 1.5, 0.5, -0.5], 1.1, "Speakers or headphones"],
  ["Theatre", "Controlled room with strong early reflections and clear dialogue", 0.95, 1.2, 15, 0.45, 0.8, 0.15, [-1, -0.5, 0, 1, 2, 0.5, -1], 1.05, "Speakers or headphones"],
  ["Cinema", "Tight, dry room with weighty lows, a wide image and gentle glue compression", 0.5, 0.6, 8, 0.35, 0.4, 0.1, [3, 1, -0.5, 0, 1, 1, 1.5], 1.25, "5.1 or 7.1 speakers; virtual 7.1 on headphones"],
  ["Jazz Club", "Small, warm room with a close, intimate stage", 0.65, 0.85, 10, 0.6, 0.9, 0.16, [2, 1, 0.5, 0, -0.5, -1.5, -2], 0.9, "Speakers or headphones"],
  ["Cathedral", "Very long, dark decay with a distant source", 5.2, 6.4, 45, 0.7, 0.3, 0.3, [1, 0, -1, -1, -1, -2, -3], 1.3, "Speakers or headphones"],
  ["Stadium", "Big open space with a slap echo, punchy lows and bright top", 2.8, 3.5, 35, 0.45, 0.5, 0.2, [4, 0, -1, 0, 1.5, 2, 2], 1.4, "Speakers"],
  ["Studio Dry", "Almost no room: a tight booth for checking the source itself", 0.3, 0.35, 2, 0.5, 0.3, 0.08, [0, 0, 0, 0, 0, 0, 0], 1, "Speakers or headphones"],
  ["Headphone Natural", "Light room plus crossfeed, so headphones sound less hard-panned", 0.85, 1.1, 12, 0.5, 0.6, 0.12, [0, 0, 0, 0, 0, 0, 0], 1, "Headphones only"],
];

const MOCK_VENUES: Venue[] = VENUE_ROWS.map(([name, description, rt60, decay, predelay, damping, early, mix, eq, width, bestOn]) => {
  const fx = cloneFx();
  fx.reverb = { enabled: true, decaySecs: decay, damping, predelayMs: predelay, early, mix };
  if (width !== 1) fx.width = { ...fx.width, enabled: true, width };
  if (name === "Cinema") fx.comp = { enabled: true, thresholdDb: -6, ratio: 1.5, attackMs: 30, releaseMs: 300, kneeDb: 10, makeupDb: 0.5 };
  if (name === "Stadium") {
    fx.comp = { enabled: true, thresholdDb: -6, ratio: 2, attackMs: 20, releaseMs: 200, kneeDb: 8, makeupDb: 1 };
    fx.delay = { ...fx.delay, enabled: true, timeMs: 220, feedback: 0.25, mix: 0.12 };
  }
  if (name === "Headphone Natural") fx.crossfeed = { enabled: true, levelDb: -6, cutoffHz: 700 };
  return { name, description, measuredRt60Secs: rt60, eq, fx, gainDb: name === "Headphone Natural" ? 2 : 0, bestOn };
});

const outputFor = (m: Mode) => (m.kind === "upmix" ? m.layout : m.kind === "objects" ? (m.target === "headphones" ? "stereo" : m.target) : "stereo");

let mockSofa: Sofa | null = null;
let mockAutosaves = 0;
const mockBackups: { project: string; name: string; version: number; created: number; bytes: number; path: string }[] = [];
const mockBackupText = new Map<string, string>();
const mockTemplates = new Map<string, Record<string, unknown>>();
const mockProjects = new Map<string, { studio: unknown; session: string; page: string }>();
let mockLayoutFile = "";

function mockArrayChannels(layoutJson: string): number {
  try {
    const l = JSON.parse(layoutJson) as { layout: { speakers: { output: number }[] } };
    return l.layout.speakers.reduce((n, s) => Math.max(n, s.output + 1), 0);
  } catch {
    return 2;
  }
}

function mockSofaFor(path: string): Sofa {
  const positions: [number, number][] = [];
  for (let el = -40; el <= 90; el += 10) {
    const n = Math.max(1, Math.round((360 * Math.cos((el * Math.PI) / 180)) / 10));
    for (let i = 0; i < n; i++) positions.push([-180 + (360 * i) / n, el]);
  }
  return {
    path, convention: "SimpleFreeFieldHRIR", title: "Demo head (simulated)", database: "Demo", organization: "Deadserpent Studios",
    license: "Simulated data for the browser preview", dateCreated: "", sampleRateHz: 48000, measurements: positions.length, samples: 256,
    durationMs: 5.33, radiusMinM: 1.4, radiusMaxM: 1.4, elevationMinDeg: -40, elevationMaxDeg: 90, maxGapDeg: 50,
    warnings: ["measurements leave a hole of about 50 degrees (elevation -40 to 90); directions in it would be interpolated from distant neighbours"],
    positions,
  };
}

let mockResume = { running: false, elapsedSecs: 0, resumes: 0, recoveries: 0, slowestMs: 0, events: [] as string[], error: null as string | null };

const MOCK_DEVICE_IDS = [
  "{0.0.0.00000000}.{9bc1f192-0581-405e-bee9-fd96d5074660}",
  "{0.0.0.00000000}.{b28e53de-8fd1-43fe-80f4-140f657c08c0}",
];

export async function mockInvoke(cmd: string, a: Record<string, unknown> = {}): Promise<unknown> {
  await sleep(30);
  if (cmd.startsWith("studio_") || cmd.startsWith("record_") || cmd.startsWith("monitor_") || cmd === "audition") {
    const r = studioMock(cmd, a);
    // the studio's timeline is what the engine plays once it is prepared
    if (cmd === "studio_prepare") { sim.track = r as Track; sim.pos = 0; sim.state = "paused"; }
    return r;
  }
  switch (cmd) {
    case "list_devices":
      return [
        { id: "{0.0.0.00000000}.{9bc1f192-0581-405e-bee9-fd96d5074660}", name: "Speakers (Realtek(R) Audio)", isDefault: true },
        { id: "{0.0.0.00000000}.{b28e53de-8fd1-43fe-80f4-140f657c08c0}", name: "AI Noise-cancelling Output (ASUS Utility)", isDefault: false },
      ];
    case "probe_device":
      return {
        name: "Speakers (Realtek(R) Audio)", id: "{0.0.0.00000000}.{9bc1f192-0581-405e-bee9-fd96d5074660}",
        mix: "48000 Hz, 2 ch, 32-bit float, mask 0x3 (stereo)", mixRate: 48000, mixChannels: 2,
        devicePeriodDefaultMs: 10, devicePeriodMinMs: 3,
        enginePeriod: { defaultFrames: 480, minFrames: 480, maxFrames: 480, stepFrames: 480 },
        formats: ["stereo", "5.1", "7.1", "7.1 (wide)"].flatMap((layout) =>
          ["Float32", "Pcm32", "Pcm24", "Pcm16"].map((sampleType) => ({
            layout, sampleType, sampleRate: 48000,
            support: layout === "stereo" ? "yes" : "closest",
            closest: layout === "stereo" ? null : "48000 Hz, 2 ch, 32-bit float, mask 0x3 (stereo)",
            exclusive: layout === "stereo" && (sampleType === "Pcm24" || sampleType === "Pcm16"),
          }))),
        rates: [44100, 48000, 88200, 96000, 176400, 192000].map((rate) => ({ rate, shared: rate === 48000, exclusiveBits: rate <= 48000 ? 24 : rate <= 96000 ? 16 : null })),
      };
    case "hw_measure": {
      const path = { outputDevice: "Speakers (Realtek(R) Audio)", outputFormat: "48000 Hz, 2 ch, 32-bit float, mask 0x3 (stereo)", bufferFrames: 1056, periodMs: 10, exclusive: !!a.exclusive, captureKind: "loopback", captureFormat: "48000 Hz, 2 ch, 32-bit float" };
      switch (a.kind) {
        case "latency": return { kind: "latency", path, impulses: 6, minMs: 76.1, medianMs: 76.3, maxMs: 76.5, clockLatencyMs: 40.8, discontinuities: 0 };
        case "polarity": return { kind: "polarity", path, pass: true, rows: ["FL", "FR"].map((o) => ({ output: o, heardOn: o, polarity: "normal", level: 0.99, ok: true })) };
        case "sweep": return {
          kind: "sweep", path, channel: "FL", sampleRate: 48000, irPeak: 0.85, irPeakOffset: 32, usableLoHz: 62.5, usableHiHz: 16000,
          bands: [31.25, 62.5, 125, 250, 500, 1000, 2000, 4000, 8000, 16000].map((f, i) => ({ centreHz: f, db: [-3, -2.7, -1.5, 0.6, 0.5, 0, -2.9, -0.2, 0, -2][i] })),
          ir: Array.from({ length: 1024 }, (_, i) => (i < 40 ? Math.exp(-Math.abs(i - 32) / 3) * Math.cos((i - 32) * 0.7) : 0)),
        };
        case "program": return { kind: "program", path, file: "demo.flac", seconds: 6, latencyMs: 76.1, discontinuities: 0, pass: true, rows: [{ channel: "FL", correlation: 0.9991, polarity: "normal", levelDb: 0.1, verdict: "intact", ok: true }, { channel: "FR", correlation: 0.9989, polarity: "normal", levelDb: 0.0, verdict: "intact", ok: true }] };
        default: return { kind: "exclusive", device: path.outputDevice, format: "48000 Hz, 2 ch, 24-bit int, mask 0x3 (stereo)", endpointKind: "Pcm24", bufferFrames: 480, periodMs: 10, playedFrames: 72243, writtenFrames: 72960, clockLatencyMs: 14.9, renderedFrames: 72480, expectedFrames: 72000, underruns: 0, pass: true };
      }
    }
    case "hw_resume_start": mockResume = { running: true, elapsedSecs: 0, resumes: 0, recoveries: 0, slowestMs: 0, events: ["watching 'Speakers (Realtek(R) Audio)'"], error: null }; return mockResume;
    case "hw_resume_status": return mockResume;
    case "hw_resume_stop": mockResume = { ...mockResume, running: false }; return mockResume;
    case "set_device": {
      // Mirrors the host: an endpoint that is not an active render device is refused.
      const id = a.selector as string | null;
      if (id !== null && id !== undefined && !MOCK_DEVICE_IDS.includes(id)) throw new Error(`no active render device matches '${id}'`);
      return null;
    }
    case "list_venues":
      return MOCK_VENUES;
    case "set_low_latency":
      return null;
    case "set_auto_switch":
      return null;
    case "list_strip_presets":
      return [...mockStrips].map(([name, strip]) => ({ name, strip })).sort((x, y) => x.name.localeCompare(y.name));
    case "save_strip_preset": {
      const name = String(a.name).trim();
      if (!name || /[\\/:*?"<>|]/.test(name)) throw new Error("preset name may only contain letters, digits, spaces and _ - . ( )");
      if (mockStrips.has(name) && !a.overwrite) throw new Error(`a preset named '${name}' already exists`);
      const strip = JSON.parse(JSON.stringify(a.strip)) as StudioStrip;
      strip.gate.key = null; strip.comp.key = null;
      mockStrips.set(name, strip);
      return null;
    }
    case "delete_strip_preset": mockStrips.delete(String(a.name)); return null;
    case "list_presets":
      return [...mockPresets.values()].map((p) => ({ name: p.name, modeKind: p.mode.kind })).sort((x, y) => x.name.localeCompare(y.name));
    case "save_preset": {
      const name = String(a.name).trim();
      if (!name || /[\\/:*?"<>|]/.test(name)) throw new Error("preset name may only contain letters, digits, spaces and _ - . ( )");
      if (mockPresets.has(name) && !a.overwrite) throw new Error(`a preset named '${name}' already exists`);
      mockPresets.set(name, { version: 1, name, mode: a.mode as Mode, params: a.params as Params });
      return null;
    }
    case "load_preset": {
      const p = mockPresets.get(String(a.name));
      if (!p) throw new Error("could not read preset: not found");
      return p;
    }
    case "delete_preset": mockPresets.delete(String(a.name)); return null;
    case "take_launch_file":
      return null;
    case "scope": {
      // Demonstration only: a stereo signal with a little width, drifting.
      const t = performance.now() / 1000;
      const n = 1024;
      const left: number[] = [], right: number[] = [];
      for (let i = 0; i < n; i++) {
        const x = (i / 48000) * 2 * Math.PI;
        const a = Math.sin(x * 220) * 0.5 + Math.sin(x * 331 + t) * 0.25 + Math.sin(x * 87) * 0.15;
        const b = Math.sin(x * 220 + 0.35 + 0.2 * Math.sin(t)) * 0.5 + Math.sin(x * 331 - t) * 0.25 + Math.sin(x * 87 + 0.1) * 0.15;
        left.push(a); right.push(b);
      }
      return { left, right, correlation: 0.78 + 0.1 * Math.sin(t / 2), balanceDb: 0.3 * Math.sin(t / 3) };
    }
    case "library_scan": {
      const folder = String(a.folder);
      const mk = (name: string, codec: string, rate: number, ch: number, bits: number | null, secs: number, mb: number) => ({ path: `${folder}\\${name}`, name, codec, sampleRate: rate, channels: ch, bits, durationSecs: secs, sizeBytes: Math.round(mb * 1048576) });
      return { items: [mk("Pink Study.wav", "WAV", 48000, 2, 24, 187.4, 51.5), mk("Second Take.flac", "FLAC", 44100, 2, 24, 203.1, 29.8), mk("Third Take.flac", "FLAC", 96000, 2, 24, 150.2, 61.2), mk("Room tone 5.1.wav", "WAV", 48000, 6, 24, 60, 49.4), mk("Interview.mp3", "MP3", 44100, 2, null, 612.5, 9.4)], truncated: false, skipped: 1 };
    }
    case "library_inspect": {
      return (a.paths as string[]).map((p) => ({ path: p, name: p.split(/[\\/]/).pop() ?? p, codec: "WAV", sampleRate: 48000, channels: 2, bits: 24, durationSecs: 120, sizeBytes: 20_000_000 }));
    }
    case "diagnostics_report": {
      return {
        appVersion: "0.1.0", os: "Microsoft Windows [Version 10.0.26300.1] (browser preview)", arch: "x86_64", cpuThreads: 16,
        devices: ["Speakers (Realtek(R) Audio)", "AI Noise-cancelling Output (ASUS Utility)"],
        engine: { state: "playing", underruns: 0, bufferedMs: 490, latencyFrames: 215, stream: "Speakers | 48000 Hz, 8 ch, 32-bit float", error: null },
        logLines: ["2026-12-15 09:00:01Z Vyomdhvani 0.1.0 starting (Deadserpent Studios)", "2026-12-15 09:00:02Z opened <path>", "2026-12-15 09:00:02Z output: 48000 Hz, 8 ch"],
      };
    }
    case "open_log_folder": return null;
    case "graph_status": {
      const t = Date.now() / 1000, lvl = (k: number) => -14 - 6 * Math.abs(Math.sin(t * 0.9 + k));
      const st = (name: string, i: number, o: number, l: number, k: number) => ({ name, inChannels: i, outChannels: o, latencyFrames: l, peakDb: lvl(k) });
      return { stages: [st("Input", 0, 2, 0, 0), st("Meters and widening", 2, 2, 0, 0.2), st("Equaliser", 2, 2, 0, 0.4), st("Effects rack", 2, 2, 0, 0.6), st("Spatial mode", 2, 2, 0, 0.8), st("Output stage", 2, 2, 72, 1.0), st("Output", 2, 0, 0, 1.0)], latencyFrames: 72, latencyMs: 1.5, sampleRate: 48000 };
    }
    case "engine_health": {
      return {
        blocks: 48210, blockMeanUs: 168.4, blockP50Us: 131.1, blockP99Us: 524.3, blockMaxUs: 1210.7, deadlineMisses: 0, underruns: 0, underrunFrames: 0, graphSwaps: 3, swapsRejected: 0, retireBacklog: 0, eventsDropped: 0, deviceEvents: 1,
        threads: [
          { name: "wasapi-render", role: "Renders audio. Never allocates, locks, waits or touches files.", realTime: true },
          { name: "decoder", role: "Reads, decodes and resamples the file into a lock-free ring.", realTime: false },
          { name: "controller", role: "Builds chains and parameters, hands them over, frees what the render thread retires.", realTime: false },
          { name: "diagnostics", role: "Collects the counters above. Reports never wait for it.", realTime: false },
          { name: "status-poller", role: "Reads meters and position about 30 times a second for the interface.", realTime: false },
          { name: "wasapi-notify", role: "Listens for device changes.", realTime: false },
          { name: "interface", role: "The window. Receives numbers, never audio.", realTime: false },
        ],
      };
    }
    case "third_party_notice": return `Browser preview: the notice "${String(a.name)}" is read from the licenses folder installed with the application.`;
    case "spectrum": {
      // Demonstration only: a drifting pink-ish spectrum, with the EQ response added to the output.
      const t = performance.now() / 1000;
      const n = 128;
      const freqs = Array.from({ length: n }, (_, i) => 20 * 1000 ** (i / (n - 1)));
      const eq = mockEq((sim.params?.eq ?? []) as Band[], n, 48000);
      const pre = freqs.map((f, i) => -22 - 4.2 * Math.log2(f / 100) - (f > 8000 ? (f - 8000) / 900 : 0) + 3 * Math.sin(t * 1.3 + i * 0.37) + 2 * Math.sin(t * 2.9 + i * 0.11));
      return { sampleRate: 48000, freqs, pre, post: pre.map((v, i) => v + eq[i]) };
    }
    case "eq_auto_gain": {
      const b = a.bands as Band[];
      return -(b.reduce((m, x) => m + (x.enabled === false ? 0 : Math.abs(x.gainDb)), 0) * 0.12) * Math.sign(b.reduce((m, x) => m + (x.enabled === false ? 0 : x.gainDb), 0));
    }
    case "ab_match": {
      // Demonstration figure: louder when bands are boosted or gain is raised. The real engine measures BS.1770 loudness.
      const p = a.params as { gainDb: number; eq: { gainDb: number }[] };
      const boost = p.gainDb + p.eq.reduce((m, b) => m + Math.max(0, b.gainDb), 0) * 0.35;
      return { processedLufs: -14 + boost, rawLufs: -14, matchDb: boost, measuredSecs: 45 };
    }
    case "project_save": {
      const doc = JSON.parse(String(a.text)) as { format?: string };
      if (doc.format !== "vyomdhvani-session") throw new Error("this is not a Vyomdhvani session file");
      const studio = studioMock("project_save", a);
      mockProjects.set(String(a.path), { studio: studioMock("project_keep", {}), session: String(a.text), page: String(a.page) });
      return studio;
    }
    case "project_open": {
      const p = mockProjects.get(String(a.path));
      if (!p) throw new Error("cannot read the session file: not found");
      return { studio: studioMock("project_open", { path: a.path, kept: p.studio }), session: JSON.parse(p.session), missing: [], page: p.page };
    }
    case "project_changed": return null;
    // Autosave and recovery. In the browser preview, work to recover can be staged in localStorage under
    // "vyomdhvani.mock.recovery" (a JSON RecoveryInfo) to exercise the restore prompt.
    case "recovery_pending": {
      try { return JSON.parse(localStorage.getItem("vyomdhvani.mock.recovery") ?? "null"); } catch { return null; }
    }
    case "recovery_resolve": {
      localStorage.removeItem("vyomdhvani.mock.recovery");
      return null;
    }
    case "autosave_write": {
      const doc = JSON.parse(String(a.text)) as { format?: string };
      if (doc.format !== "vyomdhvani-session") throw new Error("this is not a Vyomdhvani session file");
      mockAutosaves += 1;
      return null;
    }
    // Media: in the browser preview a file counts as missing when its name contains "missing", and a search finds it in any folder.
    case "queue_missing": return (a.paths as string[]).filter((p) => /missing/i.test(p));
    case "media_relink_search": {
      const folder = String((a.folders as string[])[0] ?? "");
      return (a.queue as string[]).flatMap((p, index) => (/missing/i.test(p) ? [{ index, from: p, to: `${folder}\\${p.split(/[\\/]/).pop()!.replace(/missing/i, "found")}` }] : []));
    }
    case "session_consolidate": {
      const doc = JSON.parse(String(a.text)) as { queue: string[] };
      const dest = String(a.dest);
      const missing = doc.queue.filter((p) => /missing/i.test(p));
      const kept = doc.queue.filter((p) => !/missing/i.test(p));
      const session = { ...doc, queue: doc.queue.map((p) => (/missing/i.test(p) ? p : `${dest}\\Media\\${p.split(/[\\/]/).pop()}`)) };
      return { sessionPath: `${dest}\\${String(a.name)}.vyom`, session, copied: kept.length, alreadyThere: 0, bytes: kept.length * 4_000_000, missing };
    }
    // Backups and templates, kept in memory for the browser preview.
    case "backup_list": return [...mockBackups].reverse();
    case "backup_now": {
      const doc = JSON.parse(String(a.text)) as { name?: string; format?: string };
      if (doc.format !== "vyomdhvani-session") throw new Error("this is not a Vyomdhvani session file");
      // where playback happens to be is not a change worth a version
      const sameWork = (x: string, y: string) => JSON.stringify({ ...JSON.parse(x), positionSecs: 0 }) === JSON.stringify({ ...JSON.parse(y), positionSecs: 0 });
      if (mockBackups.length && sameWork(mockBackupText.get(mockBackups[mockBackups.length - 1].path) ?? "{}", String(a.text))) return null;
      const item = { project: "workspace", name: doc.name ?? "", version: mockBackups.length + 1, created: Math.floor(Date.now() / 1000), bytes: String(a.text).length, path: `backup-${mockBackups.length + 1}` };
      mockBackups.push(item);
      mockBackupText.set(item.path, String(a.text));
      return item;
    }
    case "backup_restore": {
      const text = mockBackupText.get(String(a.path));
      if (!text) throw new Error("that backup is not there");
      return { studio: studioMock("studio_new", {}), session: JSON.parse(text), missing: [], page: null };
    }
    case "backup_delete": {
      const i = mockBackups.findIndex((b) => b.path === a.path);
      if (i < 0) throw new Error("that backup is not there");
      mockBackups.splice(i, 1);
      return null;
    }
    case "template_list": return [...mockTemplates.keys()].sort().map((name) => ({ name, modified: Math.floor(Date.now() / 1000), tracks: 0 }));
    case "template_save": {
      const name = String(a.name);
      if (!/^[\p{L}\p{N} ._-]{1,64}$/u.test(name) || name !== name.trim() || name.startsWith(".")) throw new Error("a template name can use letters, digits, spaces, '.', '_' and '-', up to 64 characters");
      if (mockTemplates.has(name) && !a.overwrite) throw new Error(`a template called ${name} already exists`);
      const doc = JSON.parse(String(a.text));
      mockTemplates.set(name, { ...doc, name, queue: [], queueIndex: -1, positionSecs: 0 });
      return { name, modified: Math.floor(Date.now() / 1000), tracks: 0 };
    }
    case "template_new_project": {
      const t = mockTemplates.get(String(a.name));
      if (!t) throw new Error("that template is not there");
      return { session: { ...t, name: String(a.name) }, missing: [] };
    }
    case "template_delete": {
      if (!mockTemplates.delete(String(a.name))) throw new Error("cannot delete the template: not found");
      return null;
    }
    case "import_stems": {
      const paths = a.paths as string[];
      if (paths.length === 0) throw new Error("choose 1 to 64 stem files");
      const first = paths[0].replace(/[\\/][^\\/]*$/, "");
      const n = paths.length === 1 && /\.json$/i.test(paths[0]) ? 6 : paths.length;
      if (![1, 2, 6, 8].includes(n)) throw new Error(`${n} stems have no standard layout; the engine opens 1 (mono), 2 (stereo), 6 (5.1) or 8 (7.1) channels`);
      return { path: `${first}\\Imported_assembled_${n}ch.wav`, channels: n, sampleRate: 48000, frames: 9_000_000, names: ["FL", "FR", "FC", "LFE", "BL", "BR", "SL", "SR"].slice(0, n) };
    }
    case "export_stems": {
      const base = String(a.input).split(/[\\/]/).pop()!.replace(/\.[^.]+$/, "");
      const names = a.layout ? ["FL", "FR", "FC", "LFE", "BL", "BR"] : (a.mode as { kind: string }).kind === "upmix" ? ["FL", "FR", "FC", "LFE", "BL", "BR"] : ["L", "R"];
      return {
        directory: `${String(a.outputDir)}\\${base}_stems`, manifest: `${String(a.outputDir)}\\${base}_stems\\stems.json`, sampleRate: 48000, frames: 9_000_000, bits: 32,
        stems: names.map((name, i) => ({ index: i + 1, file: `${base}_${String(i + 1).padStart(2, "0")}_${name}.wav`, name, azimuthDeg: null, elevationDeg: null, distanceM: null, role: null, peakDbfs: -6 - i })),
      };
    }
    case "layout_save": mockLayoutFile = String(a.text); return null;
    case "layout_load": {
      if (!mockLayoutFile) throw new Error("cannot read the layout file: not found");
      return mockLayoutFile;
    }
    case "hrtf_library":
      return [
        { id: "mit-kemar", name: "MIT KEMAR (normal pinna)", description: "Dummy-head measurement, 710 directions, 44.1 kHz", licence: "MIT Media Lab; no usage restrictions" },
        { id: "cipic-003", name: "CIPIC subject 003", description: "Human subject, 1250 directions, 44.1 kHz", licence: "CIPIC, UC Regents; copyright notice kept" },
      ];
    case "hrtf_select_builtin": {
      const id = String(a.id);
      mockSofa = { ...mockSofaFor("builtin:" + id), path: "builtin:" + id, title: id === "mit-kemar" ? "MIT KEMAR (normal pinna)" : "CIPIC subject 003", database: id === "mit-kemar" ? "MIT / KEMAR" : "CIPIC / subject_003" };
      return mockSofa;
    }
    case "hrtf_current": return mockSofa;
    case "hrtf_inspect": return mockSofaFor(String(a.path));
    case "hrtf_select_sofa": mockSofa = mockSofaFor(String(a.path)); return mockSofa;
    case "hrtf_use_default": mockSofa = null; return null;
    case "hrtf_status":
      return { available: true, version: "4.8.1", path: "C:\\Demo\\phonon.dll", error: null };
    case "load_track": {
      sim.track = trackFor(String(a.path), sim.output);
      sim.pos = 0;
      sim.state = "paused";
      return sim.track;
    }
    case "unload_track": sim.track = null; sim.pos = 0; sim.state = "paused"; return null;
    case "leave_app": return null;
    case "play": sim.state = "playing"; if (sim.pos >= (sim.track?.durationSecs ?? 0)) sim.pos = 0; return null;
    case "pause": sim.state = "paused"; return null;
    case "stop": sim.state = "paused"; sim.pos = 0; return null;
    case "seek": sim.pos = Number(a.secs); return null;
    case "get_system_volume": return { volume: sim.volume, muted: sim.muted };
    case "set_system_volume": sim.volume = Number(a.volume); emit("system-volume", { volume: sim.volume, muted: sim.muted }); return null;
    case "set_system_mute": sim.muted = Boolean(a.muted); emit("system-volume", { volume: sim.volume, muted: sim.muted }); return null;
    case "set_mode": {
      sim.mode = a.mode as Mode;
      sim.output = outputFor(sim.mode);
      if (sim.track) sim.track = { ...sim.track, outputLayout: sim.output };
      return sim.track;
    }
    case "set_output":
      sim.output = String(a.layout);
      if (sim.track) sim.track = { ...sim.track, outputLayout: sim.output };
      return sim.track;
    case "set_params": sim.params = a.params as Params; return null;
    case "set_monitor": case "set_speakers": case "set_test_speakers": return null;
    case "ab_modes": return { matchDb: -1.5 };
    case "eq_response": return mockEq(a.bands as Band[], Number(a.points), Number(a.sampleRate));
    case "waveform": {
      const bins = Number(a.bins);
      return Array.from({ length: bins }, (_, i) => {
        const x = i / bins;
        const env = (0.25 + 0.55 * Math.abs(Math.sin(x * 9)) * (0.6 + 0.4 * Math.sin(x * 41))) * Math.min(1, x * 30, (1 - x) * 12);
        const j = 0.82 + 0.18 * Math.sin(i * 1.7);
        return [-env * j, env * (1.05 - 0.2 * j)];
      }).flat();
    }
    case "analyze_file": {
      const names = sim.track?.channels === 6 ? ["FL", "FR", "FC", "LFE", "BL", "BR"] : ["FL", "FR"];
      const out: Analysis = {
        frames: 8_851_200, durationSecs: 187.4, nonFinite: 0, lrCorrelation: 0.812,
        channels: names.map((name, i) => ({ name, rmsDb: -18.2 - i * 0.4, peakDb: -2.1 - i * 0.2, truePeakDb: -1.6 - i * 0.2, dc: 0.00012 })),
        loudness: { integratedLufs: -13.8, rangeLu: 5.2, momentaryMaxLufs: -9.6, shortTermMaxLufs: -11.4, truePeakDbtp: -1.6 },
        checks: { crestFactorDb: names.map((_, i) => 9.8 - i * 0.3), dcOffset: names.map(() => 0.00012), silence: [{ startSecs: 0, endSecs: 0.6 }, { startSecs: 186.2, endSecs: 187.4 }], leadingSilenceSecs: 0.6, trailingSilenceSecs: 1.2, balanceDb: 0.4, clippedSamples: 0 },
        loudnessSeries: Array.from({ length: 450 }, (_, i) => -16 + 5 * Math.sin(i / 23) + 2.5 * Math.sin(i / 7) - (i < 6 || i > 440 ? 30 : 0)).map((v) => Math.max(-70, v)),
      };
      return out;
    }
    case "export_batch": {
      const inputs = a.inputs as string[];
      const five = (a.mode as Mode).kind === "upmix";
      const format = String(a.format);
      mockExportCancel = false;
      void (async () => {
        const results: unknown[] = [];
        for (let i = 0; i < inputs.length; i++) {
          for (let p = 0; p <= 10; p++) {
            if (mockExportCancel) {
              emit("export-progress", { state: "cancelled", jobIndex: i, jobCount: inputs.length, file: "", fraction: i / inputs.length, results });
              return;
            }
            emit("export-progress", { state: "running", jobIndex: i, jobCount: inputs.length, file: inputs[i].split(/[\\/]/).pop(), fraction: (i + p / 10) / inputs.length, results });
            await sleep(120);
          }
          const bad = inputs[i].includes("Third");
          results.push(bad
            ? { input: inputs[i], output: "", ok: false, error: "unsupported or unrecognised file: demo failure", channels: 0, sampleRate: 0, bits: 0, isFloat: false, channelMask: 0, frames: 0, durationSecs: 0, truePeakDb: -120, samplePeakDb: -120, integratedLufs: null, loudnessRangeLu: null , limited: true}
            : { input: inputs[i], output: String(a.outputFile ?? a.outputDir + "\\" + inputs[i].split(/[\\/]/).pop()), ok: true, error: null, channels: a.layout ? mockArrayChannels(String(a.layout)) : five ? 6 : 2,
                sampleRate: (a.rate as number | null) ?? 44100, bits: format.endsWith("16") ? 16 : format.endsWith("24") ? 24 : 32, isFloat: format === "float32",
                channelMask: a.layout ? 0 : five ? 0x3f : 0x3, frames: 8_262_840, durationSecs: 187.4, truePeakDb: -1.04 - i * 0.3, samplePeakDb: -1.3 - i * 0.3, integratedLufs: a.layout ? null : -13.6 - i * 0.4, loudnessRangeLu: a.layout ? null : 5.1 , limited: true});
        }
        emit("export-progress", { state: "done", jobIndex: inputs.length - 1, jobCount: inputs.length, file: "", fraction: 1, results });
      })();
      return null;
    }
    case "cancel_export": mockExportCancel = true; return null;
    case "start_channel_test": {
      const names = a.layout === "7.1" ? ["FL", "FR", "FC", "LFE", "BL", "BR", "SL", "SR"] : a.layout === "5.1" ? ["FL", "FR", "FC", "LFE", "BL", "BR"] : ["FL", "FR"];
      const only = typeof a.channel === "number" ? a.channel : null;
      let i = only ?? 0;
      const step = () => {
        if ((only !== null ? i !== only : i >= names.length) || mockStop) {
          emit("channel-test", { running: false, channelIndex: null, channelName: null, error: null } satisfies ChannelTestEvent);
          return;
        }
        emit("channel-test", { running: true, channelIndex: i, channelName: names[i], error: null } satisfies ChannelTestEvent);
        i = only !== null ? -1 : i + 1;
        setTimeout(step, only !== null ? 600 : 1200);
      };
      mockStop = false;
      step();
      return null;
    }
    case "stop_channel_test": mockStop = true; return null;
    default:
      throw new Error(`mock: unknown command ${cmd}`);
  }
}
let mockStop = false;
const mockPresets = new Map<string, { version: number; name: string; mode: Mode; params: Params }>();
const mockStrips = new Map<string, StudioStrip>();
let mockExportCancel = false;
