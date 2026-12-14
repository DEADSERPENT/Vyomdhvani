// The listener's head scan is loaded once, at app start, and kept. The Spatial page then draws it at once
// instead of fetching and building it every time it opens, and a failed load is retried instead of leaving
// the field without a head.

import headUrl from "../assets/head.glb?url";
import { buildHeadModel, type HeadModel } from "./headModel";

const ATTEMPTS = 4;

let ready: HeadModel | null = null;
let pending: Promise<HeadModel> | null = null;

/** The head if it has already loaded; null otherwise. */
export const headIfReady = (): HeadModel | null => ready;

const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

async function attempt(left: number, delayMs: number): Promise<HeadModel> {
  try {
    const r = await fetch(headUrl);
    if (!r.ok) throw new Error(`HTTP ${r.status}`);
    return buildHeadModel(await r.arrayBuffer(), { levels: 240, dust: 7000 });
  } catch (e) {
    if (left <= 1) throw e;
    await wait(delayMs);
    return attempt(left - 1, delayMs * 2);
  }
}

/** Load the head (once). Concurrent callers share one load; a load that failed every retry can be started again. */
export function loadHead(retryDelayMs = 300): Promise<HeadModel> {
  if (ready) return Promise.resolve(ready);
  pending ??= attempt(ATTEMPTS, retryDelayMs)
    .then((m) => {
      ready = m;
      try {
        performance.mark("vyom-head-ready");
      } catch {
        /* marks are only a diagnostic */
      }
      return m;
    })
    .catch((e) => {
      pending = null;
      throw e;
    });
  return pending;
}

/** For tests: forget the cache. */
export function resetHeadCache() {
  ready = null;
  pending = null;
}
