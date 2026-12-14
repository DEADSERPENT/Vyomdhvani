// The listener's head. The geometry is a real 3D head scan (Lee Perry-Smith, "Infinite", CC BY 3.0,
// www.triplegangers.com) prepared with tools/head/make_head_asset.py: cropped to head and neck, scaled
// to real size, origin at ear level, face toward -z. This file reads that GLB and turns it into what
// the listening field draws: horizontal contour lines (like a scan) and a cloud of surface points.
// Everything here is pure, so it is tested against the real asset.

import { seeded, type Vec3Tuple } from "./sceneGeometry";

export interface Mesh {
  /** xyz triples, metres. */
  positions: Float32Array;
  /** Triangle corner indices, three per triangle. */
  indices: Uint32Array;
}

const GLB_MAGIC = 0x46546c67; // "glTF"
const CHUNK_JSON = 0x4e4f534a;
const CHUNK_BIN = 0x004e4942;

interface Accessor { bufferView: number; byteOffset?: number; componentType: number; count: number; type: string }
interface BufferView { byteOffset?: number; byteLength: number; byteStride?: number }
interface Gltf {
  accessors: Accessor[];
  bufferViews: BufferView[];
  meshes: { primitives: { attributes: { POSITION: number }; indices?: number }[] }[];
  nodes?: { matrix?: number[]; rotation?: number[]; scale?: number[]; translation?: number[] }[];
}

/** Read the first mesh primitive of a binary glTF (.glb). Throws a readable error for anything else. */
export function parseGlb(buffer: ArrayBuffer): Mesh {
  if (buffer.byteLength < 28) throw new Error("The head model file is too small to be a GLB.");
  const view = new DataView(buffer);
  if (view.getUint32(0, true) !== GLB_MAGIC) throw new Error("The head model is not a GLB file.");
  if (view.getUint32(4, true) !== 2) throw new Error("The head model is not glTF version 2.");
  if (view.getUint32(8, true) > buffer.byteLength) throw new Error("The head model file is truncated.");

  let json: Gltf | null = null;
  let bin: { start: number; length: number } | null = null;
  for (let o = 12; o + 8 <= buffer.byteLength; ) {
    const length = view.getUint32(o, true);
    const type = view.getUint32(o + 4, true);
    const start = o + 8;
    if (start + length > buffer.byteLength) throw new Error("The head model file is truncated.");
    if (type === CHUNK_JSON) json = JSON.parse(new TextDecoder().decode(new Uint8Array(buffer, start, length))) as Gltf;
    else if (type === CHUNK_BIN && !bin) bin = { start, length };
    o = start + length + ((4 - (length % 4)) % 4);
  }
  if (!json || !bin) throw new Error("The head model has no mesh data.");

  const prim = json.meshes?.[0]?.primitives?.[0];
  if (!prim || prim.indices === undefined) throw new Error("The head model has no indexed triangle mesh.");
  for (const n of json.nodes ?? []) {
    const moved = n.matrix || (n.rotation && n.rotation.some((v, i) => v !== [0, 0, 0, 1][i])) || (n.scale && n.scale.some((v) => v !== 1)) || (n.translation && n.translation.some((v) => v !== 0));
    if (moved) throw new Error("The head model has a node transform; export it with transforms applied.");
  }

  const read = (accessorIndex: number): { acc: Accessor; view: DataView; stride: number; base: number } => {
    const acc = json!.accessors[accessorIndex];
    const bv = json!.bufferViews[acc.bufferView];
    const base = bin!.start + (bv.byteOffset ?? 0) + (acc.byteOffset ?? 0);
    return { acc, view, stride: bv.byteStride ?? 0, base };
  };

  const pos = read(prim.attributes.POSITION);
  if (pos.acc.componentType !== 5126 || pos.acc.type !== "VEC3") throw new Error("The head model positions are not float vec3.");
  const positions = new Float32Array(pos.acc.count * 3);
  const pStride = pos.stride || 12;
  for (let i = 0; i < pos.acc.count; i++) {
    for (let k = 0; k < 3; k++) {
      const v = pos.view.getFloat32(pos.base + i * pStride + k * 4, true);
      if (!Number.isFinite(v)) throw new Error("The head model contains a non-finite vertex.");
      positions[i * 3 + k] = v;
    }
  }

  const idx = read(prim.indices);
  const size = idx.acc.componentType === 5125 ? 4 : idx.acc.componentType === 5123 ? 2 : idx.acc.componentType === 5121 ? 1 : 0;
  if (!size || idx.acc.type !== "SCALAR" || idx.acc.count % 3 !== 0) throw new Error("The head model indices are not a triangle list.");
  const indices = new Uint32Array(idx.acc.count);
  for (let i = 0; i < idx.acc.count; i++) {
    const o = idx.base + i * (idx.stride || size);
    const v = size === 4 ? idx.view.getUint32(o, true) : size === 2 ? idx.view.getUint16(o, true) : idx.view.getUint8(o);
    if (v >= pos.acc.count) throw new Error("The head model has an index outside its vertex list.");
    indices[i] = v;
  }
  return { positions, indices };
}

/**
 * Horizontal contour lines: where each plane y = y0 + k*dy cuts the surface, as line segments
 * (6 floats each: two xyz points). Every triangle that spans a level contributes one segment.
 */
