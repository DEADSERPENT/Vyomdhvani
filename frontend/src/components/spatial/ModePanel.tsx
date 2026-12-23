// "Speakers and stereo": the three modes, where you listen, and which head shape or device that means.

import { useStore, actions } from "../../lib/store";
import { Segmented, Spec } from "../ui";
import type { Mode } from "../../services/types";

type Card = "bypass" | "space3d" | "upmix";

/** Which card a mode belongs to: the object workspace is part of 3D, the headphone upmix part of the upmix. */
export function cardOf(mode: Mode): Card {
  if (mode.kind === "space3d" || mode.kind === "objects") return "space3d";
  if (mode.kind === "upmix" || mode.kind === "virtualSurround") return "upmix";
  return "bypass";
}

export function listeningOn(mode: Mode, chosen: "speakers" | "headphones"): "speakers" | "headphones" {
  if (mode.kind === "virtualSurround") return "headphones";
  if (mode.kind === "upmix") return "speakers";
  if (mode.kind === "space3d" || mode.kind === "objects") return mode.target === "headphones" ? "headphones" : "speakers";
  return chosen;
}

/** Each card's small picture: where the sound comes from around the listener (the ring). */
const DOTS: Record<Card, [number, number][]> = {
  bypass: [[8, 6], [18, 6]],
  space3d: [[13, 3], [4, 12], [22, 12]],
  upmix: [[5, 4], [13, 3], [21, 4], [5, 20], [21, 20]],
};

function Picture({ card }: { card: Card }) {
  return (
    <svg width="26" height="24" viewBox="0 0 26 24" fill="none" stroke="currentColor" strokeWidth="1.3" aria-hidden>
      {card === "bypass"
        ? DOTS.bypass.map(([x, y]) => <rect key={x} x={x - 2.5} y={y - 3} width="5" height="7" rx="1" />)
        : DOTS[card].map(([x, y]) => <rect key={`${x}-${y}`} x={x - 2} y={y - 2} width="4" height="4" rx="1" />)}
      {card === "space3d" && <ellipse cx="13" cy="14" rx="10" ry="4" />}
      <circle cx="13" cy={card === "bypass" ? 17 : 12.5} r="2.4" fill="currentColor" stroke="none" />
    </svg>
  );
}

const CARDS: { card: Card; name: string; line: string }[] = [
  { card: "bypass", name: "Original", line: "as recorded" },
  { card: "space3d", name: "3D", line: "around you" },
  { card: "upmix", name: "5.1 / 7.1", line: "upmix" },
];

function chooseCard(card: Card, mode: Mode, on: "speakers" | "headphones", hrtfOk: boolean) {
  if (card === cardOf(mode) && mode.kind !== "objects") return;
  if (card === "upmix") return actions.setModeKind(on === "headphones" && hrtfOk ? "virtualSurround" : "upmix");
  actions.setModeKind(card);
  if (card === "space3d" && !hrtfOk) actions.patchMode({ target: "5.1" });
}

/** Which HRTF headphones use: the built-in generic one, or a SOFA file the user chose. */
function HeadShape() {
  const hrtf = useStore((s) => s.hrtf);
  const sofa = useStore((s) => s.sofa);
  const library = useStore((s) => s.hrtfLibrary);
  const value = sofa ? (sofa.path?.startsWith("builtin:") ? sofa.path.slice(8) : "file") : "default";
  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex items-center justify-between">
        <span className="label">Head shape (HRTF)</span>
        {hrtf?.version && <span className="chip">Steam Audio {hrtf.version}</span>}
      </div>
      <select className="field w-full" aria-label="Head shape (HRTF)" value={value} onChange={(e) => void actions.chooseHrtf(e.target.value)}>
        <option value="default">Generic (built in)</option>
        {library.map((h) => <option key={h.id} value={h.id}>{h.name}</option>)}
        <option value="file">Load from file…</option>
      </select>
      {sofa && <SofaDetails />}
    </div>
  );
}

function SofaDetails() {
  const sofa = useStore((s) => s.sofa);
  if (!sofa) return null;
  return (
    <details className="group" open>
      <summary className="label flex cursor-pointer list-none items-center justify-between py-1 select-none">
        {sofa.database || sofa.title || "Custom"} · {sofa.measurements.toLocaleString()} directions<span className="text-mute transition-transform group-open:rotate-90" aria-hidden>›</span>
      </summary>
      <div className="max-h-44 overflow-y-auto pr-1">
        <dl className="m-0">
          <Spec k="Response" v={`${(sofa.sampleRateHz / 1000).toFixed(1)} kHz · ${sofa.durationMs.toFixed(1)} ms`} />
          <Spec k="Elevation" v={`${sofa.elevationMinDeg.toFixed(0)}° to ${sofa.elevationMaxDeg.toFixed(0)}°`} />
        </dl>
        <Coverage positions={sofa.positions} />
        {sofa.warnings.length > 0 && <p className="m-0 mt-1 text-[11px] leading-[1.55] text-amber">{sofa.warnings.join(" ")}</p>}
        <p className="m-0 mt-1 text-[11px] leading-[1.55] text-bone-dim">{sofa.license || "Licence not stated by the file."}</p>
      </div>
    </details>
  );
}

