import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { headIfReady, loadHead, resetHeadCache } from "./headCache";

let file: ArrayBuffer;
beforeAll(async () => {
  const mod = "node:fs";
  const fs = (await import(/* @vite-ignore */ mod)) as { readFileSync: (path: string) => Uint8Array };
  const b = fs.readFileSync("src/assets/head.glb"); // vitest runs from the frontend folder
  file = b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength) as ArrayBuffer;
});
const ok = () => Promise.resolve({ ok: true, status: 200, arrayBuffer: () => Promise.resolve(file.slice(0)) } as Response);

describe("head cache", () => {
  beforeEach(() => resetHeadCache());
  afterEach(() => vi.unstubAllGlobals());

  it("loads the real head once, and every later call is instant and gets the same model", async () => {
    const f = vi.fn(ok);
    vi.stubGlobal("fetch", f);
    expect(headIfReady()).toBeNull();
    const [a, b] = await Promise.all([loadHead(1), loadHead(1)]);
    expect(a).toBe(b);
    expect(f).toHaveBeenCalledTimes(1);
    expect(headIfReady()).toBe(a);
    expect(await loadHead(1)).toBe(a);
    expect(f).toHaveBeenCalledTimes(1);
    expect(a.bottom).toBeLessThan(0);
  });

  it("retries a failed load and succeeds once the asset can be read", async () => {
    let n = 0;
    const f = vi.fn(() => (++n < 3 ? Promise.reject(new Error("network down")) : ok()));
    vi.stubGlobal("fetch", f);
    const m = await loadHead(1);
    expect(m).toBeTruthy();
    expect(f).toHaveBeenCalledTimes(3);
  });

  it("reports the reason when every attempt fails, and a later call can try again", async () => {
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve({ ok: false, status: 404 } as Response)));
    await expect(loadHead(1)).rejects.toThrow(/HTTP 404/);
    expect(headIfReady()).toBeNull();
    vi.stubGlobal("fetch", vi.fn(ok));
    expect(await loadHead(1)).toBeTruthy();
  });

  it("a corrupt file is reported, not drawn", async () => {
    vi.stubGlobal("fetch", vi.fn(() => Promise.resolve({ ok: true, status: 200, arrayBuffer: () => Promise.resolve(new ArrayBuffer(64)) } as Response)));
    await expect(loadHead(1)).rejects.toThrow();
    expect(headIfReady()).toBeNull();
  });
});
