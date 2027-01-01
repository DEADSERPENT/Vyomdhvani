import { motion } from "motion/react";
import { AlertTriangle, Check, RefreshCw, Square, Volume1, X } from "lucide-react";
import { useEffect } from "react";
import { Empty, Panel, Spec, Switch } from "../components/ui";
import { HardwareTests } from "../components/HardwareTests";
import { InputsPanel } from "../components/InputsPanel";
import { MonitorPanel } from "../components/MonitorPanel";
import { SpeakerCalibration } from "../components/SpeakerCalibration";
import { splitName } from "../lib/deviceName";
import { fmtRate } from "../lib/format";
import { FULL_NAME } from "../lib/speakerNames";
import { actions, useStore } from "../lib/store";

const LAYOUTS = ["stereo", "5.1", "7.1"] as const;
const PROBE_LAYOUTS = ["stereo", "5.1", "7.1", "7.1 (wide)"] as const;
const PROBE_TYPES = [["Float32", "Float 32"], ["Pcm32", "PCM 32"], ["Pcm24", "PCM 24"], ["Pcm16", "PCM 16"]] as const;

/** Order in which the channel test visits each layout's speakers. */
const SEQUENCE: Record<string, string[]> = {
  stereo: ["FL", "FR"],
  "5.1": ["FL", "FR", "FC", "LFE", "BL", "BR"],
  "7.1": ["FL", "FR", "FC", "LFE", "BL", "BR", "SL", "SR"],
};

function AutoSwitch() {
  const on = useStore((s) => s.autoSwitch);
  const pinned = useStore((s) => s.deviceId !== null);
  return (
    <div className="hair-b flex flex-col gap-2 px-4 py-3">
      <Switch label="Switch to newly connected outputs" on={on} onChange={(v) => void actions.setAutoSwitch(v)} disabled={pinned} hint="When you connect Bluetooth, USB or HDMI audio, move playback to it automatically" />
    </div>
  );
}

function DeviceList() {
  const devices = useStore((s) => s.devices);
  const selected = useStore((s) => s.deviceId);

  const current = devices.find((d) => d.isDefault);
  const rows = [{ id: null as string | null, name: "Follow Windows output", isDefault: false, note: current ? `Now ${current.name}` : "Moves with the Windows output" }, ...devices.map((d) => { const n = splitName(d.name); return { id: d.id as string | null, name: n.name, isDefault: d.isDefault, note: n.unit ?? "Windows output" }; })];
  return (
    <ul className="m-0 list-none p-0">
      {rows.map((d, i) => {
        const on = d.id === selected;
        return (
          <motion.li key={d.id ?? "default"} initial={{ opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }} transition={{ delay: i * 0.04 }}>
            <button
              type="button" onClick={() => void actions.selectDevice(d.id)} aria-pressed={on}
              className={`grid w-full cursor-pointer grid-cols-[18px_1fr_auto] items-center gap-3 border-0 border-b border-rule bg-transparent px-4 py-3 text-left font-[inherit] transition-colors hover:bg-bone/5 ${on ? "bg-signal/10" : ""}`}
            >
              <span className={`grid h-[14px] w-[14px] place-items-center border ${on ? "border-signal bg-signal text-ink" : "border-rule-strong"}`}>{on && <Check size={10} strokeWidth={3} />}</span>
              <span className="min-w-0">
                <span className="block truncate text-[13.5px] text-bone">{d.name}</span>
                <span className="label block truncate normal-case tracking-normal">{d.note}</span>
              </span>
              {d.isDefault && <span className="chip chip-ok">default</span>}
            </button>
          </motion.li>
        );
      })}
      {devices.length === 0 && <Empty>No active render endpoints</Empty>}
    </ul>
  );
}

