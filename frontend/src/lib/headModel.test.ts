import { beforeAll, describe, expect, it } from "vitest";
import { buildHeadModel, findFeatures, parseGlb, sampleSurface, sliceContours, type HeadModel, type Mesh } from "./headModel";

let glb: ArrayBuffer;
let mesh: Mesh;
let model: HeadModel;

beforeAll(async () => {
  const mod = "node:fs";
  const fs = (await import(/* @vite-ignore */ mod)) as { readFileSync: (path: string) => Uint8Array };
  // vitest runs from the frontend folder
  const bytes = fs.readFileSync("src/assets/head.glb");
  glb = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer;
  mesh = parseGlb(glb);
  model = buildHeadModel(glb);
});

describe("the real head asset (assets/head.glb)", () => {
  it("is a real scan: thousands of vertices and triangles, all finite and valid", () => {
    expect(mesh.positions.length / 3).toBeGreaterThan(5000);
    expect(mesh.indices.length / 3).toBeGreaterThan(10000);
    expect(mesh.positions.every(Number.isFinite)).toBe(true);
    const count = mesh.positions.length / 3;
    expect(mesh.indices.every((i) => i < count)).toBe(true);
  });

  it("is real-world sized: about 15 cm wide at the ears, 20 cm deep, head and neck in metres", () => {
    let minX = Infinity, maxX = -Infinity, minY = Infinity, maxY = -Infinity, minZ = Infinity, maxZ = -Infinity;
    for (let i = 0; i < mesh.positions.length; i += 3) {
      const [x, y, z] = [mesh.positions[i], mesh.positions[i + 1], mesh.positions[i + 2]];
      minX = Math.min(minX, x); maxX = Math.max(maxX, x); minY = Math.min(minY, y); maxY = Math.max(maxY, y); minZ = Math.min(minZ, z); maxZ = Math.max(maxZ, z);
    }
    expect(maxZ - minZ).toBeGreaterThan(0.17);
    expect(maxZ - minZ).toBeLessThan(0.26);
    expect(maxY - minY).toBeGreaterThan(0.22); // crown to the cut at the neck
    expect(maxY - minY).toBeLessThan(0.3);
    expect(maxY).toBeGreaterThan(0.09); // crown above the ear line
    expect(maxY).toBeLessThan(0.13);
    expect(minX).toBeLessThan(-0.07);
    expect(maxX).toBeGreaterThan(0.07);
  });

  it("faces -z (toward the front speakers) with the ears at ear level on either side", () => {
    const f = model.features;
    expect(f.nose[2]).toBeLessThan(-0.07); // nose tip is forward
    expect(Math.abs(f.nose[0])).toBeLessThan(0.012); // on the centre line
    expect(f.nose[1]).toBeLessThan(0.02);
    expect(f.nose[1]).toBeGreaterThan(-0.08); // nose is below eye level, above the mouth
    expect(f.ears.left[0]).toBeLessThan(-0.065);
    expect(f.ears.right[0]).toBeGreaterThan(0.065);
    expect(Math.abs(f.ears.left[1])).toBeLessThan(0.04); // origin is at ear level
    expect(Math.abs(f.ears.left[1] - f.ears.right[1])).toBeLessThan(0.015);
    expect(Math.abs(f.ears.left[0] + f.ears.right[0])).toBeLessThan(0.02); // symmetric about x = 0
    expect(f.crown[1]).toBeGreaterThan(0.09);
    // the back of the head is behind the ears, the face in front of them
    let maxZ = -Infinity;
    for (let i = 2; i < mesh.positions.length; i += 3) maxZ = Math.max(maxZ, mesh.positions[i]);
    expect(maxZ).toBeGreaterThan(0.07);
    expect(f.nose[2]).toBeLessThan(f.ears.left[2] - 0.05);
  });

  it("has no node transform baked in (the parser would refuse it)", () => {
    expect(() => parseGlb(glb)).not.toThrow();
  });

  it("turns into a dense contour scan and a surface point cloud", () => {
    expect(model.segments.length / 6).toBeGreaterThan(8000);
    expect(model.dust.length / 3).toBe(9000);
    expect(model.segments.every(Number.isFinite)).toBe(true);
    expect(model.dust.every(Number.isFinite)).toBe(true);
    expect(model.bottom).toBeLessThan(-0.14);
    expect(model.top).toBeGreaterThan(0.09);
  });

  it("keeps every contour point on the surface's bounding box and on its level plane", () => {
    const s = model.segments;
    const levels = new Set<number>();
    for (let i = 0; i < s.length; i += 3) levels.add(Math.round(s[i + 1] * 1e5));
    expect(levels.size).toBeLessThanOrEqual(150);
    expect(levels.size).toBeGreaterThan(100);
    for (let i = 0; i < s.length; i += 3) {
      expect(Math.abs(s[i])).toBeLessThan(0.2);
      expect(s[i + 1]).toBeGreaterThanOrEqual(model.bottom - 1e-6);
      expect(s[i + 1]).toBeLessThanOrEqual(model.top + 1e-6);
    }
  });

  it("the face has more contour detail than the back of the head (the nose and lips bend the lines)", () => {
    // Count segment endpoints in a front box versus the same-size box behind the head.
    let front = 0, back = 0;
    const s = model.segments;
    for (let i = 0; i < s.length; i += 3) {
      const [x, y, z] = [s[i], s[i + 1], s[i + 2]];
      if (Math.abs(x) < 0.05 && y > -0.1 && y < 0.04) {
        if (z < -0.04) front++;
        if (z > 0.04) back++;
      }
    }
    expect(front).toBeGreaterThan(200);
    expect(back).toBeGreaterThan(100);
  });
});

