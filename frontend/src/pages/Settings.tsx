import { ClipboardCopy, FolderOpen, RefreshCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { AnimatePresence } from "motion/react";
import { EngineHealth } from "../components/EngineHealth";
import { ThirdPartyNotices } from "../components/ThirdPartyNotices";
import { HelpLink, Panel, Segmented, Spec } from "../components/ui";
import { actions, useStore, type ReduceMotion } from "../lib/store";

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
  const device = deviceId ? devices.find((d) => d.id === deviceId)?.name ?? "Selected device" : "Follow the Windows default";

  useEffect(() => {
    void actions.loadDiagnostics();
  }, []);

  return (
    <div className="grid h-full grid-cols-[minmax(0,1fr)_minmax(0,1.2fr)] gap-2.5 p-3">
      <div className="flex min-h-0 min-w-0 flex-col gap-2.5 overflow-y-auto overflow-x-hidden">
        <Panel title="Interface" className="shrink-0" bodyClass="flex flex-col gap-3 p-4">
          <span className="label-b" id="motion-label">Motion</span>
          <Segmented<ReduceMotion>
            id="reduce-motion" value={motion} onChange={actions.setReduceMotion}
            options={[{ value: "system", label: "Follow Windows" }, { value: "on", label: "Reduced" }, { value: "off", label: "Full" }]}
          />
          <p className="label m-0 normal-case tracking-[0.03em]">Reduced turns off transitions and the pulsing indicators. “Follow Windows” uses the system setting for animations.</p>
        </Panel>

        <Panel title="Audio output" className="shrink-0" bodyClass="flex flex-col gap-3 p-4">
          <dl className="m-0">
            <Spec k="Device" v={device} />
            <Spec k="Mode" v="WASAPI shared" />
            <Spec k="Low-latency period" v={lowLatency ? "requested" : "off"} />
            <Spec k="Switch to new outputs" v={autoSwitch ? "on" : "off"} />
          </dl>
          <div><button type="button" className="btn" onClick={() => actions.setPage("devices")}>Open Devices</button></div>
        </Panel>

        <Panel title="Saved data" className="shrink-0" bodyClass="flex flex-col gap-3 p-4">
          <dl className="m-0">
            <Spec k="Library" v={`${library} file${library === 1 ? "" : "s"}`} />
            <Spec k="Play queue" v={`${queue} track${queue === 1 ? "" : "s"}`} />
          </dl>
          <p className="label m-0 normal-case tracking-[0.03em]">Stored on this machine only. Clearing never touches your audio files.</p>
          <div className="flex flex-wrap gap-3">
            <ConfirmButton label="Clear library" confirmLabel="Press again to clear" disabled={library === 0} onConfirm={actions.libraryClear} />
            <ConfirmButton label="Reset all saved settings" confirmLabel="Press again to reset" onConfirm={actions.resetSavedSettings} />
          </div>
        </Panel>

        <Panel title="Engine" className="shrink-0" bodyClass="p-4" aside={<span className="label hidden xl:inline">real-time health</span>}>
          <EngineHealth />
        </Panel>

        <Panel title="About" className="shrink-0" bodyClass="p-4">
          <dl className="m-0">
            <Spec k="Vyomdhvani" v="0.1.0" />
            <Spec k="Developer" v="Deadserpent Studios" />
          </dl>
          <div className="mt-3 flex flex-wrap items-center gap-3">
            <button type="button" className="btn" onClick={() => setNotices(true)}>Third-party notices</button>
            <span className="label">Software and data licences <HelpLink topic="licences" label="Guide" /></span>
          </div>
          <AnimatePresence>{notices && <ThirdPartyNotices onClose={() => setNotices(false)} />}</AnimatePresence>
        </Panel>
      </div>

      <Panel
        title="Diagnostics" className="min-h-0" bodyClass="flex min-h-0 flex-col gap-3 p-4"
        aside={<span className="label hidden xl:inline">stays on this machine</span>}
      >
        <p className="label m-0 normal-case tracking-[0.03em]">For a bug report. Paths and file names are removed. Nothing is sent; it is copied only when you press Copy.</p>
        <label className="label-b" htmlFor="diagnostics-text">Report</label>
        <textarea
          id="diagnostics-text" readOnly className="field min-h-[240px] w-full flex-1 resize-none font-[inherit] text-[12px] leading-[1.55]"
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
  );
}
