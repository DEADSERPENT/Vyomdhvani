// Browser-preview stand-in for the studio commands: the same edits and undo as the host, on an in-memory session, with a
// synthetic waveform per file. It produces no audio. Used when the interface runs outside Tauri, and by the tests.

import { busesFor, defaultStrip, findClip, keySources, spare, type BusFx, type StudioStrip } from "../lib/studio";
import { laneRange } from "../lib/automation";
import { effectOf } from "../lib/effects";
import { patternSecs, type Recipe } from "../lib/instruments";
import { listenerAt, OF_LISTENER, placeAt } from "../lib/space";
import type { Tone, ToneSubject } from "../lib/tone";
import type { RecordShape, StudioClip, StudioDoc, StudioOp, StudioTrack } from "../lib/studio";

const RATE = 48_000;
const COLOURS = ["#f0b84a", "#6fcdbf", "#ff7a52", "#9cb4ff", "#d98fd0", "#b7d46a", "#e6c9a0", "#7fd1e8"];

/** What a scene holds, by its id. */
type Kept = { channels: Pick<StudioTrack, "id" | "gainDb" | "pan" | "mute" | "solo" | "output" | "sends" | "strip">[]; groups: StudioDoc["groups"] };
interface Snap { listener: StudioDoc["listener"]; standings: StudioDoc["standings"]; scenes: StudioDoc["scenes"]; kept: Record<string, Kept>; tracks: StudioTrack[]; groups: StudioDoc["groups"]; media: StudioDoc["media"]; tempo: StudioDoc["tempo"]; markers: StudioDoc["markers"]; automation: StudioDoc["automation"]; playlists: StudioDoc["playlists"]; notes: string }

const fresh = (): StudioDoc => ({
  name: "Untitled", sampleRate: RATE, tracks: [{ id: "master", name: "Master", kind: "master", channels: 2, gainDb: 0, pan: 0, mute: false, solo: false, colour: null, output: null, sends: [], clips: [] }],
  groups: [], scenes: [], media: [], tempo: [{ frame: 0, bpm: 120, numerator: 4, denominator: 4 }], markers: [], playlists: [], notes: "", automation: [], loopRange: null, end: 0, canUndo: false, canRedo: false, dirty: false, history: [], path: null, missing: [],
});

let doc = fresh();
let kept: Record<string, Kept> = {};
let past: { label: string; snap: Snap }[] = [];
let future: { label: string; snap: Snap }[] = [];
let saved = 0;
let n = 0;
const seeds = new Map<string, number>();

const take = (): Snap => JSON.parse(JSON.stringify({ listener: doc.listener, standings: doc.standings, scenes: doc.scenes, kept, tracks: doc.tracks, groups: doc.groups, media: doc.media, tempo: doc.tempo, markers: doc.markers, automation: doc.automation, playlists: doc.playlists, notes: doc.notes }));
const put = (s: Snap) => { doc.listener = s.listener; doc.standings = s.standings; doc.scenes = s.scenes; kept = s.kept; doc.tracks = s.tracks; doc.groups = s.groups; doc.media = s.media; doc.tempo = s.tempo; doc.markers = s.markers; doc.automation = s.automation; doc.playlists = s.playlists; doc.notes = s.notes; };
const freeName = (d: StudioDoc, base: string) => { let name = base; for (let k = 2; d.tracks.some((t) => t.name === name); k++) name = `${base} ${k}`; return name; };
const busStrip = (fx?: BusFx | null): StudioStrip | undefined => {
  if (!fx) return undefined;
  const s = defaultStrip();
  if (fx === "parallel") s.comp = { ...s.comp, enabled: true, thresholdDb: -35, ratio: 8, attackMs: 3, releaseMs: 100, makeupDb: 8 };
  else if (fx === "reverb") s.reverb = { ...s.reverb, enabled: true, mix: 1 };
  else s.delay = { ...s.delay, enabled: true, mix: 1 };
  return s;
};
const id = (p: string) => `${p}-${++n}`;
const hash = (s: string) => [...s].reduce((a, c) => (a * 31 + c.charCodeAt(0)) >>> 0, 7);

const mixer = (): Kept => JSON.parse(JSON.stringify({ channels: doc.tracks.map(({ id, gainDb, pan, mute, solo, output, sends, strip }) => ({ id, gainDb, pan, mute, solo, output, sends, strip })), groups: doc.groups }));
function recallScene(k: Kept) {
  const has = (x: string | null | undefined) => doc.tracks.some((t) => t.id === x);
  for (const c of JSON.parse(JSON.stringify(k.channels)) as Kept["channels"]) {
    const t = doc.tracks.find((x) => x.id === c.id);
    if (!t) continue;
    Object.assign(t, c, { output: has(c.output) ? c.output : null, sends: c.sends.filter((s) => has(s.target)) });
    for (const s of [t.strip?.gate, t.strip?.comp, ...(t.strip?.rack ?? [])]) if (s?.key && !has(s.key)) { s.key = null; s.enabled = false; }
  }
  const known = k.channels.map((c) => c.id), least = (g: StudioDoc["groups"][number]) => g.members.length >= (g.kind === "link" ? 2 : 1);
  doc.groups = [
    ...k.groups.map((g) => ({ ...g, members: g.members.filter(has) })),
    ...doc.groups.filter((g) => !k.groups.some((x) => x.id === g.id)).map((g) => ({ ...g, members: g.members.filter((m) => !known.includes(m)) })),
  ].filter(least);
}
/** Whether bringing a scene back would change nothing. */
function stands(k: Kept): boolean {
  const before = take(), now = JSON.stringify(mixer());
  recallScene(k);
  const same = JSON.stringify(mixer()) === now;
  put(before);
  return same;
}

function commit(label: string, edit: () => void) {
  const before = take();
  edit();
  past.push({ label, snap: before });
  future = [];
}

