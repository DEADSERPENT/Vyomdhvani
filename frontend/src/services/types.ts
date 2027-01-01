import type { ObjectPos, ObjectsTarget } from "../lib/objects";
// Mirrors app/src-tauri/src/dto.rs (camelCase JSON). Keep the two in step.

export type PlayState = "stopped" | "paused" | "playing";
export type LayoutName = "stereo" | "5.1" | "7.1" | "7.1.4";

export interface Status {
  state: PlayState;
  positionSecs: number;
  durationSecs: number | null;
  bufferedMs: number;
  underruns: number;
  finished: boolean;
  deviceLost: boolean;
  peaksDb: number[];
  /** Source peak before any processing, dBFS. */
  inputPeakDb: number;
  /** Output samples at or beyond full scale since the track was loaded. */
  clippedSamples: number;
  gainReductionDb: number;
  /** Compressor gain reduction in dB (positive), maximum since the last status. */
  compressorReductionDb: number;
  /** Output RMS per channel in dBFS. */
  rmsDb: number[];
  error: string | null;
  latencyFrames: number;
  stream: string | null;
  /** Real orbit phase in radians (0 = front, clockwise) from the active processor, if any. */
  orbitPhase: number | null;
}

export interface Track {
  path: string;
  name: string;
  codec: string;
  sampleRate: number;
  channels: number;
  layout: string | null;
  bits: number | null;
  durationSecs: number | null;
  outputRate: number;
  outputLayout: string;
}

export type Mode =
  | { kind: "bypass" }
  | { kind: "orbit"; periodSecs: number; mix: number; depth: number }
  | UpmixMode
  | { kind: "binauralOrbit"; periodSecs: number; mix: number; elevationDeg: number }
  | VirtualMode
  | SpaceMode
  /** Every channel of the file is a source with its own position (see lib/objects.ts). */
  | { kind: "objects"; target: ObjectsTarget; listenerYaw: number; objects: ObjectPos[] };

export type ModeKind = Mode["kind"];

export type UpmixProfile = "clean" | "ambient" | "custom";

interface UpmixControls {
  centreLevel: number;
  surroundLevel: number;
  decorrelation: number;
  layout: SurroundLayout;
  /** Delay of the surrounds, ms. */
  rearDelayMs: number;
  /** High cut on the surrounds, Hz. */
  rearHighCutHz: number;
  /** 1 leaves FL and FR as they are. */
  frontWidth: number;
  /** What the surrounds are taken from: the ambience of any stereo recording, or surround encoded into two channels (Lt/Rt). */
  decode?: "ambience" | "matrix";
  /** Which preset the knobs are on; the engine does not read it. */
  profile: UpmixProfile;
}

export type UpmixMode = { kind: "upmix"; lfe: boolean } & UpmixControls;
/** The upmix heard on headphones: each speaker feed goes through the HRTF. */
export type VirtualMode = { kind: "virtualSurround" } & UpmixControls;

export type Scene = "stage" | "wide" | "surround" | "dome";
export type RoomName = "dry" | "studio" | "hall";
export type Movement = "still" | "drift" | "rotate";
export type SpaceTarget = "headphones" | "5.1" | "7.1" | "7.1.4";

/** 3D: the song split into parts and placed around the listener (crates/audio-graph/src/space.rs). */
export interface SpaceMode {
  kind: "space3d";
  scene: Scene;
  width: number;
  height: number;
  distance: number;
  focus: number;
  around: number;
  above: number;
  room: RoomName;
  motion: Movement;
  turnSecs: number;
  turnDir: "right" | "left";
  target: SpaceTarget;
  listenerYaw: number;
}

/** Listening checks. They change what is heard, never what is exported. */
export interface MonitorState {
  check: "off" | "mono" | "left" | "right" | "swap";
  /** Bit n = output channel n. */
  solo: number;
  mute: number;
}

/** One speaker as the engine hears of it: trim in dB (never up), delay in ms, polarity turned over. */
export interface SpeakerSetting { trimDb: number; delayMs: number; invert: boolean }

export type ModKindName = "chorus" | "flanger" | "phaser";

/** Effects rack. Mirrors FxSettings in crates/audio-dsp/src/fx.rs. */
export interface Fx {
  /** Processing order: 0 filters, 1 compressor, 2 saturation, 3 width, 4 crossfeed, 5 modulation, 6 delay, 7 reverb. */
  order: number[];
  filters: { hpEnabled: boolean; hpHz: number; lpEnabled: boolean; lpHz: number };
  comp: { enabled: boolean; thresholdDb: number; ratio: number; attackMs: number; releaseMs: number; kneeDb: number; makeupDb: number };
  sat: { enabled: boolean; driveDb: number; mix: number };
  width: { enabled: boolean; width: number; midDb: number; sideDb: number };
  crossfeed: { enabled: boolean; levelDb: number; cutoffHz: number };
  modulation: { enabled: boolean; kind: ModKindName; rateHz: number; depth: number; feedback: number; mix: number };
  delay: { enabled: boolean; timeMs: number; feedback: number; mix: number; pingPong: boolean };
  reverb: { enabled: boolean; decaySecs: number; damping: number; predelayMs: number; early: number; mix: number };
}

