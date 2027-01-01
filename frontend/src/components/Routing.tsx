import { useEffect, useRef, useState } from "react";
import { useWin } from "../hooks/useWin";
import { actions, notify, useStore } from "../lib/store";
import { channelChoices, cleanStrip, defaultStrip, reachedFrom, type StudioDoc, type StudioTrack } from "../lib/studio";
import { AddBusKey, useSettled } from "./Mixer";
import { Segmented } from "./ui";

type Layer = "audio" | "keys";
type Half = "out" | "send" | "gate" | "comp";
interface Spot { from: string; to: string; half: Half }

const colourOf = (t: StudioTrack) => (t.kind === "master" ? "#ff5a36" : t.colour ?? "#f0b84a");
const spotKey = (s: Spot) => `${s.from}|${s.to}|${s.half}`;
const db = (v: number) => (v <= -60 ? "−∞" : `${v > 0 ? "+" : v < 0 ? "−" : ""}${Math.abs(v).toFixed(1)}`);

/** Which channels each channel's signal ends up in: nothing it reaches may feed it, or it would feed back into itself. */
const reachAll = (doc: StudioDoc) => new Map(doc.tracks.map((t) => [t.id, reachedFrom(doc, t.id)]));

/** What a click or a drop on a half of a cell does. A key that is made switches its section on, and one that is taken away switches it off. */
function connect(doc: StudioDoc, s: Spot) {
  const from = doc.tracks.find((t) => t.id === s.from), to = doc.tracks.find((t) => t.id === s.to);
  if (!from || !to) return;
  if (s.half === "out") {
    const now = from.output ?? "master";
    const next = now === to.id || to.kind === "master" ? null : to.id;
    if (next !== from.output) void actions.studioOp({ op: "setRoute", id: from.id, output: next });
  } else if (s.half === "send") {
    if (!from.sends.some((x) => x.target === to.id)) void actions.studioOp({ op: "setSend", id: from.id, target: to.id });
  } else {
    const strip = to.strip ?? defaultStrip();
    const on = strip[s.half].key !== from.id;
    void actions.studioOp({ op: "setStrip", id: to.id, strip: cleanStrip({ ...strip, [s.half]: { ...strip[s.half], key: on ? from.id : null, enabled: on } }) });
  }
}

/** The input a track records from: choosing one arms the track. */
function InputPick({ t }: { t: StudioTrack }) {
  const arm = useStore((s) => s.armed[t.id]);
  const inputs = useStore((s) => s.recordInputs);
  const recording = useStore((s) => !!s.recording);
  const fallback = inputs.find((i) => i.isDefault);
  const value = arm ? JSON.stringify([arm.input, arm.first, arm.channels]) : "";
  const choices = (id: string | null, channels: number) => channelChoices(channels).map((c) => <option key={`${c.first}:${c.channels}`} value={JSON.stringify([id, c.first, c.channels])}>{c.label}</option>);
  return (
    <select
      className="field rt-input" data-on={!!arm} aria-label={`Input of ${t.name}`} title="The input this track records from. Choosing one arms the track." value={value} disabled={recording}
      onChange={(e) => {
        if (!e.target.value) { if (arm) actions.toggleArm(t.id); return; }
        const [input, first, channels] = JSON.parse(e.target.value) as [string | null, number, number];
        actions.setArm(t.id, { input, first, channels });
      }}
    >
      <option value="">No input</option>
      <optgroup label="Default input">{choices(null, fallback?.channels ?? 2)}</optgroup>
      {inputs.map((i) => <optgroup key={i.id} label={i.name}>{choices(i.id, i.channels)}</optgroup>)}
    </select>
  );
}

/** The send that is picked: its level, where it is taken, and taking it away. */
function SendEditor({ from, to, onGone }: { from: StudioTrack; to: StudioTrack; onGone: () => void }) {
  const s = from.sends.find((x) => x.target === to.id)!;
  const [level, setLevel] = useSettled(Math.max(-60, s.gainDb), (v) => { if (v !== s.gainDb) void actions.studioOp({ op: "setSend", id: from.id, target: to.id, gainDb: v }); });
  return (
    <>
      <span className="truncate">Send · <b>{from.name}</b> → <b>{to.name}</b></span>
      <input
        type="range" min={-60} max={6} step={0.5} value={level} className="!w-[220px]" aria-label={`Send level from ${from.name} to ${to.name}`} aria-valuetext={`${db(level)} dB`}
        style={{ ["--fill" as string]: `${((level + 60) / 66) * 100}%` }} onChange={(e) => setLevel(Number(e.target.value))}
      />
      <span className="num rt-level">{db(level)} dB</span>
      <button type="button" className="btn btn-sm" aria-pressed={s.preFader} title="Take the signal before the fader and mute" onClick={() => void actions.studioOp({ op: "setSend", id: from.id, target: to.id, preFader: !s.preFader })}>Before the fader</button>
      <button type="button" className="btn btn-sm" title="Take the send away (Delete)" onClick={() => { onGone(); void actions.studioOp({ op: "removeSend", id: from.id, target: to.id }); }}>Remove</button>
    </>
  );
}

