// The tone of a channel: its spectrum beside another channel's or a reference's, what stands out in it, EQ moves worth trying, a match to
// the reference, and where the two hide each other.

import { useEffect, useState } from "react";
import { useCanvas } from "../hooks/useCanvas";
import { C } from "../lib/colors";
import { actions, useStore } from "../lib/store";
import { cleanStrip, findClip, type StudioDoc } from "../lib/studio";
import { dbText, hzText, levelOut, moveText, noteOf, withMatch, withMove, type Clash, type Tone, type TonePart, type ToneSubject } from "../lib/tone";
import { bridge } from "../services/audioBridge";
import { Segmented } from "./ui";

const PAD = { l: 40, r: 14, t: 12, b: 22 };
const FREQS = [20, 50, 100, 200, 500, 1000, 2000, 5000, 10_000, 20_000];
const xOf = (f: number, w: number) => PAD.l + (Math.log10(f / 20) / 3) * (w - PAD.l - PAD.r);

const PARTS: { value: TonePart; label: string; hint: string }[] = [
  { value: "stereo", label: "Stereo", hint: "Both sides together" }, { value: "mono", label: "Mono", hint: "The sum to one channel" },
  { value: "left", label: "L", hint: "The left side" }, { value: "right", label: "R", hint: "The right side" }, { value: "side", label: "Side", hint: "What differs between the sides" },
];
type Span = "all" | "loop" | "clip";

const stem = (p: string) => (p.split(/[\\/]/).pop() ?? p).replace(/\.[^.]+$/, "");
const plural = (n: number, w: string) => `${n} ${w}${n === 1 ? "" : "s"}`;