/** Where the HRTF was measured: azimuth across, elevation up. Holes are real gaps in the data. */
function Coverage({ positions }: { positions: [number, number][] }) {
  const tick = { fill: "var(--color-mute)", fontSize: 9, fontFamily: "var(--font-mono)" } as const;
  return (
    <svg viewBox="-200 -104 392 208" className="h-32 w-full border border-rule-strong bg-ink" role="img" aria-label="Measurement coverage by azimuth and elevation">
      {[-90, -45, 0, 45, 90].map((el) => <line key={el} x1={-180} x2={180} y1={-el} y2={-el} stroke="var(--color-rule)" strokeWidth={el === 0 ? 1 : 0.6} strokeDasharray={el === 0 ? undefined : "3 3"} />)}
      {[-180, -90, 0, 90, 180].map((az) => <line key={az} y1={-90} y2={90} x1={az} x2={az} stroke="var(--color-rule)" strokeWidth={az === 0 ? 1 : 0.6} strokeDasharray={az === 0 ? undefined : "3 3"} />)}
      {positions.map(([az, el], i) => <circle key={i} cx={az} cy={-el} r={1.6} className="fill-signal" />)}
      {[-90, 0, 90].map((el) => <text key={el} x={-184} y={-el + 3} textAnchor="end" {...tick}>{el > 0 ? `+${el}` : el}</text>)}
      {[-180, -90, 0, 90, 180].map((az) => <text key={az} x={az} y={100} textAnchor="middle" {...tick}>{az}</text>)}
    </svg>
  );
}

function DevicePicker() {
  const devices = useStore((s) => s.devices);
  const deviceId = useStore((s) => s.deviceId);
  const outputs = useStore((s) => s.probe?.mixChannels ?? null);
  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex items-center justify-between">
        <span className="label">Device</span>
        {outputs !== null && <span className="chip">{outputs} outputs</span>}
      </div>
      <select className="field w-full" aria-label="Output device" value={deviceId ?? ""} onChange={(e) => void actions.selectDevice(e.target.value || null)}>
        <option value="">System default</option>
        {devices.map((d) => <option key={d.id} value={d.id}>{d.name}</option>)}
      </select>
    </div>
  );
}

export function ModePanel() {
  const mode = useStore((s) => s.mode);
  const chosen = useStore((s) => s.listenOn);
  const hrtf = useStore((s) => s.hrtf);
  const hrtfOk = hrtf?.available === true;
  const compared = useStore((s) => s.modeAb);
  const card = compared ? cardOf(compared.mode) : cardOf(mode);
  const on = listeningOn(mode, chosen);
  const noHrtf = hrtfOk ? undefined : `Steam Audio SDK not loaded${hrtf?.error ? `: ${hrtf.error}` : ""}`;

  return (
    <section className="panel flex shrink-0 flex-col">
      <header className="ph">
        <h2>Speakers and stereo</h2>
        <button
          type="button" className="btn btn-sm ml-auto" aria-pressed={compared !== null}
          title={compared ? `Playing the original, matched ${compared.matchDb >= 0 ? "+" : "−"}${Math.abs(compared.matchDb).toFixed(1)} dB. Press to go back.` : "Compare with the original at the same loudness"}
          aria-label="AB: compare with the original at the same loudness" onClick={() => void actions.toggleModeAb()}
        >
          AB
        </button>
      </header>
      <div className="panel-body flex flex-col gap-2.5 p-3">
        <div className="grid grid-cols-3 gap-2" role="radiogroup" aria-label="Mode">
          {CARDS.map((c) => (
            <button
              key={c.card} type="button" role="radio" aria-checked={card === c.card}
              className="btn !h-[72px] flex-col !gap-0.5 !px-1 aria-checked:border-signal aria-checked:bg-signal-tint aria-checked:text-signal"
              onClick={() => chooseCard(c.card, mode, on, hrtfOk)}
            >
              <Picture card={c.card} />
              <span className="label-b">{c.name}</span>
              <span className="cap">{c.line}</span>
            </button>
          ))}
        </div>
        <div className="flex flex-col gap-1.5">
          <span className="label">Listen on</span>
          <Segmented
            id="listen-on" value={on} onChange={(v) => actions.setListenOn(v)}
            options={[{ value: "speakers", label: "Speakers" }, { value: "headphones", label: "Headphones", disabled: !hrtfOk && card !== "bypass", hint: card === "bypass" ? undefined : noHrtf }]}
          />
        </div>
        {on === "headphones" ? (hrtfOk ? <HeadShape /> : <p className="m-0 text-[11.5px] leading-[1.6] text-amber">{noHrtf}</p>) : <DevicePicker />}
      </div>
    </section>
  );
}