/** A room character from the engine; `measuredRt60Secs` is measured from the rendered impulse response. */
export interface Venue {
  name: string;
  description: string;
  measuredRt60Secs: number;
  eq: number[];
  fx: Fx;
  /** Output gain the venue sets, dB. */
  gainDb: number;
  bestOn: string;
}

export type BandKind = "peaking" | "lowShelf" | "highShelf";

export interface Band {
  kind: BandKind;
  freq: number;
  gainDb: number;
  q: number;
  /** False bypasses the band without losing its settings. */
  enabled?: boolean;
}

/** Live spectrum from the engine: the source before processing and the final output, in dBFS per band. */
export interface Spectrum {
  sampleRate: number;
  freqs: number[];
  pre: number[];
  post: number[];
}

/** How channels without a speaker of their own are folded into the others, dB; -60 leaves them out. */
export interface Downmix {
  centreDb: number;
  surroundDb: number;
  heightDb: number;
  lfeDb: number;
  /** Turn the result down by as much as could add up, so it cannot clip. */
  headroom: boolean;
}

export interface Params {
  gainDb: number;
  limiterEnabled: boolean;
  limiterCeilingDb: number;
  bassManagement: boolean;
  eq: Band[];
  /** Curves of single channels in place of `eq`, by the channel's place in the source; null follows `eq`. */
  eqChannels?: (Band[] | null)[];
  fx: Fx;
  /** Index of the EQ band being soloed (the output is filtered to what that band acts on), or null. */
  eqSolo?: number | null;
  /** Lower the output by the loudness the EQ adds, so changes can be judged at the same level. */
  eqAutoGain?: boolean;
  downmix?: Downmix;
}

export interface Device {
  id: string;
  name: string;
  isDefault: boolean;
}

export interface FormatProbe {
  layout: string;
  sampleType: string;
  sampleRate: number;
  support: "yes" | "no" | "closest";
  closest: string | null;
  /** Accepted directly by the hardware in exclusive mode. */
  exclusive: boolean;
}

export interface Probe {
  name: string;
  id: string;
  mix: string;
  mixRate: number;
  mixChannels: number;
  devicePeriodDefaultMs: number;
  devicePeriodMinMs: number;
  enginePeriod: { defaultFrames: number; minFrames: number; maxFrames: number; stepFrames: number } | null;
  formats: FormatProbe[];
  rates: RateProbe[];
}

/** Whether the output takes stereo at a sample rate: through the Windows mixer, and directly with how many bits. */
export interface RateProbe { rate: number; shared: boolean; exclusiveBits: number | null }

export interface ChannelMetrics {
  name: string;
  rmsDb: number;
  peakDb: number;
  truePeakDb: number;
  dc: number;
}

/** Mastering checks beyond loudness, from the engine. */
export interface Checks {
  crestFactorDb: number[];
  dcOffset: number[];
  silence: { startSecs: number; endSecs: number }[];
  leadingSilenceSecs: number;
  trailingSilenceSecs: number;
  balanceDb: number | null;
  clippedSamples: number;
}

/** The output's left and right samples for the vectorscope (oldest first), with correlation and balance from the same window. */
export interface Scope {
  left: number[];
  right: number[];
  /** +1 mono, 0 unrelated, -1 out of phase. */
  correlation: number;
  /** Left minus right RMS, dB. */
  balanceDb: number;
}

/** A redacted report for bug reports. Paths and file names are already removed. */
export interface DiagnosticsReport {
  appVersion: string;
  os: string;
  arch: string;
  cpuThreads: number;
  devices: string[];
  engine: { state: string; underruns: number; bufferedMs: number; latencyFrames: number; stream: string | null; error: string | null } | null;
  logLines: string[];
}

export interface Analysis {
  checks: Checks;
  /** Momentary loudness every 100 ms (LUFS, floored at -70), thinned to at most 600 points. */
  loudnessSeries: number[];
  frames: number;
  durationSecs: number;
  nonFinite: number;
  lrCorrelation: number | null;
  channels: ChannelMetrics[];
  loudness: Loudness;
}

/** BS.1770-4 / EBU R128. Null when the programme is too quiet or too short to measure. */
export interface Loudness {
  integratedLufs: number | null;
  rangeLu: number | null;
  momentaryMaxLufs: number | null;
  shortTermMaxLufs: number | null;
  truePeakDbtp: number;
}

export interface ExportResult {
  input: string;
  output: string;
  ok: boolean;
  error: string | null;
  channels: number;
  sampleRate: number;
  bits: number;
  isFloat: boolean;
  channelMask: number;
  frames: number;
  durationSecs: number;
  truePeakDb: number;
  samplePeakDb: number;
  integratedLufs: number | null;
  loudnessRangeLu: number | null;
  /** Whether the true-peak limiter was in the chain; an untouched export leaves it out. */
  limited: boolean;
}

