import { ClipboardCopy, FolderOpen, MonitorUp, RefreshCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { AnimatePresence } from "motion/react";
import { EngineHealth } from "../components/EngineHealth";
import { BackupsPanel, SessionMediaPanel, TemplatesPanel } from "../components/ProjectSafety";
import { Shortcuts } from "../components/Shortcuts";
import { ThirdPartyNotices } from "../components/ThirdPartyNotices";
import { HelpLink, Panel, Segmented, Spec } from "../components/ui";
import { fmtRate } from "../lib/format";
import { closeSecond, openSecond } from "../lib/secondScreen";
import { outputKey, roomOf } from "../lib/speakers";
import { actions, useStore, type ReduceMotion, type SecondView } from "../lib/store";

const SECOND: [SecondView, string][] = [["mixer", "Mixer"], ["fx", "Channel FX"], ["routing", "Routing"], ["room", "Room"], ["analyse", "Analysis"], ["spatial", "Spatial"], ["eq", "EQ"], ["dsp", "DSP"], ["mastering", "Mastering"], ["library", "Library"], ["devices", "Devices"]];

/** A button that must be pressed twice, so a destructive action is never one slip away. */
function ConfirmButton({ label, confirmLabel, onConfirm, disabled }: { label: string; confirmLabel: string; onConfirm: () => void; disabled?: boolean }) {
  const [armed, setArmed] = useState(false);
  const timer = useRef<number | undefined>(undefined);
  useEffect(() => () => window.clearTimeout(timer.current), []);
  return (
    <button
      type="button" disabled={disabled} className={`btn h-9 px-4 ${armed ? "btn-signal" : ""}`}
      onClick={() => {
        if (armed) {
          window.clearTimeout(timer.current);
          setArmed(false);
          onConfirm();
        } else {
          setArmed(true);
          timer.current = window.setTimeout(() => setArmed(false), 4000);
        }
      }}
    >
      {armed ? confirmLabel : label}
    </button>
  );
}

export default function Settings() {
  const [notices, setNotices] = useState(false);
  const motion = useStore((s) => s.settings.reduceMotion);
  const library = useStore((s) => s.library.length);
  const queue = useStore((s) => s.queue.length);
  const lowLatency = useStore((s) => s.lowLatency);
  const autoSwitch = useStore((s) => s.autoSwitch);
  const deviceId = useStore((s) => s.deviceId);
  const devices = useStore((s) => s.devices);
  const diag = useStore((s) => s.diagnostics);
  const second = useStore((s) => s.second);
  const calibrated = useStore((s) => roomOf(s.speakers, outputKey(s.deviceId, s.devices)).on);
  const profiles = useStore((s) => s.speakers.profiles.length);
  const track = useStore((s) => s.track);
  const device = deviceId ? devices.find((d) => d.id === deviceId)?.name ?? "Selected device" : "Follow the Windows default";

  useEffect(() => {
    void actions.loadDiagnostics();
  }, []);

  return (
    <div className="grid h-full grid-cols-1 gap-[8px] overflow-y-auto p-[8px] min-[1280px]:grid-cols-[minmax(0,1.6fr)_minmax(0,1fr)] min-[1280px]:overflow-visible">
      <div className="grid min-h-0 min-w-0 grid-cols-2 content-start gap-[8px] overflow-y-auto overflow-x-hidden min-[1280px]:content-stretch [&_button]:max-w-full [&_input]:max-w-full">
        <div className="flex min-w-0 flex-col gap-[8px]">
        <Panel title="Interface" className="shrink-0" bodyClass="flex flex-col gap-2.5 p-3">
          <span className="label-b" id="motion-label">Motion</span>
          <Segmented<ReduceMotion>
            id="reduce-motion" value={motion} onChange={actions.setReduceMotion}
            options={[{ value: "system", label: "Follow Windows" }, { value: "on", label: "Reduced" }, { value: "off", label: "Full" }]}
          />
        </Panel>

        <Panel title="Second screen" className="shrink-0" bodyClass="flex flex-col gap-2.5 p-3" aside={<span className={`chip ${second ? "chip-on" : ""}`}>{second ? "open" : "closed"}</span>}>
          <div className="flex flex-wrap items-center gap-2">
            <select className="field !h-[30px] !w-auto min-w-[150px] flex-1" aria-label="What the second screen shows" disabled={!second} value={second ?? ""} onChange={(e) => actions.setSecond(e.target.value as SecondView)}>
              {!second && <option value="">One screen</option>}
              {SECOND.map(([id, name]) => <option key={id} value={id}>{name}</option>)}
            </select>
            <button type="button" className={`btn ${second ? "" : "btn-signal"}`} onClick={() => (second ? closeSecond() : openSecond())}><MonitorUp size={13} /> {second ? "Close" : "Open second screen"}</button>
          </div>
        </Panel>

        <Panel title="Audio output" className="shrink-0" bodyClass="flex flex-col gap-2.5 p-3">
          <dl className="m-0">
            <Spec k="Device" v={device} />
            <Spec k="Mode" v="WASAPI shared" />
            <Spec k="Low-latency period" v={lowLatency ? "requested" : "off"} />
            <Spec k="Switch to new outputs" v={autoSwitch ? "on" : "off"} />
            <Spec k="Playing at" v={track ? `${track.outputLayout} · ${fmtRate(track.outputRate)}` : "—"} />
            <Spec k="Speaker calibration" v={calibrated ? "on" : "off"} tone={calibrated ? "oxide" : undefined} />
          </dl>
          <div><button type="button" className="btn" onClick={() => actions.setPage("devices")}>Open Devices</button></div>
        </Panel>

        <Panel title="Saved data" className="shrink-0" bodyClass="flex flex-col gap-2.5 p-3">
          <dl className="m-0">
            <Spec k="Library" v={`${library} file${library === 1 ? "" : "s"}`} />
            <Spec k="Play queue" v={`${queue} track${queue === 1 ? "" : "s"}`} />
            <Spec k="Speaker profiles" v={String(profiles)} />
          </dl>
          <div className="flex flex-wrap gap-3">
            <ConfirmButton label="Clear library" confirmLabel="Press again to clear" disabled={library === 0} onConfirm={actions.libraryClear} />
            <ConfirmButton label="Reset all saved settings" confirmLabel="Press again to reset" onConfirm={actions.resetSavedSettings} />
          </div>
        </Panel>

        <Panel title="About" className="min-h-fit flex-1 shrink-0" bodyClass="p-4">
          <dl className="m-0">
            <Spec k="Vyomdhvani" v="0.1.0" />
            <Spec k="Developer" v="Deadserpent Studios" />
            <Spec k="Audio engine" v="32-bit float, WASAPI" />
            <Spec k="Binaural rendering" v="Steam Audio 4.8.1" />
            <Spec k="Project files" v=".vyom" />
          </dl>
          <div className="mt-3 flex flex-wrap items-center gap-3">
            <button type="button" className="btn" onClick={() => setNotices(true)}>Third-party notices</button>
            <button type="button" className="btn" onClick={() => actions.openGuide("overview")}>Open the Guide</button><HelpLink topic="licences" label="Guide" />
          </div>
          {createPortal(<AnimatePresence>{notices && <ThirdPartyNotices onClose={() => setNotices(false)} />}</AnimatePresence>, document.body)}
        </Panel>
        </div>
        <div className="flex min-w-0 flex-col gap-[8px]">
        <Panel title="Engine" className="shrink-0" bodyClass="p-4">
          <EngineHealth />
        </Panel>

        <SessionMediaPanel />
        <BackupsPanel />
        <TemplatesPanel />
        </div>
      </div>

      <div className="flex min-h-0 min-w-0 flex-col gap-[8px]">
      <Panel title="Keyboard shortcuts" className="min-h-[260px] flex-[1.3]" bodyClass="overflow-y-auto p-4"><Shortcuts className="gap-x-8 min-[1700px]:columns-2" /></Panel>
      <Panel
        title="Diagnostics" className="min-h-[260px] flex-1" bodyClass="flex min-h-0 flex-col gap-3 p-4"
      >
        <label className="label-b" htmlFor="diagnostics-text">Report</label>
        <textarea
          id="diagnostics-text" readOnly className="field min-h-[120px] w-full flex-1 resize-none font-[inherit] text-[12px] leading-[1.55]"
          value={diag.state === "error" ? `Could not build the report: ${diag.error ?? "unknown error"}` : diag.text || (diag.state === "loading" ? "Building the report…" : "")}
          spellCheck={false}
        />
        <div className="flex flex-wrap items-center gap-3">
          <button type="button" className="btn" disabled={diag.state === "loading"} onClick={() => void actions.loadDiagnostics()}><RefreshCw size={12} /> Refresh</button>
          <button type="button" className="btn btn-signal" disabled={!diag.text} onClick={() => void actions.copyDiagnostics()}><ClipboardCopy size={12} /> Copy report</button>
          <button type="button" className="btn" onClick={() => void actions.openLogFolder()}><FolderOpen size={12} /> Open log folder</button>
        </div>
      </Panel>
      </div>
    </div>
  );
}