function ProbePanel() {
  const probe = useStore((s) => s.probe);
  const probing = useStore((s) => s.probing);
  if (probing && !probe) return <Empty>Probing endpoint…</Empty>;
  if (!probe) return <Empty>Select an endpoint to probe it</Empty>;
  const cell = (layout: string, type: string) => probe.formats.find((f) => f.layout === layout && f.sampleType === type);
  return (
    <div className="flex flex-col gap-2">
      <div className="grid grid-cols-1 gap-x-8 min-[1400px]:grid-cols-2">
        <dl className="m-0">
          <Spec k="Endpoint" v={probe.name} />
          <Spec k="Mix format" v={probe.mix} tone="oxide" />
        </dl>
        <dl className="m-0">
          <Spec k="Device period (reported)" v={`${probe.devicePeriodDefaultMs.toFixed(1)} ms (min ${probe.devicePeriodMinMs.toFixed(1)})`} />
          <Spec
            k="Shared engine period (reported)"
            v={probe.enginePeriod ? (probe.enginePeriod.minFrames === probe.enginePeriod.maxFrames ? `${probe.enginePeriod.defaultFrames} fr fixed` : `${probe.enginePeriod.minFrames}–${probe.enginePeriod.maxFrames} fr`) : "unavailable"}
            tone={probe.enginePeriod && probe.enginePeriod.minFrames < probe.enginePeriod.defaultFrames ? "oxide" : undefined}
          />
        </dl>
      </div>
      <table className="tbl tbl-c">
        <thead>
          <tr>
            <th>Layout</th>
            {PROBE_TYPES.map(([, label]) => <th key={label}>{label}</th>)}
          </tr>
        </thead>
        <tbody>
          {PROBE_LAYOUTS.map((l) => (
            <tr key={l}>
              <td className="text-bone">{l}</td>
              {PROBE_TYPES.map(([t]) => {
                const c = cell(l, t);
                return (
                  <td key={t} title={c?.closest ?? undefined} className={c?.support === "yes" ? "text-oxide" : c?.support === "closest" ? "text-amber" : "text-mute"}>
                    {c?.support === "yes" ? "shared" : c?.support === "closest" ? "closest" : "rejected"}
                    {c?.exclusive ? <span className="text-oxide"> + excl.</span> : null}
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
      <table className="tbl tbl-c table-fixed [&_td]:!px-1.5 [&_th]:!px-1.5" aria-label="Sample rates">
        <thead><tr><th className="w-[96px] min-[1600px]:w-[130px]">Rate, kHz</th>{probe.rates.map((x) => <th key={x.rate} className="num" title={fmtRate(x.rate)}>{x.rate / 1000}</th>)}</tr></thead>
        <tbody>
          <tr><td className="text-bone">Windows mixer</td>{probe.rates.map((x) => <td key={x.rate} className={x.shared ? "text-oxide" : "text-mute"}>{x.shared ? "direct" : "conv."}</td>)}</tr>
          <tr><td className="text-bone">Exclusive</td>{probe.rates.map((x) => <td key={x.rate} className={x.exclusiveBits ? "text-oxide" : "text-mute"}>{x.exclusiveBits ? `${x.exclusiveBits}-bit` : "—"}</td>)}</tr>
        </tbody>
      </table>
    </div>
  );
}

function LatencyControl() {
  const on = useStore((s) => s.lowLatency);
  const probe = useStore((s) => s.probe);
  const supported = probe?.enginePeriod ? probe.enginePeriod.minFrames < probe.enginePeriod.defaultFrames : null;
  const stream = useStore((s) => s.status?.stream ?? null);
  const underruns = useStore((s) => s.status?.underruns ?? 0);
  return (
    <div className="flex flex-col gap-2">
      <Switch label="Low-latency shared mode" on={on} onChange={(v) => void actions.setLowLatency(v)} hint="Uses the smallest engine period the driver offers (IAudioClient3)" />
      <p className="m-0 text-[12px] leading-[1.6] text-bone-dim">
        {supported === null && "Probe an endpoint to check."}
        {supported === true && `Driver offers periods down to ${probe!.enginePeriod!.minFrames} frames (default ${probe!.enginePeriod!.defaultFrames}).`}
        {supported === false && "Fixed engine period."}
      </p>
      {stream && <p className="label m-0 normal-case tracking-[0.04em]">Active: {stream}</p>}
      <p className="m-0 text-[12.5px] leading-[1.6] text-bone-dim">
        Underruns: <span className="num text-bone">{underruns}</span>.
      </p>
    </div>
  );
}

/** Where each pad sits, as (column, row) in a 3 x 3 plan view with the listener at the centre. */
const PAD_CELL: Record<string, [number, number]> = {
  FL: [1, 1], FC: [2, 1], FR: [3, 1], SL: [1, 2], LFE: [2, 2], SR: [3, 2], BL: [1, 3], BR: [3, 3],
};

function ChannelTest() {
  const test = useStore((s) => s.channelTest);
  const check = useStore((s) => s.channelCheck);
  const names = SEQUENCE[check.layout] ?? [];
  const key = (n: string) => `${check.layout}:${n}`;
  const heard = names.filter((n) => check.results[key(n)] === "heard").length;
  const silent = names.filter((n) => check.results[key(n)] === "silent");
  const busy = !!test || check.playing !== null;
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center gap-2">
        {LAYOUTS.map((l) => (
          <button key={l} type="button" aria-pressed={check.layout === l} disabled={busy} onClick={() => actions.setChannelCheckLayout(l)}
            className={`btn h-[28px] px-3 ${check.layout === l ? "btn-signal" : ""}`}>{l}</button>
        ))}
      </div>

      <div className="mx-auto grid w-full max-w-[330px] grid-cols-3 gap-2" role="group" aria-label={`Speakers of ${check.layout}`}>
        {names.map((n) => {
          const [col, row] = PAD_CELL[n] ?? [2, 1];
          const playing = check.playing === n || (test?.channelName === n && check.playing === null);
          const res = check.results[key(n)];
          return (
            <button
              key={n} type="button" disabled={busy && !playing} title={`${FULL_NAME[n] ?? n}: play its test tone`}
              onClick={() => void actions.playChannelPad(check.layout, names.indexOf(n), n)}
              style={{ gridColumn: col, gridRow: row }}
              className={`relative flex h-[58px] cursor-pointer flex-col items-center justify-center gap-0.5 border font-[inherit] transition-colors disabled:cursor-not-allowed disabled:opacity-40 ${
                playing ? "pulse border-signal bg-signal/20 text-bone" : res === "heard" ? "border-oxide/70 bg-oxide/10 text-bone" : res === "silent" ? "border-amber bg-amber/10 text-bone" : "border-rule-strong bg-transparent text-bone-dim hover:border-bone-dim hover:text-bone"
              }`}
            >
              <span className="num text-[15px] tracking-[0.06em]">{n}<span className="sr-only"> {FULL_NAME[n] ?? ""}, play its test tone</span></span>
              <span className="label normal-case tracking-normal">{playing ? "playing" : res === "heard" ? "heard" : res === "silent" ? "not heard" : "tone"}</span>
              {res === "heard" && !playing && <Check size={11} className="absolute top-1 right-1 text-oxide" />}
              {res === "silent" && !playing && <X size={11} className="absolute top-1 right-1 text-amber" />}
            </button>
          );
        })}
      </div>

      <div className="min-h-[24px]" aria-live="polite">
        {check.asking ? (
          <div className="panel flex flex-wrap items-center justify-between gap-3 px-3 py-2" role="group" aria-label="Confirm what you heard">
            <span className="text-[13px] text-bone">Did you hear sound from <b className="text-signal">{FULL_NAME[check.asking] ?? check.asking}</b>?</span>
            <span className="flex items-center gap-2">
              <button type="button" className="btn h-[28px] px-3" onClick={() => actions.answerChannel(check.layout, check.asking!, true)}>Yes</button>
              <button type="button" className="btn h-[28px] px-3" onClick={() => actions.answerChannel(check.layout, check.asking!, false)}>No</button>
              <button type="button" className="btn btn-ghost h-[28px] px-3" onClick={() => void actions.playChannelPad(check.layout, names.indexOf(check.asking!), check.asking!)}>Replay</button>
            </span>
          </div>
        ) : check.playing ? (
          <span className="flex items-center gap-2"><span className="pulse chip chip-on">playing</span><span className="display-i text-[26px] leading-none text-signal">{FULL_NAME[check.playing] ?? check.playing}</span></span>
        ) : heard + silent.length > 0 ? (
          <p className={`m-0 text-[12.5px] leading-[1.6] ${silent.length ? "text-amber" : "text-oxide"}`}>
            {heard} of {names.length} confirmed by you.{silent.length ? ` Not heard: ${silent.map((n) => FULL_NAME[n] ?? n).join(", ")}. Check the wiring, the speaker setup in Windows and the volume.` : heard === names.length ? " Every channel reached a speaker." : ""}
          </p>
        ) : (
          <span className="label normal-case tracking-[0.03em]">Idle</span>
        )}
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <button type="button" className="btn" disabled={busy} onClick={() => void actions.startChannelTest(check.layout)}><Volume1 size={13} /> Play all in order</button>
        <button type="button" className="btn btn-signal" disabled={!busy} onClick={() => void actions.stopChannelTest()}><Square size={12} /> Stop</button>
        <button type="button" className="btn btn-ghost" disabled={busy || (heard + silent.length === 0)} onClick={() => actions.resetChannelCheck()}>Clear marks</button>
      </div>
    </div>
  );
}

/** A chosen output could not be used: say so plainly and offer the three recovery steps. */
function DeviceProblem() {
  const problem = useStore((s) => s.deviceProblem);
  const devices = useStore((s) => s.devices);
  if (!problem) return null;
  const dflt = devices.find((d) => d.isDefault);
  return (
    <div className="panel flex flex-col gap-3 border-signal px-4 py-4" role="alert">
      <div className="flex items-start justify-between gap-4">
        <div className="flex gap-3">
          <AlertTriangle size={18} className="mt-[2px] shrink-0 text-signal" aria-hidden />
          <div>
            <h3 className="display-i m-0 text-[22px] text-bone">Output device unavailable</h3>
            <p className="m-0 mt-1 text-[13px] leading-[1.6] text-bone-dim">{problem.message}</p>
            <p className="m-0 mt-1 text-[13px] leading-[1.6] text-bone-dim">
              {dflt ? <>Windows default output: <span className="text-bone">{dflt.name}</span>.</> : "No output device is active right now."}
            </p>
          </div>
        </div>
        <button type="button" className="btn btn-ghost h-7 w-7 shrink-0 p-0" aria-label="Dismiss" onClick={actions.dismissDeviceProblem}><X size={14} /></button>
      </div>
      <ol className="m-0 grid list-none grid-cols-3 gap-3 p-0">
        <li className="border border-rule p-3">
          <span className="fig">Step 1</span>
          <p className="m-0 mt-1 mb-2 text-[13px] text-bone">Rescan audio devices</p>
          <button type="button" className="btn" onClick={() => void actions.refreshDevices()}><RefreshCw size={12} /> Rescan</button>
        </li>
        <li className="border border-rule p-3">
          <span className="fig">Step 2</span>
          <p className="m-0 mt-1 mb-2 text-[13px] text-bone">Select an available endpoint</p>
          <p className="label m-0 normal-case tracking-normal">{devices.length ? `${devices.length} available in the list on the left` : "none found"}</p>
        </li>
        <li className="border border-rule p-3">
          <span className="fig">Step 3</span>
          <p className="m-0 mt-1 mb-2 text-[13px] text-bone">Reinitialise the audio engine</p>
          <button type="button" className="btn btn-signal" onClick={() => void actions.rescanAndReopen()}>Reopen output</button>
        </li>
      </ol>
    </div>
  );
}

export default function Devices() {
  const deviceId = useStore((s) => s.deviceId);
  const lost = useStore((s) => s.status?.deviceLost ?? false);
  useEffect(() => {
    void actions.refreshDevices();
    void actions.probeDevice(deviceId);
  }, [deviceId]);

  return (
    <div className="grid h-full grid-cols-[300px_minmax(0,1.3fr)_minmax(0,1fr)] gap-[8px] p-[8px] max-[1400px]:grid-cols-[260px_minmax(0,1.3fr)_minmax(0,1fr)]">
      <div className="flex min-h-0 min-w-0 flex-col gap-[8px] overflow-x-hidden overflow-y-auto">
        <Panel
          fig="Fig. 11" title="Outputs" className="shrink-0" bodyClass="p-0"
          aside={<button type="button" className="btn h-[24px] px-3" onClick={() => void actions.refreshDevices()}><RefreshCw size={11} /> Rescan</button>}
        >
          <AutoSwitch />
          <DeviceList />
        </Panel>
        <InputsPanel />
        <Panel fig="Fig. 12b" title="Latency" className="min-h-fit flex-1 shrink-0" bodyClass="p-3"><LatencyControl /></Panel>
      </div>
      <div className="flex min-h-0 min-w-0 flex-col gap-[8px] overflow-x-hidden overflow-y-auto">
        <DeviceProblem />
        {lost && (
          <div className="panel flex items-center justify-between gap-4 border-signal px-4 py-3" role="alert">
            <span className="flex items-center gap-3 text-signal"><AlertTriangle size={16} /> The audio endpoint was removed or invalidated. Playback stopped.</span>
            <button type="button" className="btn btn-signal" onClick={() => void actions.recoverDevice()}>Reopen output</button>
          </div>
        )}
        <SpeakerCalibration />
        <Panel fig="Fig. 14" title="Formats" className="shrink-0" bodyClass="p-3"><ProbePanel /></Panel>
      </div>
      <div className="flex min-h-0 min-w-0 flex-col gap-[8px] overflow-x-hidden overflow-y-auto">
        <MonitorPanel />
        <Panel fig="Fig. 16" title="Channel test" className="shrink-0" bodyClass="p-2.5"><ChannelTest /></Panel>
        <Panel fig="Fig. 17" title="Hardware measurements" className="shrink-0" bodyClass="p-2.5"><HardwareTests /></Panel>
      </div>
    </div>
  );
}