interface PlotProps { tone: Tone; shift: number; part: TonePart; mark: { from: number; to: number } | null; match: boolean; onHover: (f: number | null) => void; hover: number | null }
function Plot({ tone, shift, part, mark, match, onHover, hover }: PlotProps) {
  const { centres, levels, other } = tone;
  const second = other?.levels.map((v) => v + shift) ?? [];
  const top = Math.ceil((Math.max(...levels, ...second) + 4) / 6) * 6, RANGE = 72;
  const withSides = part === "stereo";
  const ref = useCanvas((ctx, w, H) => {
    const h = withSides ? H - 46 : H, low = h - PAD.b;
    const y = (db: number) => PAD.t + Math.min(1, Math.max(0, (top - db) / RANGE)) * (low - PAD.t);
    ctx.font = "9px 'Martian Mono Variable', monospace"; ctx.textBaseline = "middle";
    for (let db = top; db >= top - RANGE; db -= 12) {
      const yy = Math.round(y(db)) + 0.5;
      ctx.strokeStyle = C.rule; ctx.beginPath(); ctx.moveTo(PAD.l, yy); ctx.lineTo(w - PAD.r, yy); ctx.stroke();
      ctx.fillStyle = C.mute; ctx.textAlign = "right"; ctx.fillText(String(db), PAD.l - 7, yy);
    }
    ctx.textAlign = "center";
    for (const f of FREQS) {
      const x = Math.round(xOf(f, w)) + 0.5;
      ctx.strokeStyle = C.rule; ctx.beginPath(); ctx.moveTo(x, PAD.t); ctx.lineTo(x, low); ctx.stroke();
      ctx.fillStyle = C.mute; ctx.fillText(f < 1000 ? String(f) : `${f / 1000}k`, x, h - 9);
    }
    const shade = (a: number, b: number, colour: string) => { ctx.fillStyle = colour; const x = xOf(Math.max(20, a), w); ctx.fillRect(x, PAD.t, Math.max(2, xOf(Math.min(20_000, b), w) - x), low - PAD.t); };
    if (mark) shade(mark.from, mark.to, "rgba(240, 184, 74, 0.16)");
    const line = (v: number[]) => { ctx.beginPath(); v.forEach((db, i) => (i ? ctx.lineTo(xOf(centres[i], w), y(db)) : ctx.moveTo(xOf(centres[i], w), y(db)))); };
    if (second.length) { line(second); ctx.strokeStyle = C.oxide; ctx.lineWidth = 1.5; ctx.stroke(); }
    line(levels);
    ctx.lineTo(xOf(centres[centres.length - 1], w), low); ctx.lineTo(xOf(centres[0], w), low); ctx.closePath();
    ctx.fillStyle = "rgba(255, 90, 54, 0.10)"; ctx.fill();
    line(levels); ctx.strokeStyle = C.signal; ctx.lineWidth = 1.7; ctx.stroke(); ctx.lineWidth = 1;
    for (const p of tone.peaks) {
      const i = centres.reduce((b, c, k) => (Math.abs(Math.log(c / p.hz)) < Math.abs(Math.log(centres[b] / p.hz)) ? k : b), 0);
      const x = xOf(p.hz, w), yy = y(levels[i]) - 7;
      ctx.fillStyle = C.bone; ctx.beginPath(); ctx.moveTo(x, yy + 4); ctx.lineTo(x - 4, yy - 3); ctx.lineTo(x + 4, yy - 3); ctx.closePath(); ctx.fill();
    }
    if (match && other) {
      // the match has its own scale around the middle: 12 dB either way
      const mid = PAD.t + (low - PAD.t) / 2, k = (low - PAD.t) / 2 / 14;
      ctx.setLineDash([5, 4]); ctx.strokeStyle = "rgba(240,184,74,.4)"; ctx.beginPath(); ctx.moveTo(PAD.l, mid); ctx.lineTo(w - PAD.r, mid); ctx.stroke(); ctx.setLineDash([]);
      ctx.beginPath();
      other.toMatch.forEach((db, i) => { const x = xOf(20 * 2 ** (i / 3), w); if (i) ctx.lineTo(x, mid - db * k); else ctx.moveTo(x, mid - db * k); });
      ctx.strokeStyle = C.amber; ctx.lineWidth = 1.7; ctx.stroke(); ctx.lineWidth = 1;
    }
    if (withSides) {
      const t0 = h + 2, hh = H - t0 - 6, m = t0 + hh / 2;
      ctx.fillStyle = "#0e0d0b"; ctx.fillRect(PAD.l, t0, w - PAD.l - PAD.r, hh);
      ctx.strokeStyle = C.rule; ctx.strokeRect(PAD.l + 0.5, t0 + 0.5, w - PAD.l - PAD.r - 1, hh - 1);
      ctx.beginPath(); ctx.moveTo(PAD.l, Math.round(m) + 0.5); ctx.lineTo(w - PAD.r, Math.round(m) + 0.5); ctx.stroke();
      const step = xOf(centres[1], w) - xOf(centres[0], w);
      tone.alike.forEach((v, i) => { if (levels[i] < top - RANGE) return; ctx.fillStyle = v < 0 ? C.signal : C.boneDim; const a = Math.max(1, Math.abs(v) * (hh / 2 - 2)); ctx.fillRect(xOf(centres[i], w) - step / 2 + 0.5, v < 0 ? m : m - a, Math.max(1, step - 1), a); });
      ctx.fillStyle = C.mute; ctx.textAlign = "right"; ctx.fillText("same", PAD.l - 5, t0 + 6); ctx.fillText("opp.", PAD.l - 5, t0 + hh - 5);
    }
    if (hover !== null) { const x = Math.round(xOf(hover, w)) + 0.5; ctx.strokeStyle = C.boneDim; ctx.beginPath(); ctx.moveTo(x, PAD.t); ctx.lineTo(x, H - 6); ctx.stroke(); }
  }, [tone, shift, mark, match, hover, withSides, top]);
  return (
    <canvas
      ref={ref} className="block h-full w-full" role="img" aria-label={`Spectrum of ${tone.name}${other ? ` and ${other.name}` : ""}`}
      onPointerMove={(e) => { const r = e.currentTarget.getBoundingClientRect(); const f = 20 * 10 ** (((e.clientX - r.left - PAD.l) / (r.width - PAD.l - PAD.r)) * 3); onHover(f >= 20 && f <= 20_000 ? f : null); }}
      onPointerLeave={() => onHover(null)}
    />
  );
}