/** Where a channel's signal goes on its way out. */
function pathOf(doc: StudioDoc, t: StudioTrack): string {
  const names = [t.name];
  let at: StudioTrack | undefined = t;
  while (at && at.kind !== "master" && names.length <= doc.tracks.length) {
    const next: string = at.output ?? "master";
    at = doc.tracks.find((x) => x.id === next);
    if (at) names.push(at.kind === "master" ? "Master" : at.name);
  }
  return [...names, "Speakers"].join("  →  ");
}

/**
 * The routing matrix: what feeds down the side, where it goes along the top. The audio layer sets each channel's output and its sends;
 * the sidechain layer sets which channel keys a gate or a compressor. Click a cell, or drag a channel onto a destination.
 */
export function Routing({ doc }: { doc: StudioDoc }) {
  const win = useWin();
  const [layer, setLayer] = useState<Layer>("audio");
  const [picked, setPicked] = useState<Spot | null>(null);
  const [row, setRow] = useState<string | null>(null);
  const [rove, setRove] = useState<string | null>(null);
  const [drag, setDrag] = useState<{ from: string; x0: number; y0: number; x: number; y: number; over: string | null } | null>(null);
  const cancel = useRef<(() => void) | null>(null);
  const table = useRef<HTMLTableElement>(null);
  useEffect(() => { void actions.loadRecordInputs(); }, []);
  useEffect(() => () => cancel.current?.(), []);

  const tracks = doc.tracks.filter((t) => t.kind === "audio");
  const buses = doc.tracks.filter((t) => t.kind === "bus");
  const master = doc.tracks.filter((t) => t.kind === "master");
  const rows = [...tracks, ...buses];
  const cols = layer === "audio" ? [...buses, ...master] : [...tracks, ...buses, ...master];
  const reach = reachAll(doc);
  const allowed = (from: string, to: string) => from !== to && !reach.get(to)?.has(from);
  const tag = (t: StudioTrack) => (t.kind === "master" ? "M" : t.kind === "bus" ? `B${buses.indexOf(t) + 1}` : String(tracks.indexOf(t) + 1).padStart(2, "0"));
  const halves = (to: StudioTrack): Half[] => (layer === "keys" ? ["gate", "comp"] : to.kind === "master" ? ["out"] : ["out", "send"]);
  const has = (from: StudioTrack, to: StudioTrack, half: Half) => (half === "out" ? (from.output ?? "master") === to.id : half === "send" ? from.sends.some((x) => x.target === to.id) : to.strip?.[half].key === from.id);

  // one stop for the Tab key; the arrows move from there
  const spots = rows.flatMap((f) => cols.filter((c) => allowed(f.id, c.id)).flatMap((c) => halves(c).map((half) => spotKey({ from: f.id, to: c.id, half }))));
  const stop = rove && spots.includes(rove) ? rove : spots[0];

  const from = doc.tracks.find((t) => t.id === picked?.from), to = doc.tracks.find((t) => t.id === picked?.to);
  const send = layer === "audio" && from && to && from.sends.some((x) => x.target === to.id);
  const shown = doc.tracks.find((t) => t.id === row) ?? rows[0];

  const press = (s: Spot) => {
    const f = doc.tracks.find((t) => t.id === s.from)!, t = doc.tracks.find((x) => x.id === s.to)!;
    setPicked(s.half === "send" ? s : null);
    // a send that is there is picked, not taken away: its level is worth more than a slip of the hand
    if (!(s.half === "send" && has(f, t, "send"))) connect(doc, s);
  };

  const keys = (e: React.KeyboardEvent) => {
    const el = (e.target as HTMLElement).closest<HTMLElement>("[data-spot]");
    if (!el) return;
    if (e.key === "Delete" || e.key === "Backspace") {
      const [f, t, half] = el.dataset.spot!.split("|");
      if (half === "send" && el.getAttribute("aria-pressed") === "true") { e.preventDefault(); setPicked(null); void actions.studioOp({ op: "removeSend", id: f, target: t }); }
      return;
    }
    const across = e.key === "ArrowRight" ? 1 : e.key === "ArrowLeft" ? -1 : 0, down = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    if (!across && !down) return;
    e.preventDefault(); e.stopPropagation();
    if (across) {
      const line = [...el.closest("tr")!.querySelectorAll<HTMLElement>("[data-spot]")];
      line[line.indexOf(el) + across]?.focus();
    } else {
      // the same place in the next row that has it: a row that would loop is passed over
      const [, t, half] = el.dataset.spot!.split("|");
      const same = [...table.current!.querySelectorAll<HTMLElement>("[data-spot]")].filter((x) => x.dataset.spot!.endsWith(`|${t}|${half}`));
      same[same.indexOf(el) + down]?.focus();
    }
  };

  /** Drag a channel onto a destination: its column head or cell for the output (or the compressor's key), a half of a cell for just that. */
  const grab = (e: React.PointerEvent, id: string) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const x0 = e.clientX, y0 = e.clientY;
    let moved = false;
    const under = (x: number, y: number) => {
      const el = win.document.elementFromPoint(x, y);
      const cell = el?.closest<HTMLElement>("[data-to]");
      if (!cell || !table.current?.contains(cell)) return null;
      return { to: cell.dataset.to!, half: (el!.closest<HTMLElement>("[data-half]")?.dataset.half ?? (layer === "audio" ? "out" : "comp")) as Half };
    };
    const move = (m: PointerEvent) => {
      if (!moved && Math.hypot(m.clientX - x0, m.clientY - y0) < 4) return;
      moved = true;
      setDrag({ from: id, x0, y0, x: m.clientX, y: m.clientY, over: under(m.clientX, m.clientY)?.to ?? null });
    };
    const end = () => {
      win.removeEventListener("pointermove", move); win.removeEventListener("pointerup", up);
      win.removeEventListener("pointercancel", end); win.removeEventListener("keydown", esc, true);
      cancel.current = null;
      setDrag(null);
    };
    const esc = (k: KeyboardEvent) => { if (k.key === "Escape") { k.preventDefault(); k.stopPropagation(); end(); } };
    const up = (u: PointerEvent) => {
      const hit = moved ? under(u.clientX, u.clientY) : null;
      end();
      setRow(id);
      if (!hit || hit.to === id) return;
      const f = doc.tracks.find((t) => t.id === id)!, t = doc.tracks.find((x) => x.id === hit.to)!;
      if (!allowed(id, hit.to)) { notify(`${t.name} already feeds ${f.name}, so that would be a loop.`, "error"); return; }
      const s: Spot = { from: id, to: hit.to, half: hit.half };
      if (hit.half === "send") setPicked(s);
      // dropping makes a connection; it never takes one away
      if (!has(f, t, hit.half)) connect(doc, s);
    };
    cancel.current = end;
    win.addEventListener("pointermove", move); win.addEventListener("pointerup", up);
    win.addEventListener("pointercancel", end); win.addEventListener("keydown", esc, true);
  };

  const cell = (f: StudioTrack, t: StudioTrack) => {
    if (f.id === t.id) return <td key={t.id} className="rt-cell" data-self="true" aria-label="The same channel" />;
    if (!allowed(f.id, t.id)) return <td key={t.id} className="rt-cell" data-blocked="true" data-to={t.id} title={`${t.name} already feeds ${f.name}: this would be a loop`}><span className="sr-only">Not possible: a loop</span></td>;
    return (
      <td key={t.id} className="rt-cell" data-to={t.id} data-over={drag?.over === t.id && drag.from === f.id}>
        <div className="rt-pair">
          {halves(t).map((half) => {
            const s: Spot = { from: f.id, to: t.id, half }, key = spotKey(s), on = has(f, t, half);
            const level = half === "send" ? f.sends.find((x) => x.target === t.id) : undefined;
            const off = on && (half === "gate" || half === "comp") && !t.strip?.[half].enabled;
            const what = half === "out" ? `Out: ${f.name} to ${t.name}` : half === "send" ? `Send ${f.name} to ${t.name}` : `${half === "gate" ? "Gate" : "Comp"}: ${f.name} keys the ${half === "gate" ? "gate" : "compressor"} of ${t.name}`;
            const hint = half === "out" ? (on ? (t.kind === "master" ? "Goes to the master" : "Click to send it straight to the master") : `Send the whole signal to ${t.name}`)
              : half === "send" ? (level ? `${db(level.gainDb)} dB${level.preFader ? ", before the fader" : ""}. Click to adjust, Delete to remove` : `Send some of ${f.name} to ${t.name}`)
              : on ? `Click to take the key away${off ? ". The section is off" : ""}` : `Let ${f.name} control the ${half === "gate" ? "gate" : "compressor"} of ${t.name}`;
            return (
              <button
                key={half} type="button" className="rt-spot" data-half={half} data-spot={key} data-off={off || undefined} data-pre={level?.preFader || undefined} data-picked={!!send && picked?.from === f.id && picked.to === t.id && half === "send"}
                aria-pressed={on} aria-label={level ? `${what}, ${db(level.gainDb)} dB${level.preFader ? ", before the fader" : ""}` : what} title={hint} tabIndex={key === stop ? 0 : -1}
                onFocus={() => { setRove(key); setRow(f.id); }} onClick={() => press(s)}
              >
                {half === "out" ? "Out" : half === "send" ? (level ? db(level.gainDb) : "Send") : half === "gate" ? "Gate" : "Comp"}
              </button>
            );
          })}
        </div>
      </td>
    );
  };

  return (
    <div className="rt" data-testid="routing" data-dragging={!!drag}>
      <div className="rt-bar">
        <Segmented id="routing-layer" value={layer} onChange={(v) => { setLayer(v); setPicked(null); }} options={[{ value: "audio", label: "Audio", hint: "Outputs and sends" }, { value: "keys", label: "Sidechain", hint: "Which channel controls a gate or a compressor" }]} />
        <span className="rt-hint">{layer === "audio" ? "Drag a channel onto a destination, or click a cell." : "Drag a channel onto the one it should control, or click a cell."}</span>
        {buses.length === 0 && layer === "audio" && <AddBusKey />}
      </div>
      <div className="rt-scroll">
        <table ref={table} className="rt-table" aria-label={layer === "audio" ? "Outputs and sends" : "Sidechain keys"} onKeyDown={keys}>
          <thead>
            <tr>
              <th className="rt-corner" scope="col">{layer === "audio" ? "From" : "Key"}</th>
              {layer === "audio" && <th className="rt-inhead" scope="col">Input</th>}
              {cols.map((t) => (
                <th key={t.id} scope="col" className="rt-col" data-to={t.id} data-over={drag?.over === t.id} data-no={!!drag && !allowed(drag.from, t.id)} style={{ ["--track" as string]: colourOf(t) }} title={t.name}>
                  <span className="num">{tag(t)}</span><span className="rt-name">{t.kind === "master" ? "Master" : t.name}</span>
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((f) => (
              <tr key={f.id} data-row={f.id} data-shown={shown?.id === f.id} onPointerEnter={() => { if (!drag) setRow(f.id); }}>
                <th scope="row" className="rt-row" style={{ ["--track" as string]: colourOf(f) }} title={`${f.name}. Drag it onto a destination`} onPointerDown={(e) => grab(e, f.id)}>
                  <span className="num">{tag(f)}</span><span className="rt-name">{f.name}</span>
                </th>
                {layer === "audio" && <td className="rt-in">{f.kind === "audio" ? <InputPick t={f} /> : <span className="ms-none">{(() => { const n = rows.filter((x) => x.output === f.id || x.sends.some((s) => s.target === f.id)).length; return n === 0 ? "nothing yet" : `${n} channel${n === 1 ? "" : "s"}`; })()}</span>}</td>}
                {cols.map((t) => cell(f, t))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <div className="rt-foot" role="group" aria-label="Details">
        {send ? <SendEditor key={spotKey(picked!)} from={from} to={to} onGone={() => setPicked(null)} /> : shown && <span className="truncate" data-testid="path">{pathOf(doc, shown)}</span>}
      </div>
      {drag && (
        <svg className="rt-wire" aria-hidden>
          <path d={`M ${drag.x0} ${drag.y0} C ${(drag.x0 + drag.x) / 2} ${drag.y0}, ${(drag.x0 + drag.x) / 2} ${drag.y}, ${drag.x} ${drag.y}`} />
          <circle cx={drag.x} cy={drag.y} r={4} />
        </svg>
      )}
    </div>
  );
}
