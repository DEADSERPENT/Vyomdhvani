// The inputs Windows offers for recording, with the delay measured for each.
import { useEffect, useState } from "react";
import { Mic, RefreshCw } from "lucide-react";
import { actions, useStore } from "../lib/store";
import type { RecordInput } from "../lib/studio";
import { bridge } from "../services/audioBridge";
import { Empty, Panel } from "./ui";
import { splitName } from "../lib/deviceName";

function Row({ input }: { input: RecordInput }) {
  const output = useStore((s) => s.deviceId);
  const busy = useStore((s) => !!s.recording || !!s.busy || s.status?.state === "playing");
  const [ms, setMs] = useState<number | null>(null);
  const [listening, setListening] = useState(false);
  useEffect(() => {
    let live = true;
    bridge.recordDelay(input.id).then((v) => { if (live) setMs(v); }).catch(() => {});
    return () => { live = false; };
  }, [input.id, output]);
  const measure = async () => {
    setListening(true);
    const v = await actions.measureRecordDelay(input.id);
    if (v != null) setMs(v);
    setListening(false);
  };
  const { name, unit } = splitName(input.name);
  return (
    <li className="flex flex-col gap-2 border-b border-rule px-4 py-3 last:border-0">
      <div className="flex items-center gap-3">
        <Mic size={14} className="shrink-0 text-bone-dim" aria-hidden />
        <span className="min-w-0 flex-1"><span className="block truncate text-[13.5px] text-bone" title={input.name}>{name}</span><span className="label block truncate normal-case tracking-normal">{unit ? `${unit} · ` : ""}{input.channels} ch</span></span>
        {input.isDefault && <span className="chip chip-ok">default</span>}
      </div>
      <div className="flex items-center justify-between gap-2 pl-[26px]">
        <span className="label normal-case tracking-normal">Delay <span className="num text-bone">{ms == null ? "not measured" : `${ms.toFixed(1)} ms`}</span></span>
        <button type="button" className="btn btn-sm" disabled={busy || listening} onClick={() => void measure()} title="Plays ten short chirps through the speakers and hears them with this input, so takes line up with the music">{listening ? "Listening" : "Measure"}</button>
      </div>
    </li>
  );
}

export function InputsPanel() {
  const inputs = useStore((s) => s.recordInputs);
  useEffect(() => { void actions.loadRecordInputs(); }, []);
  return (
    <Panel fig="Fig. 12" title="Inputs" className="shrink-0" bodyClass="p-0" aside={<button type="button" className="btn h-[24px] px-3" onClick={() => void actions.loadRecordInputs()}><RefreshCw size={11} /> Rescan</button>}>
      {inputs.length === 0 ? <Empty>No inputs are connected</Empty> : <ul className="m-0 list-none p-0" aria-label="Inputs">{inputs.map((i) => <Row key={i.id} input={i} />)}</ul>}
    </Panel>
  );
}