function Clashes({ title, list, mark, onMark }: { title: string; list: Clash[]; mark: { from: number; to: number } | null; onMark: (m: { from: number; to: number } | null) => void }) {
  if (!list.length) return null;
  return (
    <>
      <p className="an-sub">{title}</p>
      {list.map((c) => {
        const on = mark?.from === c.fromHz && mark.to === c.toHz;
        return (
          <button key={c.fromHz} type="button" className="an-row" aria-pressed={on} data-on={on} title="Show it in the spectrum" onClick={() => onMark(on ? null : { from: c.fromHz, to: c.toHz })}>
            <b>{hzText(c.fromHz)} to {hzText(c.toHz)}</b><span>{Math.round(c.share * 100)}% of the time, by {c.over.toFixed(0)} dB</span>
          </button>
        );
      })}
    </>
  );
}

export function Analyse({ doc }: { doc: StudioDoc }) {
  const picked = useStore((s) => s.studioTrack), sel = useStore((s) => s.studioSel);
  const clip = findClip(doc, sel);
  const [chosen, setChosen] = useState<string | null>(null);
  const id = [chosen, picked, clip?.track.id, "master"].find((x) => x && doc.tracks.some((t) => t.id === x)) ?? doc.tracks[0].id;
  const track = doc.tracks.find((t) => t.id === id)!;
  const [against, setAgainst] = useState<ToneSubject | null>(null);
  const [part, setPart] = useState<TonePart>("stereo");
  const [span, setSpan] = useState<Span>("all");
  const [even, setEven] = useState(true);
  const [match, setMatch] = useState(false);
  const [mark, setMark] = useState<{ from: number; to: number } | null>(null);
  const [hover, setHover] = useState<number | null>(null);
  const [got, setGot] = useState<{ tone: Tone | null; error: string | null }>({ tone: null, error: null });
  const [busy, setBusy] = useState(false);
  const other = against && (against.kind === "file" || (against.id !== id && doc.tracks.some((t) => t.id === against.id))) ? against : null;
  const range: [number, number] | null = span === "loop" ? doc.loopRange : span === "clip" && clip ? [clip.clip.start, clip.clip.start + clip.clip.length] : null;
  const ask = JSON.stringify([id, other, part, range]);
  useEffect(() => {
    let live = true;
    setBusy(true);
    // wait for the hand to rest: each edit of the session is heard again
    const t = window.setTimeout(() => {
      bridge.studioTone({ kind: "channel", id }, other, part, range)
        .then((tone) => { if (live) { setGot({ tone, error: null }); setBusy(false); } })
        .catch((e) => { if (live) { setGot({ tone: null, error: String((e as Error)?.message ?? e) }); setBusy(false); } });
    }, 250);
    return () => { live = false; window.clearTimeout(t); };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ask, doc]);
  useEffect(() => setMark(null), [ask]);

  const { tone, error } = got;
  const shift = tone?.other && even ? levelOut(tone.levels, tone.other.levels) : 0;
  const setStrip = (strip: NonNullable<ReturnType<typeof withMove>>) => void actions.studioOp({ op: "setStrip", id, strip: cleanStrip(strip) });
  const near = hover !== null && tone ? tone.centres.reduce((b, c, k) => (Math.abs(Math.log(c / hover)) < Math.abs(Math.log(tone.centres[b] / hover)) ? k : b), 0) : null;
  const file = async () => { const path = await bridge.pickAudioFile(); if (path) setAgainst({ kind: "file", path }); };
  return (
    <div className="an" data-testid="analyse">
      <div className="an-bar" role="toolbar" aria-label="What to analyse">
        <label className="an-pick"><i style={{ background: C.signal }} aria-hidden /><span className="sr-only">Channel</span>
          <select className="field" aria-label="Channel to analyse" value={id} onChange={(e) => setChosen(e.target.value)}>{doc.tracks.map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}</select>
        </label>
        <label className="an-pick"><i style={{ background: other ? C.oxide : "transparent" }} aria-hidden /><span>against</span>
          <select
            className="field" aria-label="Compare with" value={other ? (other.kind === "file" ? "file" : other.id) : ""}
            onChange={(e) => { const v = e.target.value; if (v === "pick") void file(); else if (v === "") setAgainst(null); else if (v !== "file") setAgainst({ kind: "channel", id: v }); }}
          >
            <option value="">Nothing</option>
            {other?.kind === "file" && <option value="file">{stem(other.path)}</option>}
            <option value="pick">Reference file…</option>
            {doc.tracks.filter((t) => t.id !== id).map((t) => <option key={t.id} value={t.id}>{t.name}</option>)}
          </select>
        </label>
        <Segmented id="tone-part" value={part} onChange={setPart} options={PARTS} />
        <Segmented id="tone-span" value={span} onChange={setSpan} options={[{ value: "all", label: "Whole", hint: "From the first bar to the end" }, { value: "loop", label: "Loop", hint: "The loop range", disabled: !doc.loopRange }, { value: "clip", label: "Clip", hint: "As long as the selected clip", disabled: !clip }]} />
        {tone?.other && <button type="button" className="btn btn-sm" aria-pressed={even} title="Draw both equally loud, so that only their tone differs" onClick={() => setEven(!even)}>Same loudness</button>}
        <span className="an-read num" role="status">{busy ? "Listening…" : near !== null && tone ? `${hzText(hover!)}  ${noteOf(hover!)}  ${tone.levels[near].toFixed(1)}${tone.other ? ` / ${(tone.other.levels[near] + shift).toFixed(1)}` : ""} dB` : ""}</span>
      </div>
      <div className="an-body">
        <div className="an-plot" data-busy={busy}>{tone ? <Plot tone={tone} shift={shift} part={part} mark={mark} match={match} onHover={setHover} hover={hover} /> : <p className="label grid h-full place-items-center normal-case">{error ?? "Listening…"}</p>}</div>
        {tone && (
          <div className="an-side">
            <section aria-label="Suggestions">
              <h3>Suggestions</h3>
              {tone.moves.length === 0 ? <p className="an-none">Nothing stands out</p> : tone.moves.map((m, i) => {
                const t = moveText(m), strip = withMove(track.strip, m);
                return (
                  <div key={i} className="an-move">
                    <span><b>{t.title}</b><span>{t.why}</span></span>
                    <button type="button" className="btn btn-sm" disabled={!strip || !!track.frozen} aria-label={`Apply ${t.title}`} title={track.frozen ? `${track.name} is frozen` : strip ? `Set it in the EQ of ${track.name}` : `All four EQ bands of ${track.name} are in use`} onClick={() => strip && setStrip(strip)}>Apply</button>
                  </div>
                );
              })}
            </section>
            {tone.other && (
              <section aria-label="Match">
                <h3>Match</h3>
                <p className="an-none">Give {tone.name} the tone of {tone.other.name}, up to {dbText(Math.max(...tone.other.toMatch.map(Math.abs))).replace("+", "")} in any band</p>
                <div className="flex gap-1.5">
                  <button type="button" className="btn btn-sm" aria-pressed={match} onClick={() => setMatch(!match)}>Show the curve</button>
                  <button type="button" className="btn btn-signal btn-sm" disabled={!!track.frozen} onClick={() => setStrip(withMatch(track.strip, tone.other!.toMatch, tone.other!.name))}>Match</button>
                </div>
              </section>
            )}
            {tone.other && (
              <section aria-label="Masking">
                <h3>Masking</h3>
                <Clashes title={`${tone.other.name} hides ${tone.name}`} list={tone.other.hides} mark={mark} onMark={setMark} />
                <Clashes title={`${tone.name} hides ${tone.other.name}`} list={tone.other.hidden} mark={mark} onMark={setMark} />
                {!tone.other.hides.length && !tone.other.hidden.length && <p className="an-none">Each has its own room</p>}
              </section>
            )}
            <section aria-label="Peaks">
              <h3>{tone.peaks.length ? plural(tone.peaks.length, "peak") : "Peaks"}</h3>
              {tone.peaks.length === 0 ? <p className="an-none">No single frequency stands out</p> : (
                <ul className="an-peaks">{tone.peaks.map((p) => <li key={p.hz}><b className="num">{hzText(p.hz)}</b><span>{noteOf(p.hz)}</span><span className="num">{p.db.toFixed(1)} dB</span><span className="num" title="Over what is around it">{dbText(p.over)}</span></li>)}</ul>
              )}
            </section>
          </div>
        )}
      </div>
    </div>
  );
}