export interface ExportProgress {
  state: "running" | "done" | "cancelled";
  jobIndex: number;
  jobCount: number;
  file: string;
  /** Overall progress 0..1. */
  fraction: number;
  results: ExportResult[];
}

export interface ChannelTestEvent {
  running: boolean;
  channelIndex: number | null;
  channelName: string | null;
  error: string | null;
}

export type ExportFormat = "pcm16" | "pcm24" | "pcm32" | "float32" | "flac16" | "flac24";

export interface HrtfStatus {
  available: boolean;
  version: string;
  path: string | null;
  error: string | null;
}

/** A measured HRTF set that ships with the app. */
export interface HrtfLibraryEntry {
  id: string;
  name: string;
  description: string;
  licence: string;
}

/** A SOFA HRTF set. `positions` are [azimuth, elevation] degrees, azimuth clockwise from the front. */
export interface Sofa {
  path: string | null;
  convention: string;
  title: string;
  database: string;
  organization: string;
  license: string;
  dateCreated: string;
  sampleRateHz: number;
  measurements: number;
  samples: number;
  durationMs: number;
  radiusMinM: number;
  radiusMaxM: number;
  elevationMinDeg: number;
  elevationMaxDeg: number;
  maxGapDeg: number;
  warnings: string[];
  positions: [number, number][];
}

export interface DevicesChanged {
  kind: "added" | "removed" | "state" | "default";
  id: string | null;
  active: boolean | null;
}

export interface PresetSummary {
  name: string;
  modeKind: ModeKind;
}

export interface PresetFile {
  version: number;
  name: string;
  mode: Mode;
  params: Params;
}

export interface SystemVolume {
  /** Windows master volume, 0..1. */
  volume: number;
  muted: boolean;
}

export type SurroundLayout = "5.1" | "7.1";

export interface OutputSwitched {
  reason: "connected" | "default" | "disconnected";
  /** The endpoint now in use; null means the Windows default. */
  deviceId: string | null;
  name: string;
}

// ---- hardware measurements (audio-hwtest)

export interface MeasurePath {
  outputDevice: string;
  outputFormat: string;
  bufferFrames: number;
  periodMs: number;
  exclusive: boolean;
  captureKind: "loopback" | "input";
  captureFormat: string;
}
export interface LatencyReport { kind: "latency"; path: MeasurePath; impulses: number; minMs: number; medianMs: number; maxMs: number; clockLatencyMs: number | null; discontinuities: number }
export interface PolarityRow { output: string; heardOn: string | null; polarity: "normal" | "inverted" | "silent"; level: number; ok: boolean }
export interface PolarityReport { kind: "polarity"; path: MeasurePath; rows: PolarityRow[]; pass: boolean }
export interface SweepReport {
  kind: "sweep"; path: MeasurePath; channel: string; bands: { centreHz: number; db: number }[];
  usableLoHz: number | null; usableHiHz: number | null; irPeak: number; irPeakOffset: number; sampleRate: number; ir: number[];
}
export interface ProgramRow { channel: string; correlation: number; polarity: "normal" | "inverted" | "silent"; levelDb: number; verdict: "intact" | "processed" | "failed"; ok: boolean }
export interface ProgramReport { kind: "program"; path: MeasurePath; file: string; seconds: number; rows: ProgramRow[]; latencyMs: number | null; discontinuities: number; pass: boolean }
export interface ExclusiveReport {
  kind: "exclusive"; device: string; format: string; endpointKind: string; bufferFrames: number; periodMs: number;
  playedFrames: number | null; writtenFrames: number | null; clockLatencyMs: number | null; renderedFrames: number; expectedFrames: number; underruns: number; pass: boolean;
}
export type MeasureReport = LatencyReport | PolarityReport | SweepReport | ProgramReport | ExclusiveReport;
export type MeasureKind = MeasureReport["kind"];

export interface ResumeStatus {
  running: boolean; elapsedSecs: number; resumes: number; recoveries: number; slowestMs: number; events: string[]; error: string | null;
}

/** One stage of the engine's signal-path graph with what it is doing right now. */
export interface GraphStage {
  name: string;
  inChannels: number;
  outChannels: number;
  latencyFrames: number;
  /** Peak of the stage's output since the last read, dBFS (-120 for silence). */
  peakDb: number;
}

export interface GraphStatus {
  stages: GraphStage[];
  latencyFrames: number;
  latencyMs: number;
  sampleRate: number;
}

export interface EngineThread {
  name: string;
  role: string;
  /** The one thread that must never wait, allocate or lock. */
  realTime: boolean;
}

/** The real-time side, from the engine's diagnostics worker. */
export interface EngineHealth {
  blocks: number;
  blockMeanUs: number;
  blockP50Us: number;
  blockP99Us: number;
  blockMaxUs: number;
  deadlineMisses: number;
  underruns: number;
  underrunFrames: number;
  graphSwaps: number;
  swapsRejected: number;
  retireBacklog: number;
  eventsDropped: number;
  deviceEvents: number;
  threads: EngineThread[];
}