export function sliceContours(mesh: Mesh, y0: number, dy: number, levels: number): Float32Array {
  const { positions: p, indices: ix } = mesh;
  const out: number[] = [];
  const point = (a: number, b: number, y: number): Vec3Tuple => {
    const ya = p[a * 3 + 1], yb = p[b * 3 + 1];
    const t = yb === ya ? 0 : (y - ya) / (yb - ya);
    return [p[a * 3] + (p[b * 3] - p[a * 3]) * t, y, p[a * 3 + 2] + (p[b * 3 + 2] - p[a * 3 + 2]) * t];
  };
  for (let t = 0; t < ix.length; t += 3) {
    const a = ix[t], b = ix[t + 1], c = ix[t + 2];
    const ya = p[a * 3 + 1], yb = p[b * 3 + 1], yc = p[c * 3 + 1];
    const lo = Math.min(ya, yb, yc), hi = Math.max(ya, yb, yc);
    const kFirst = Math.max(0, Math.ceil((lo - y0) / dy)), kLast = Math.min(levels - 1, Math.floor((hi - y0) / dy));
    for (let k = kFirst; k <= kLast; k++) {
      const y = y0 + k * dy;
      // classify corners against the plane; a level passing exactly through a vertex is nudged up
      const s = (v: number) => (v >= y ? 1 : 0);
      const sa = s(ya), sb = s(yb), sc = s(yc);
      if (sa === sb && sb === sc) continue;
      const pts: Vec3Tuple[] = [];
      if (sa !== sb) pts.push(point(a, b, y));
      if (sb !== sc) pts.push(point(b, c, y));
      if (sc !== sa) pts.push(point(c, a, y));
      if (pts.length === 2) out.push(...pts[0], ...pts[1]);
    }
  }
  return Float32Array.from(out);
}

/** `count` points spread over the surface, with each triangle chosen in proportion to its area. */
export function sampleSurface(mesh: Mesh, count: number, seed = 5): Float32Array {
  const { positions: p, indices: ix } = mesh;
  const tris = ix.length / 3;
  const cumulative = new Float64Array(tris);
  let total = 0;
  for (let t = 0; t < tris; t++) {
    const a = ix[t * 3] * 3, b = ix[t * 3 + 1] * 3, c = ix[t * 3 + 2] * 3;
    const ux = p[b] - p[a], uy = p[b + 1] - p[a + 1], uz = p[b + 2] - p[a + 2];
    const vx = p[c] - p[a], vy = p[c + 1] - p[a + 1], vz = p[c + 2] - p[a + 2];
    total += 0.5 * Math.hypot(uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx);
    cumulative[t] = total;
  }
  const rnd = seeded(seed);
  const out = new Float32Array(count * 3);
  for (let i = 0; i < count; i++) {
    const target = rnd() * total;
    let lo = 0, hi = tris - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (cumulative[mid] < target) lo = mid + 1;
      else hi = mid;
    }
    const a = ix[lo * 3] * 3, b = ix[lo * 3 + 1] * 3, c = ix[lo * 3 + 2] * 3;
    let u = rnd(), v = rnd();
    if (u + v > 1) { u = 1 - u; v = 1 - v; }
    for (let k = 0; k < 3; k++) out[i * 3 + k] = p[a + k] + (p[b + k] - p[a + k]) * u + (p[c + k] - p[a + k]) * v;
  }
  return out;
}

export interface HeadFeatures {
  /** Centre of each ear (the listener's left is -x). */
  ears: { left: Vec3Tuple; right: Vec3Tuple };
  /** Tip of the nose: the most forward point on the centre line. */
  nose: Vec3Tuple;
  /** Highest point of the head. */
  crown: Vec3Tuple;
}

/** Find the ears, nose and crown from the mesh itself, so they always match the model. */
export function findFeatures(mesh: Mesh): HeadFeatures {
  const p = mesh.positions;
  let maxX = 0;
  for (let i = 0; i < p.length; i += 3) if (Math.abs(p[i + 1]) < 0.06) maxX = Math.max(maxX, Math.abs(p[i]));
  const sum = { l: [0, 0, 0, 0], r: [0, 0, 0, 0] };
  let nose: Vec3Tuple = [0, 0, 0], crown: Vec3Tuple = [0, -Infinity, 0];
  let noseZ = Infinity;
  for (let i = 0; i < p.length; i += 3) {
    const x = p[i], y = p[i + 1], z = p[i + 2];
    if (Math.abs(y) < 0.06 && Math.abs(x) > 0.88 * maxX) {
      const s = x < 0 ? sum.l : sum.r;
      s[0] += x; s[1] += y; s[2] += z; s[3]++;
    }
    if (Math.abs(x) < 0.012 && y < 0.03 && y > -0.08 && z < noseZ) { noseZ = z; nose = [x, y, z]; }
    if (y > crown[1]) crown = [x, y, z];
  }
  const mean = (s: number[]): Vec3Tuple => [s[0] / s[3], s[1] / s[3], s[2] / s[3]];
  return { ears: { left: mean(sum.l), right: mean(sum.r) }, nose, crown };
}

export interface HeadModel {
  /** The scan itself, drawn invisibly to hide anything behind or inside the surface. */
  mesh: Mesh;
  segments: Float32Array;
  dust: Float32Array;
  features: HeadFeatures;
  /** Lowest y of the model, where the neck is cut off. */
  bottom: number;
  top: number;
}

/** Everything the scene needs, from the GLB bytes. */
export function buildHeadModel(glb: ArrayBuffer, opts: { levels?: number; dust?: number } = {}): HeadModel {
  const mesh = parseGlb(glb);
  let lo = Infinity, hi = -Infinity;
  for (let i = 1; i < mesh.positions.length; i += 3) {
    lo = Math.min(lo, mesh.positions[i]);
    hi = Math.max(hi, mesh.positions[i]);
  }
  const levels = opts.levels ?? 150;
  const dy = (hi - lo) / (levels + 1);
  return {
    mesh,
    segments: sliceContours(mesh, lo + dy, dy, levels),
    dust: sampleSurface(mesh, opts.dust ?? 9000),
    features: findFeatures(mesh),
    bottom: lo,
    top: hi,
  };
}