function view(): StudioDoc {
  const end = Math.max(0, ...doc.tracks.flatMap((t) => t.clips.map((c) => c.start + c.length)));
  return {
    ...JSON.parse(JSON.stringify(doc)), scenes: doc.scenes.map((x) => ({ ...x, current: stands(kept[x.id]) })), end, canUndo: past.length > 0, canRedo: future.length > 0, dirty: saved !== past.length,
    history: [...past.map((p) => ({ label: p.label, done: true })), ...[...future].reverse().map((p) => ({ label: p.label, done: false }))],
  };
}

const find = (cid: string) => {
  for (const t of doc.tracks) {
    const c = t.clips.find((x) => x.id === cid);
    if (c && t.frozen) throw new Error(`${t.name} is frozen. Unfreeze it to change it`);
    if (c) return { t, c };
  }
  throw new Error(`there is no clip ${cid}`);
};

/** Take channels out of their groups; a group left with too few goes. */
const leave = (ids: string[], only?: "vca" | "link", keep?: string) => {
  for (const g of doc.groups) if ((!only || g.kind === only) && g.id !== keep) g.members = g.members.filter((m) => !ids.includes(m));
  doc.groups = doc.groups.filter((g) => g.members.length >= (g.kind === "link" ? 2 : 1));
};
/** Let go of a channel that keyed others: what it controlled is switched off, as in the host. */
const releaseKey = (gone: string) => {
  for (const { strip } of doc.tracks) if (strip) for (const p of [strip.gate, strip.comp, ...(strip.rack ?? [])]) if (p.key === gone) { p.key = null; p.enabled = false; }
};
const numbered = (base: string) => { let k = 1; while (doc.tracks.some((t) => t.name === `${base} ${k}`) || doc.groups.some((g) => g.name === `${base} ${k}`)) k++; return `${base} ${k}`; };

