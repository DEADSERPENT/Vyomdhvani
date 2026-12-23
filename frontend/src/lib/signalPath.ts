import type { Device, Mode, Status, Track } from "../services/types";
import { fmtRate } from "./format";

export interface SignalPath {
  engine: "idle" | "playing" | "paused" | "stopped" | "stalled";
  /** What is being played: the source as decoded. */
  input: string;
  /** What is done to it, source layout to rendered layout. */
  processing: string;
  /** The endpoint the audio goes to. */
  device: string;
  /** The device name alone; `deviceDefault` says it is only the Windows default. */
  deviceName: string;
  deviceDefault: boolean;
  /** What is actually rendered to that endpoint. */
  output: string;
  /** A condition the user should know about, or null. */
  warning: string | null;
}

const MODE_LABEL: Record<Mode["kind"], string> = {
  bypass: "Original",
  orbit: "Stereo orbit",
  upmix: "Speaker upmix",
  binauralOrbit: "HRTF orbit",
  virtualSurround: "Virtual surround",
  space3d: "3D",
  objects: "3D",
};

const chText = (n: number) => (n === 1 ? "mono" : n === 2 ? "stereo" : n === 6 ? "5.1" : n === 8 ? "7.1" : `${n} ch`);

/**
 * Describe the signal path from what the engine reports, not from what the controls request.
 * A speaker upmix that could not get a surround stream shows the layout actually being rendered.
 */
export function describeSignalPath(a: {
  track: Track | null;
  status: Status | null;
  mode: Mode;
  devices: Device[];
  deviceId: string | null;
}): SignalPath {
  const { track, status, mode, devices, deviceId } = a;
  const pinned = deviceId ? devices.find((d) => d.id === deviceId) : undefined;
  const dflt = devices.find((d) => d.isDefault);
  const device = pinned ? pinned.name : deviceId ? "Selected device unavailable" : dflt ? `${dflt.name} (Windows default)` : "Windows default";
  const deviceName = pinned ? pinned.name : deviceId ? "Selected device unavailable" : dflt ? dflt.name : "Windows default";
  const deviceDefault = !pinned && !deviceId;

  if (!track) {
    return { engine: "idle", input: "No track", processing: MODE_LABEL[mode.kind], device, deviceName, deviceDefault, output: "—", warning: null };
  }
  const input = `${chText(track.channels)} · ${fmtRate(track.sampleRate)}`;
  const outCh = track.outputLayout === "5.1" ? 6 : track.outputLayout === "7.1" ? 8 : track.outputLayout === "mono" ? 1 : 2;
  const processing = `${MODE_LABEL[mode.kind]}: ${chText(track.channels)} → ${track.outputLayout}`;
  const output = `${track.outputLayout} · ${outCh} ch · ${fmtRate(track.outputRate)}`;

  let warning: string | null = null;
  if (mode.kind === "upmix" && mode.layout !== track.outputLayout) {
    warning = `${mode.layout} upmix requested, but the output is ${track.outputLayout}.`;
  }
  if (status?.deviceLost) warning = "The output device was removed or reset.";
  else if (status?.error) warning = status.error;

  const engine: SignalPath["engine"] = status?.deviceLost || status?.error ? "stalled" : (status?.state ?? "stopped");
  return { engine, input, processing, device, deviceName, deviceDefault, output, warning };
}