describe("parseGlb rejects bad input with readable errors", () => {
  it("rejects non-GLB, wrong version and truncated files", () => {
    expect(() => parseGlb(new ArrayBuffer(4))).toThrow(/too small/);
    expect(() => parseGlb(new ArrayBuffer(64))).toThrow(/not a GLB/);
    expect(() => parseGlb(glb.slice(0, 2000))).toThrow(/truncated/);
    const bad = glb.slice(0);
    new DataView(bad).setUint32(4, 1, true);
    expect(() => parseGlb(bad)).toThrow(/version 2/);
  });
});

describe("sliceContours", () => {
  /** A UV sphere of radius r, so the cut at height y must be a circle of radius sqrt(r^2 - y^2). */
  function sphere(r: number, rings = 40, segs = 60): Mesh {
    const pos: number[] = [];
    for (let i = 0; i <= rings; i++) {
      const phi = (i / rings) * Math.PI;
      for (let j = 0; j < segs; j++) {
        const th = (j / segs) * 2 * Math.PI;
        pos.push(r * Math.sin(phi) * Math.cos(th), r * Math.cos(phi), r * Math.sin(phi) * Math.sin(th));
      }
    }
    const idx: number[] = [];
    for (let i = 0; i < rings; i++) {
      for (let j = 0; j < segs; j++) {
        const a = i * segs + j, b = i * segs + ((j + 1) % segs), c = (i + 1) * segs + j, d = (i + 1) * segs + ((j + 1) % segs);
        idx.push(a, c, b, b, c, d);
      }
    }
    return { positions: Float32Array.from(pos), indices: Uint32Array.from(idx) };
  }

  it("cuts a sphere into circles at the right radius and height", () => {
    const m = sphere(1);
    const seg = sliceContours(m, -0.5, 0.25, 5); // y = -0.5, -0.25, 0, 0.25, 0.5
    expect(seg.length / 6).toBeGreaterThan(5 * 50);
    for (let i = 0; i < seg.length; i += 3) {
      const y = seg[i + 1];
      expect([-0.5, -0.25, 0, 0.25, 0.5].some((l) => Math.abs(l - y) < 1e-6)).toBe(true);
      const r = Math.hypot(seg[i], seg[i + 2]);
      // A flat-shaded polygon sphere sits slightly inside the true one.
      expect(r).toBeLessThan(Math.sqrt(1 - y * y) + 1e-4);
      expect(r).toBeGreaterThan(Math.sqrt(1 - y * y) - 0.02);
    }
  });

  it("returns nothing for levels outside the mesh", () => {
    expect(sliceContours(sphere(1), 5, 1, 3)).toHaveLength(0);
  });
});

describe("sampleSurface", () => {
  it("picks triangles in proportion to area and lies on them", () => {
    // Two triangles on the y = 0 plane: areas 0.5 and 4.5, so about 10% and 90% of the points.
    const mesh: Mesh = {
      positions: Float32Array.from([0, 0, 0, 1, 0, 0, 0, 0, 1, 10, 0, 0, 13, 0, 0, 10, 0, 3]),
      indices: Uint32Array.from([0, 1, 2, 3, 4, 5]),
    };
    const pts = sampleSurface(mesh, 20000, 3);
    let small = 0;
    for (let i = 0; i < pts.length; i += 3) {
      expect(pts[i + 1]).toBeCloseTo(0, 6);
      if (pts[i] < 5) small++;
    }
    expect(small / 20000).toBeGreaterThan(0.08);
    expect(small / 20000).toBeLessThan(0.12);
  });

  it("is deterministic for a seed", () => {
    expect(Array.from(sampleSurface(mesh, 50, 9))).toEqual(Array.from(sampleSurface(mesh, 50, 9)));
    expect(Array.from(sampleSurface(mesh, 50, 9))).not.toEqual(Array.from(sampleSurface(mesh, 50, 10)));
  });
});

describe("findFeatures", () => {
  it("finds the features of the real head again from the mesh alone", () => {
    const f = findFeatures(mesh);
    expect(f.nose).toEqual(model.features.nose);
  });
});