function applyOp(o: StudioOp) {
  switch (o.op) {
    case "split": {
      const { t, c } = find(o.clip);
      if (o.at <= c.start || o.at >= c.start + c.length) throw new Error("the cut has to fall inside the clip");
      const first = o.at - c.start;
      const right: StudioClip = { ...c, id: id("c"), start: o.at, offset: c.offset + first, length: c.length - first, fadeIn: 0, fadeOut: Math.min(c.fadeOut, c.length - first) };
      if (c.reversed) { right.offset = c.offset; c.offset += right.length; }
      c.length = first; c.fadeOut = 0; c.fadeIn = Math.min(c.fadeIn, first);
      t.clips.splice(t.clips.indexOf(c) + 1, 0, right);
      return "Split clip";
    }
    case "trim": {
      const { c } = find(o.clip);
      if (o.end <= o.start) throw new Error("a clip needs a length");
      const m = doc.media.find((x) => x.id === c.media)!;
      if (o.start < c.start - spare(c, m.frames).before) throw new Error("that is before the start of the audio");
      const off = c.reversed ? c.offset + c.start + c.length - o.end : c.offset + o.start - c.start;
      if (off < 0) throw new Error("that is past the end of the audio");
      if (off + (o.end - o.start) > m.frames) throw new Error("that is past the end of the audio");
      c.offset = off; c.start = o.start; c.length = o.end - o.start; c.fadeIn = Math.min(c.fadeIn, c.length); c.fadeOut = Math.min(c.fadeOut, c.length);
      return "Trim clip";
    }
    case "move": {
      const { t, c } = find(o.clip);
      const dest = o.track ? doc.tracks.find((x) => x.id === o.track) : t;
      if (!dest || dest.kind !== "audio") throw new Error("only audio tracks hold clips");
      t.clips.splice(t.clips.indexOf(c), 1);
      c.start = o.start;
      dest.clips.push(c);
      dest.clips.sort((a, b) => a.start - b.start);
      return "Move clip";
    }
    case "duplicate": {
      const { t, c } = find(o.clip);
      const dest = o.track ? doc.tracks.find((x) => x.id === o.track)! : t;
      dest.clips.push({ ...c, id: id("c"), start: o.at });
      dest.clips.sort((a, b) => a.start - b.start);
      return "Duplicate clip";
    }
    case "delete": { const { t, c } = find(o.clip); t.clips.splice(t.clips.indexOf(c), 1); return "Delete clip"; }
    case "gain": { find(o.clip).c.gainDb = Math.max(-150, Math.min(24, o.db)); return `Clip gain ${o.db >= 0 ? "+" : ""}${o.db.toFixed(1)} dB`; }
    case "fades": {
      const { c } = find(o.clip);
      if (o.fadeIn > c.length || o.fadeOut > c.length) throw new Error("a fade longer than the clip");
      c.fadeIn = o.fadeIn; c.fadeOut = o.fadeOut;
      return "Clip fades";
    }
    case "reverse": { const { c } = find(o.clip); if (c.reversed) delete c.reversed; else c.reversed = true; return "Reverse clip"; }
    case "freeze": {
      const t = doc.tracks.find((x) => x.id === o.id);
      if (!t?.clips.length) throw new Error("only a track with clips can be frozen");
      if (o.on) t.frozen = `f-${++n}`; else delete t.frozen;
      return `${o.on ? "Freeze" : "Unfreeze"} ${t.name}`;
    }
    case "mute": { find(o.clip).c.mute = o.mute; return o.mute ? "Mute clip" : "Unmute clip"; }
    case "crossfade": {
      const a = find(o.first), b = find(o.second);
      if (a.t !== b.t || a.c.start >= b.c.start) throw new Error("a crossfade needs two clips on one track, the earlier first");
      const end = a.c.start + a.c.length;
      let overlap = end > b.c.start ? Math.min(end, b.c.start + b.c.length) - b.c.start : 0;
      if (overlap === 0) {
        if (end !== b.c.start || o.length === 0) throw new Error("the clips do not touch");
        overlap = Math.min(o.length, b.c.length);
        a.c.length += overlap;
      }
      a.c.fadeOut = overlap; b.c.fadeIn = overlap;
      return "Crossfade";
    }
    case "addTrack": {
      const audio = doc.tracks.filter((t) => t.kind === "audio").length;
      doc.tracks.splice(audio, 0, { id: id("t"), name: o.name ?? `Track ${audio + 1}`, kind: "audio", channels: 2, gainDb: 0, pan: 0, mute: false, solo: false, colour: COLOURS[audio % COLOURS.length], output: null, sends: [], clips: [] });
      return "Add track";
    }
    case "setTrack": {
      const t = doc.tracks.find((x) => x.id === o.id);
      if (!t) throw new Error(`there is no track ${o.id}`);
      if (o.name !== undefined) t.name = o.name;
      // what is done to one is done to the channels linked with it; levels and pans move by the same amount
      const link = doc.groups.find((g) => g.kind === "link" && g.members.includes(t.id));
      const mates = (k: keyof StudioDoc["groups"][number]["links"]) => (link?.links[k] ? doc.tracks.filter((x) => link.members.includes(x.id)) : [t]);
      if (o.gainDb !== undefined) { const all = mates("level"); const by = Math.min(o.gainDb - t.gainDb, ...(all.length > 1 ? all.map((x) => Math.max(0, 6 - x.gainDb)) : [Infinity])); for (const x of all) x.gainDb = Math.max(-150, Math.round((x.gainDb + by) * 1e6) / 1e6); }
      if (o.pan !== undefined) { const all = mates("pan"); let by = o.pan - t.pan; for (const x of all) by = Math.max(-1 - x.pan, Math.min(1 - x.pan, by)); for (const x of all) x.pan = Math.round((x.pan + by) * 1e6) / 1e6; }
      if (o.mute !== undefined) for (const x of mates("mute")) x.mute = o.mute;
      if (o.solo !== undefined) for (const x of mates("solo")) if (x.kind === "audio") x.solo = o.solo;
      return o.name !== undefined ? "Rename track" : o.gainDb !== undefined ? "Track level" : o.pan !== undefined ? "Track pan" : o.mute !== undefined ? (o.mute ? "Mute track" : "Unmute track") : "Solo track";
    }
    case "setStrip": {
      const t = doc.tracks.find((x) => x.id === o.id);
      if (!t) throw new Error(`there is no track ${o.id}`);
      if (t.frozen) throw new Error(`${t.name} is frozen. Unfreeze it to change it`);
      const keys = [o.strip.gate.key, o.strip.comp.key, ...(o.strip.rack ?? []).map((x) => x.key)].filter((k) => !!k);
      if (keys.some((k) => !keySources(doc, t.id).some((x) => x.id === k))) throw new Error("the routing has a loop");
      t.strip = o.strip;
      doc.automation = doc.automation.filter((l) => l.target.track !== t.id || !l.target.param.startsWith("rack.") || laneRange(t, l.target.param));
      return "Channel strip";
    }
    case "setPlace": {
      const t = doc.tracks.find((x) => x.id === o.id);
      if (!t) throw new Error(`there is no track ${o.id}`);
      if (t.kind === "master") throw new Error("The master is where everything is heard, so it has no place in the room");
      const label = !t.place ? "Place in the room" : o.place ? "Move in the room" : "Take out of the room";
      if (o.place) t.place = o.place;
      else { delete t.place; doc.automation = doc.automation.filter((l) => l.target.track !== t.id || !l.target.param.startsWith("space.")); }
      return label;
    }
    case "setListener": doc.listener = o.listener; return "Move the listener";
    case "standingSave": {
      const list = (doc.standings ??= []), old = list.find((x) => x.id === o.id), kind = o.all ? "Room" : "Listener";
      if (o.id && !old) throw new Error("there is no such position");
      let k = 1;
      while (list.some((x) => x.name === `${kind} ${k}`)) k++;
      const places = Object.fromEntries(doc.tracks.filter((t) => o.all && t.place).map((t) => { const p = placeAt(doc, t, o.frame); return [t.id, [p.x, p.y, p.z] as [number, number, number]]; }));
      const x = { id: old?.id ?? id("v"), name: o.name || (old?.name ?? `${kind} ${k}`), listener: listenerAt(doc, o.frame), places };
      if (old) Object.assign(old, x); else list.push(x);
      return old ? "Update position" : "Keep position";
    }
    case "standingGo": {
      const x = doc.standings?.find((s) => s.id === o.id);
      if (!x) throw new Error("there is no such position");
      /** In its lane when it has one or glides; false when it is to be set. */
      const lead = (track: string, param: string, from: number, to: number) => {
        const old = doc.automation.find((l) => l.target.track === track && l.target.param === param && l.points.length)?.points;
        if (!old && !o.glide) return false;
        if (Math.abs(to - from) < 1e-9) return true;
        const end = o.frame + o.glide, new_ = o.glide ? [{ frame: o.frame, value: from, curve: "smooth" as const }] : o.frame ? [{ frame: o.frame - 1, value: from, curve: "step" as const }] : [];
        applyOp({ op: "lane", track, param, points: [...(old ?? []).filter((p) => p.frame < (new_[0]?.frame ?? 0)), ...new_, { frame: end, value: to, curve: "linear" as const }, ...(old ?? []).filter((p) => p.frame > end)] });
        return true;
      };
      const was = listenerAt(doc, o.frame), l = { ...was, ...doc.listener };
      for (const q of OF_LISTENER) {
        const k = q.name.slice(9) as "x", to = k === ("yaw" as string) ? was[k] + ((((x.listener[k] - was[k] + 180) % 360) + 360) % 360) - 180 : x.listener[k];
        if (!lead("master", q.name, was[k], to)) l[k] = x.listener[k];
      }
      doc.listener = l;
      for (const t of doc.tracks) {
        const to = x.places?.[t.id];
        if (!t.place || !to) continue;
        const at = placeAt(doc, t, o.frame), p = { ...t.place };
        (["x", "y", "z"] as const).forEach((k, i) => { if (!lead(t.id, `space.${k}`, at[k], to[i])) p[k] = to[i]; });
        t.place = p;
      }
      return `Go to ${x.name}`;
    }
    case "standingRename": {
      const x = doc.standings?.find((s) => s.id === o.id);
      if (!x) throw new Error("there is no such position");
      x.name = o.name;
      return "Rename position";
    }
    case "standingRemove": doc.standings = doc.standings?.filter((x) => x.id !== o.id); return "Delete position";
    case "removeTrack": {
      const i = doc.tracks.findIndex((x) => x.id === o.id && x.kind === "audio");
      if (i < 0) throw new Error("only audio tracks can be removed here");
      doc.tracks.splice(i, 1); leave([o.id]); releaseKey(o.id);
      doc.automation = doc.automation.filter((l) => l.target.track !== o.id);
      return "Delete track";
    }
    case "tempo": for (const m of doc.media) if (m.recipe) setPart(m, { ...m.recipe, bpm: o.bpm }); doc.tempo[0] = { frame: 0, bpm: o.bpm, numerator: o.numerator, denominator: o.denominator }; return "Change tempo";
    case "addBus": {
      const audio = doc.tracks.filter((t) => t.kind === "audio").length;
      const buses = doc.tracks.filter((t) => t.kind === "bus").length;
      doc.tracks.splice(audio + buses, 0, { id: id("b"), name: o.name ?? (o.fx ? freeName(doc, { reverb: "Reverb", delay: "Delay", parallel: "Parallel" }[o.fx]) : `Bus ${buses + 1}`), strip: busStrip(o.fx), kind: "bus", channels: 2, gainDb: 0, pan: 0, mute: false, solo: false, colour: COLOURS[(buses + 4) % COLOURS.length], output: null, sends: [], clips: [] });
      return "Add bus";
    }
    case "removeBus": {
      const i = doc.tracks.findIndex((x) => x.id === o.id && x.kind === "bus");
      if (i < 0) throw new Error("that is not a bus");
      for (const t of doc.tracks) { if (t.output === o.id) t.output = null; t.sends = t.sends.filter((s) => s.target !== o.id); }
      doc.automation = doc.automation.filter((l) => l.target.track !== o.id && l.target.param !== `send.${o.id}`);
      for (const t of doc.tracks) if (t.folder === o.id) t.folder = null;
      doc.tracks.splice(i, 1); leave([o.id]); releaseKey(o.id);
      return "Delete bus";
    }
    case "setRoute": {
      const t = doc.tracks.find((x) => x.id === o.id);
      if (!t || t.kind === "master") throw new Error("the master has nowhere to go");
      if (o.output !== null && doc.tracks.find((x) => x.id === o.output)?.kind !== "bus") throw new Error("a track can only go to a bus or the master");
      if (o.output !== null && !busesFor(doc, t.id).some((b) => b.id === o.output)) throw new Error(`that would make a routing loop: ${t.name} would feed back into itself`);
      t.output = o.output;
      return "Change output";
    }
    case "setSend": {
      const t = doc.tracks.find((x) => x.id === o.id);
      if (!t) throw new Error(`there is no track ${o.id}`);
      if (doc.tracks.find((x) => x.id === o.target)?.kind !== "bus") throw new Error("a send goes to a bus");
      if (!busesFor(doc, t.id).some((b) => b.id === o.target)) throw new Error(`that would make a routing loop: ${t.name} would feed back into itself`);
      const s = t.sends.find((x) => x.target === o.target);
      if (s) { if (o.gainDb !== undefined) s.gainDb = Math.max(-150, Math.min(24, o.gainDb)); if (o.preFader !== undefined) s.preFader = o.preFader; }
      else t.sends.push({ target: o.target, gainDb: o.gainDb ?? -6, preFader: o.preFader ?? false });
      return o.gainDb !== undefined ? "Send level" : "Send";
    }
    case "removeSend": {
      const t = doc.tracks.find((x) => x.id === o.id);
      if (!t) throw new Error(`there is no track ${o.id}`);
      t.sends = t.sends.filter((x) => x.target !== o.target);
      doc.automation = doc.automation.filter((l) => l.target.track !== o.id || l.target.param !== `send.${o.target}`);
      return "Remove send";
    }
    case "lane": {
      const t = doc.tracks.find((x) => x.id === o.track);
      if (!t) throw new Error(`there is no track ${o.track}`);
      const range = laneRange(t, o.param);
      if (!range) throw new Error(o.param.startsWith("send.") ? `${t.name} has no send to ${o.param.slice(5)}` : `${o.param} cannot be automated`);
      const pts = [...o.points].sort((a, b) => a.frame - b.frame).filter((p, i, all) => i === 0 || p.frame !== all[i - 1].frame)
        .map((p) => ({ ...p, value: o.param === "mute" ? (p.value >= 0.5 ? 1 : 0) : Math.max(range[0], Math.min(range[1], p.value)) }));
      const i = doc.automation.findIndex((l) => l.target.track === o.track && l.target.param === o.param);
      if (pts.length === 0) { if (i >= 0) doc.automation.splice(i, 1); }
      else if (i >= 0) doc.automation[i].points = pts;
      else doc.automation.push({ target: { track: o.track, param: o.param }, points: pts });
      return "Automation";
    }
    case "lanes": for (const l of o.lanes) applyOp({ op: "lane", ...l }); return "Record automation";
    case "addMarker": {
      let k = 1; while (doc.markers.some((m) => m.id === `k-${k}`)) k++;
      doc.markers.push({ id: `k-${k}`, name: o.name ?? `${o.end ? "Region" : "Marker"} ${doc.markers.filter((m) => !m.end === !o.end).length + 1}`, frame: o.frame, end: o.end ?? undefined });
      doc.markers.sort((a, b) => a.frame - b.frame);
      return o.end ? "Add region" : "Add marker";
    }
    case "moveMarker": {
      const m = doc.markers.find((x) => x.id === o.id);
      if (!m) throw new Error("there is no such marker");
      if (m.end != null) m.end = o.end ?? o.frame + (m.end - m.frame);
      m.frame = o.frame; doc.markers.sort((a, b) => a.frame - b.frame);
      return "Move marker";
    }
    case "renameMarker": {
      const m = doc.markers.find((x) => x.id === o.id);
      if (!m) throw new Error("there is no such marker");
      m.name = o.name;
      return "Rename marker";
    }
    case "removeMarker": doc.markers = doc.markers.filter((m) => m.id !== o.id); return "Delete marker";
    case "colour": {
      const t = doc.tracks.find((x) => x.id === o.id);
      if (!t) throw new Error(`there is no track ${o.id}`);
      if (o.colour !== null && !/^#[0-9a-fA-F]{6}$/.test(o.colour)) throw new Error("a colour is written #rrggbb");
      t.colour = o.colour ? o.colour.toLowerCase() : null;
      return "Track colour";
    }
    case "folder": {
      const t = doc.tracks.find((x) => x.id === o.id);
      if (!t || t.kind === "master") throw new Error("the master has no folder");
      if (o.folder !== null && (o.folder === o.id || doc.tracks.find((x) => x.id === o.folder)?.kind !== "bus")) throw new Error("a folder is a bus");
      t.folder = o.folder;
      return "Change folder";
    }
    case "groupNew": {
      const members = doc.tracks.filter((t) => o.tracks.includes(t.id));
      if (members.some((t) => t.kind === "master")) throw new Error("the master cannot be in a group");
      if (members.length < (o.kind === "link" ? 2 : 1)) throw new Error(o.kind === "link" ? "pick at least two channels to group" : "pick a channel to group");
      if (o.kind === "bus") {
        const buses = doc.tracks.filter((t) => t.kind === "bus").length;
        const out = members[0].output, bus = id("b");
        doc.tracks.splice(doc.tracks.length - 1, 0, { id: bus, name: o.name ?? numbered("Group"), kind: "bus", channels: 2, gainDb: 0, pan: 0, mute: false, solo: false, colour: COLOURS[(buses + 4) % COLOURS.length], output: members.every((t) => t.output === out) ? out : null, sends: [], clips: [] });
        for (const t of members) { t.output = bus; if (t.kind === "audio") t.folder = bus; }
        return "Group tracks";
      }
      const ids = members.map((t) => t.id);
      if (o.kind === "link") leave(ids, "link");
      doc.groups.push({ id: id("g"), name: o.name ?? numbered(o.kind === "vca" ? "VCA" : "Link"), kind: o.kind, colour: COLOURS[(doc.groups.length + 2) % COLOURS.length], members: ids, gainDb: 0, mute: false, solo: false, links: { level: true, pan: false, mute: true, solo: true, strip: true } });
      return o.kind === "vca" ? "Add VCA" : "Link channels";
    }
    case "groupSet": {
      const g = doc.groups.find((x) => x.id === o.id);
      if (!g) throw new Error(`there is no group ${o.id}`);
      if (o.members && o.members.length < (g.kind === "link" ? 2 : 1)) throw new Error(`group ${g.id} has too few members`);
      const { op: _op, id: _id, ...patch } = o;
      Object.assign(g, patch);
      if (o.members && g.kind === "link") leave(o.members, "link", g.id);
      return g.kind === "vca" ? "Change VCA" : "Change Link";
    }
    case "groupRemove": {
      const g = doc.groups.find((x) => x.id === o.id);
      if (!g) throw new Error(`there is no group ${o.id}`);
      if (g.kind === "vca") for (const t of doc.tracks) if (g.members.includes(t.id)) { t.gainDb = Math.max(-150, Math.min(24, t.gainDb + g.gainDb)); t.mute ||= g.mute; }
      doc.groups = doc.groups.filter((x) => x !== g);
      return "Ungroup";
    }
    case "sceneSave": {
      const old = doc.scenes.find((x) => x.id === o.id);
      if (o.id && !old) throw new Error("there is no such scene");
      let k = 1;
      while (doc.scenes.some((x) => x.name === `Scene ${k}`)) k++;
      const x = old ?? { id: id("s"), name: o.name || `Scene ${k}`, current: true };
      if (!old) doc.scenes.push(x);
      kept[x.id] = mixer();
      return old ? "Update scene" : "Keep scene";
    }
    case "sceneRecall": {
      const x = doc.scenes.find((s) => s.id === o.id);
      if (!x) throw new Error("there is no such scene");
      if (stands(kept[x.id])) return "";
      recallScene(kept[x.id]);
      return `Recall ${x.name}`;
    }
    case "sceneRename": {
      const x = doc.scenes.find((s) => s.id === o.id);
      if (!x) throw new Error("there is no such scene");
      x.name = o.name;
      return "Rename scene";
    }
    case "sceneRemove": doc.scenes = doc.scenes.filter((x) => x.id !== o.id); return "Delete scene";
    case "notes": doc.notes = o.text; return "Edit notes";
    case "playlistNew": {
      const t = doc.tracks.find((x) => x.id === o.track && x.kind === "audio");
      if (!t) throw new Error("playlists belong to audio tracks");
      const mine = doc.playlists.filter((p) => p.track === o.track);
      if (mine.length === 0) doc.playlists.push({ id: id("pl"), track: o.track, name: "Playlist 1", clips: [], active: true });
      for (const p of doc.playlists.filter((p) => p.track === o.track && p.active)) { p.clips = t.clips.map((c) => ({ ...c, id: id("c") })); p.active = false; }
      doc.playlists.push({ id: id("pl"), track: o.track, name: o.name ?? `Playlist ${doc.playlists.filter((p) => p.track === o.track).length + 1}`, clips: [], active: true });
      return "New playlist";
    }
    case "comp": {
      const t = doc.tracks.find((x) => x.id === o.track && x.kind === "audio");
      const from = doc.playlists.find((p) => p.id === o.from && p.track === o.track);
      if (!t || !from) throw new Error("there is no such version");
      if (from.active) throw new Error("the track is already playing that version");
      const playing = doc.playlists.find((p) => p.track === t.id && p.active);
      const next = laid(t.clips, from.clips, o.start, o.end);
      if (playing && !playing.name.startsWith("Comp")) {
        playing.clips = t.clips; playing.active = false;
        doc.playlists.push({ id: id("pl"), track: t.id, name: `Comp ${doc.playlists.filter((p) => p.track === t.id && p.name.startsWith("Comp")).length + 1}`, clips: [], active: true });
      }
      t.clips = next;
      return `Use ${from.name}`;
    }
    case "playlistSwitch": {
      const t = doc.tracks.find((x) => x.id === o.track && x.kind === "audio");
      const target = doc.playlists.find((p) => p.id === o.id && p.track === o.track);
      if (!t || !target) throw new Error("there is no such playlist");
      if (target.active) return "Switch playlist";
      for (const p of doc.playlists.filter((p) => p.track === o.track)) {
        if (p.active) { p.clips = t.clips; p.active = false; }
      }
      t.clips = target.clips; target.clips = []; target.active = true;
      return "Switch playlist";
    }
    case "playlistDelete": {
      const target = doc.playlists.find((p) => p.id === o.id && p.track === o.track);
      if (!target) throw new Error("there is no such playlist");
      if (target.active) throw new Error("switch to another version before deleting this one");
      doc.playlists = doc.playlists.filter((p) => p.id !== o.id);
      if (doc.playlists.filter((p) => p.track === o.track).length === 1) doc.playlists = doc.playlists.filter((p) => p.track !== o.track);
      return "Delete playlist";
    }
  }
}

/** Give a piece of audio a part; clips that played all of it still do. */
function setPart(m: StudioDoc["media"][number], recipe: Recipe) {
  const was = m.frames;
  m.recipe = recipe;
  m.frames = Math.round((patternSecs(recipe) + 0.4) * RATE);
  for (const c of [...doc.tracks, ...doc.playlists].flatMap((t) => t.clips)) if (c.media === m.id) { c.length = c.offset === 0 && c.length === was ? m.frames : Math.min(c.length, m.frames - Math.min(c.offset, m.frames - 1)); c.offset = Math.min(c.offset, m.frames - c.length); }
}

/** The peaks of a part: a hit for each of its notes. */
function partPeaks(r: Recipe, from: number, to: number, buckets: number): number[] {
  const step = 60 / (r.bpm * r.pattern.perBeat), whole = r.pattern.steps * step;
  const on = Array.from({ length: Math.min(r.pattern.repeats, 64) }, (_, k) => r.pattern.notes.map((x) => ({ at: k * whole + x.step * step, len: x.length * step, v: x.velocity }))).flat();
  return Array.from({ length: buckets }, (_, b) => {
    const t = (from + ((b + 0.5) * (to - from)) / buckets) / RATE;
    const a = Math.min(0.95, on.reduce((m, x) => Math.max(m, t >= x.at ? x.v * 0.8 * Math.exp(-Math.max(0, t - x.at - x.len * 0.5) * 9) : 0), 0));
    return [-a, a * 0.96];
  }).flat();
}

/** A made-up tone, the same each time for the same sound. */
function tone(of: ToneSubject, other: ToneSubject | null, side: boolean): Tone {
  const nameOf = (s: ToneSubject) => (s.kind === "file" ? name(s.path) : doc.tracks.find((t) => t.id === s.id)?.name ?? "");
  const centres = Array.from({ length: 120 }, (_, i) => 20 * 2 ** ((i + 0.5) / 12));
  const levels = (s: ToneSubject) => { const h = hash(nameOf(s)) % 97; return centres.map((f, i) => -34 - 3.6 * Math.max(0, Math.log2(f / 110)) - 5 * Math.max(0, Math.log2(70 / f)) + 3 * Math.sin(i * 0.17 + h) + 2 * Math.sin(i * 0.61 + h * 2) - (side ? 12 : 0)); };
  const a = levels(of);
  return {
    name: nameOf(of), centres, levels: a, alike: centres.map((f, i) => Math.max(-0.4, Math.min(1, 1.05 - Math.log2(f / 40) * 0.11 + 0.12 * Math.sin(i * 0.5)))),
    peaks: [{ hz: 98, db: -28.4, over: 9.1 }, { hz: 440.2, db: -36.9, over: 7.4 }, { hz: 3140, db: -47.2, over: 6.2 }],
    moves: [{ what: "rumble", hz: 42, gainDb: 0, q: 0.7 }, { what: "tooMuch", hz: 310, gainDb: -3.2, q: 1.1 }, { what: "ring", hz: 3140, gainDb: -5, q: 8 }],
    other: other && { name: nameOf(other), levels: levels(other), toMatch: Array.from({ length: 31 }, (_, i) => Math.round(50 * Math.sin(i * 0.35 + (hash(nameOf(other)) % 7))) / 10), hides: [{ fromHz: 180, toHz: 420, share: 0.62, over: 11 }], hidden: [{ fromHz: 2400, toHz: 3900, share: 0.31, over: 8 }] },
  };
}

/** Peaks for a synthetic file: a phrase-like envelope with bursts, from a seed per file. */
function peaks(media: string, from: number, to: number, buckets: number): number[] {
  const part = doc.media.find((m) => m.id === media)?.recipe;
  if (part) return partPeaks(part, from, to, buckets);
  const seed = seeds.get(media) ?? hash(media);
  const out: number[] = [];
  const span = (to - from) / buckets;
  for (let b = 0; b < buckets; b++) {
    const t = (from + (b + 0.5) * span) / RATE;
    const env = 0.25 + 0.55 * Math.abs(Math.sin(t * 0.37 + seed)) * (0.6 + 0.4 * Math.sin(t * 2.3 + seed * 0.7)) + 0.12 * Math.sin(t * 9.1 + seed);
    const a = Math.min(0.95, Math.max(0.02, env)) * (0.8 + 0.2 * Math.sin(t * 53 + seed));
    out.push(-a * (0.85 + 0.15 * Math.sin(t * 31)), a);
  }
  return out;
}

/** The part of a clip between two frames, under a new id. */
function partOf(c: StudioClip, a: number, b: number): StudioClip[] {
  const s = Math.max(a, c.start), e = Math.min(b, c.start + c.length);
  return e > s ? [{ ...c, id: id("c"), start: s, length: e - s, offset: c.offset + (c.reversed ? c.start + c.length - e : s - c.start), fadeIn: s === c.start ? c.fadeIn : 0, fadeOut: e === c.start + c.length ? c.fadeOut : 0 }] : [];
}
/** `onto` with what `from` holds in a range in place of its own there. */
const laid = (onto: StudioClip[], from: StudioClip[], a: number, b: number) =>
  [...onto.flatMap((c) => [...partOf(c, 0, a), ...partOf(c, b, Infinity)]), ...from.flatMap((c) => partOf(c, a, b))].sort((x, y) => x.start - y.start);

/** The simulated recording in progress. */
let delay0: number | null = null;
let ears0 = 0;
let take0: { at: number; started: number; arms: { track: string | null }[]; shape: RecordShape | null } | null = null;

function recordStatus() {
  const t = performance.now() / 1000;
  const r = take0!;
  return {
    at: r.at,
    frames: Math.round(((performance.now() - r.started) / 1000) * RATE),
    takes: r.arms.map((arm, i) => ({ track: arm.track, peak: 0.1 + 0.6 * Math.abs(Math.sin(t * 2 + i)), dropped: 0, silentMs: 0, error: null })),
  };
}

export function studioMock(cmd: string, a: Record<string, unknown>): unknown {
  switch (cmd) {
    case "studio_state": return view();
    case "record_inputs": return [
      { id: "demo-mic", name: "Microphone (demo)", channels: 2, isDefault: true },
      { id: "demo-interface", name: "Audio interface (demo)", channels: 8, isDefault: false },
    ];
    case "monitor_set": ears0 = (a.ears as unknown[]).length; return undefined;
    case "monitor_status": return ears0 ? { latencyMs: 31.4, cut: false, stale: false, error: null } : null;
    case "record_delay": return delay0;
    case "record_measure": delay0 = 25.8; return { delayMs: 25.8, spreadMs: 1.2, heard: 10 };
    case "record_start": {
      take0 = { at: Number(a.at), started: performance.now(), arms: a.arms as { track: string | null }[], shape: (a.shape as RecordShape | null) ?? null };
      return recordStatus();
    }
    case "record_status": return take0 ? recordStatus() : null;
    case "record_recover": return null;
    case "record_stop": {
      if (!take0) throw new Error("nothing is recording");
      const { at, arms, shape } = take0;
      const length = recordStatus().frames;
      take0 = null;
      commit("Record", () => {
        for (const arm of arms) {
          const track = doc.tracks.find((t) => t.id === arm.track);
          if (!track || length === 0) continue;
          const mid = id("m");
          seeds.set(mid, hash(mid) % 1000);
          doc.media.push({ id: mid, path: `C:\\Demo\\${track.name} take.wav`, sampleRate: RATE, channels: 2, frames: length });
          const all: StudioClip = { id: id("c"), media: mid, start: at, offset: 0, length, gainDb: 0, fadeIn: 0, fadeOut: 0, mute: false };
          if (!shape) { track.clips.push(all); continue; }
          const { start, end } = shape, round = end - start;
          const rounds = shape.kind === "punch" ? 1 : Math.max(1, Math.floor(length / round) + (length % round >= RATE / 2 ? 1 : 0));
          const pass = (k: number) => laid(track.clips, [{ ...all, start: at - k * round }], start, Math.min(end, at + length - k * round));
          if (rounds === 1) { track.clips = pass(0); continue; }
          const mine = () => doc.playlists.filter((p) => p.track === track.id);
          if (!mine().length && track.clips.length) doc.playlists.push({ id: id("pl"), track: track.id, name: "Original", clips: track.clips, active: false });
          for (const p of mine()) if (p.active) { p.clips = track.clips; p.active = false; }
          const had = mine().filter((p) => p.name.startsWith("Take ")).length, on = Math.max(1, Math.floor(length / round)) - 1;
          const made = Array.from({ length: rounds }, (_, k) => pass(k));
          made.forEach((clips, k) => doc.playlists.push({ id: id("pl"), track: track.id, name: `Take ${had + k + 1}`, clips: k === on ? [] : clips, active: k === on }));
          track.clips = made[on];
        }
      });
      return { studio: view(), warnings: [] };
    }
    case "studio_import": {
      const paths = a.paths as string[];
      let at = typeof a.at === "number" ? a.at : 0;
      const onto = doc.tracks.find((t) => t.id === a.track && t.kind === "audio" && !t.frozen);
      commit(paths.length === 1 ? `Import ${name(paths[0])}` : `Import ${paths.length} files`, () => {
        for (const p of paths) {
          const mid = id("m");
          const frames = RATE * (45 + (hash(p) % 120));
          seeds.set(mid, hash(p) % 1000);
          doc.media.push({ id: mid, path: p, sampleRate: RATE, channels: 2, frames });
          if (onto) { onto.clips.push({ id: id("c"), media: mid, start: at, offset: 0, length: frames, gainDb: 0, fadeIn: 0, fadeOut: 0, mute: false }); at += frames; continue; }
          const audio = doc.tracks.filter((t) => t.kind === "audio").length;
          doc.tracks.splice(audio, 0, { id: id("t"), name: name(p), kind: "audio", channels: 2, gainDb: 0, pan: 0, mute: false, solo: false, colour: COLOURS[audio % COLOURS.length], output: null, sends: [], clips: [{ id: id("c"), media: mid, start: at, offset: 0, length: frames, gainDb: 0, fadeIn: 0, fadeOut: 0, mute: false }] });
        }
      });
      return view();
    }
    case "studio_ride": return null;
    case "studio_part": {
      const e = a.edit as { clip?: string; alone?: boolean; track?: string; at?: number; recipe: Recipe };
      const recipe: Recipe = { ...JSON.parse(JSON.stringify(e.recipe)), bpm: doc.tempo[0].bpm };
      let clip = e.clip ?? "";
      if (e.clip) {
        const { c } = find(e.clip);
        const old = doc.media.find((m) => m.id === c.media);
        if (!old?.recipe) throw new Error("that clip plays a recording and not a part");
        if (JSON.stringify(old.recipe) === JSON.stringify(recipe)) return { studio: view(), clip };
        commit("Change part", () => {
          if (e.alone && doc.tracks.some((t) => t.clips.some((x) => x.media === old.id && x.id !== c.id))) {
            const m = { ...old, id: id("part") }, now = findClip(doc, c.id)!.clip;
            doc.media.push(m); now.media = m.id; setPart(m, recipe);
          } else setPart(doc.media.find((m) => m.id === old.id)!, recipe);
        });
      } else commit("Add part", () => {
        const m = { id: id("part"), path: "", sampleRate: RATE, channels: 2, frames: 0 };
        doc.media.push(m); setPart(m, recipe);
        const c: StudioClip = { id: id("c"), media: m.id, start: e.at ?? 0, offset: 0, length: m.frames, gainDb: 0, fadeIn: 0, fadeOut: 0, mute: false };
        clip = c.id;
        const on = doc.tracks.find((t) => t.id === e.track && t.kind === "audio"), audio = doc.tracks.filter((t) => t.kind === "audio").length;
        if (on) on.clips.push(c);
        else doc.tracks.splice(audio, 0, { id: id("t"), name: recipe.name || `Track ${audio + 1}`, kind: "audio", channels: 2, gainDb: 0, pan: 0, mute: false, solo: false, colour: COLOURS[audio % COLOURS.length], output: null, sends: [], clips: [c] });
      });
      return { studio: view(), clip };
    }
    case "studio_bounce": {
      const t = doc.tracks.find((x) => x.id === a.id);
      if (!t || t.kind === "master") throw new Error("The master is bounced with Export");
      commit(`Bounce ${t.name}`, () => {
        const s = doc.tracks.find((x) => x.id === t.id)!, mid = id("m"), start = Math.min(...s.clips.map((c) => c.start)), length = Math.max(...s.clips.map((c) => c.start + c.length)) - start;
        doc.media.push({ id: mid, path: `C:\\Demo\\${s.name} bounce 1.wav`, sampleRate: RATE, channels: 2, frames: length });
        doc.tracks.splice(doc.tracks.indexOf(s) + 1, 0, { ...s, id: id("t"), name: `${s.name} bounce`, strip: undefined, frozen: undefined, clips: [{ id: id("c"), media: mid, start, offset: 0, length, gainDb: 0, fadeIn: 0, fadeOut: 0, mute: false }] });
        s.mute = true;
      });
      return view();
    }
    case "studio_tone": return tone(a.of as ToneSubject, a.other as ToneSubject | null, a.part === "side");
    case "audition": { const w = a.what as { kind: string; recipe?: Recipe } | null; return !w ? 0 : w.kind === "file" ? 45 : w.kind === "note" ? 1 : patternSecs(w.recipe!) + 0.4; }
    case "studio_load_into": {
      const x = doc.tracks.find((t) => t.id === a.track)?.strip?.rack?.find((e) => e.id === a.insert);
      if (!x) throw new Error("that effect is no longer on the channel");
      const p = String(a.path);
      commit(`Impulse response ${name(p)}`, () => { const mid = id("m"); doc.media.push({ id: mid, path: p, sampleRate: RATE, channels: 2, frames: RATE * 3 }); x.media = mid; });
      return view();
    }
    case "studio_do": {
      const o = a.op as StudioOp;
      const before = take();
      let label = "";
      try { label = applyOp(o); } catch (e) { put(before); throw e; }
      if (!label) return view();
      past.push({ label, snap: before }); future = [];
      return view();
    }
    case "studio_set_loop": { const r = a.range as [number, number] | null; doc.loopRange = r && r[1] > r[0] ? [r[0], r[1]] : null; return view(); }
    case "studio_undo": { const p = past.pop(); if (p) { future.push({ label: p.label, snap: take() }); put(p.snap); } return view(); }
    case "studio_redo": { const f = future.pop(); if (f) { past.push({ label: f.label, snap: take() }); put(f.snap); } return view(); }
    case "studio_recovery_pending": return null;
    case "studio_recovery_resolve": return view();
    case "studio_levels": {
      const t = performance.now() / 1000;
      const out: Record<string, number> = {};
      doc.tracks.forEach((tr, i) => { if (!tr.mute) out[tr.id] = Math.min(0.95, 0.12 + 0.5 * Math.abs(Math.sin(t * (1.3 + i * 0.37)) * Math.sin(t * 0.7 + i))); });
      out.master = 0.8 * Math.abs(Math.sin(t * 1.1)) + 0.1;
      for (const [id, v] of Object.entries(out)) { out[`${id}:l`] = v; out[`${id}:r`] = v * 0.8; }
      for (const { id, strip } of doc.tracks) {
        for (const x of strip?.rack ?? []) if (x.enabled) out[`${id}:rack.${x.id}`] = effectOf(x.kind).group === "Dynamics" ? 6.5 : 0;
        if (strip?.gate.enabled) out[`${id}:gate`] = 12.5; if (strip?.comp.enabled) out[`${id}:gr`] = 12.5; }
      return out;
    }
    case "studio_waveform": return peaks(String(a.media), Number(a.from), Number(a.to), Number(a.buckets));
    case "studio_new": doc = fresh(); past = []; future = []; saved = 0; return view();
    case "project_save": doc.path = String(a.path); doc.name = name(String(a.path)).replace(/\.(vyom|vydsession)$/, ""); saved = past.length; return view();
    case "project_keep": return JSON.stringify(doc);
    case "project_open": doc = { ...(JSON.parse(String(a.kept)) as StudioDoc), path: String(a.path) }; past = []; future = []; saved = 0; return view();
    case "studio_prepare": {
      const v = view();
      return { path: "Timeline", name: v.name, codec: "Timeline", sampleRate: RATE, channels: 2, layout: "stereo", bits: null, durationSecs: v.end / RATE, outputRate: RATE, outputLayout: "stereo" };
    }
    default: return undefined;
  }
}

const name = (p: string) => (p.split(/[\\/]/).pop() ?? p).replace(/\.[^.]+$/, "");

/** For tests: start from an empty session. */
export function studioMockReset() { doc = fresh(); past = []; future = []; saved = 0; n = 0; }
