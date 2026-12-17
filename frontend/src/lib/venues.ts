// Venue presets come from the engine (app/src-tauri/src/venues.rs), where each reverb decay is measured.
// This file only recognises whether the current settings still match one.

import type { Params, Venue } from "../services/types";

const near = (a: number, b: number, tol = 0.011) => Math.abs(a - b) <= tol;

/** The venue whose EQ gains and effect settings equal the current ones, if any. */
export function matchingVenue(venues: Venue[], params: Params): Venue | null {
  return (
    venues.find(
      (v) =>
        v.eq.length === params.eq.length &&
        v.eq.every((g, i) => near(g, params.eq[i].gainDb, 0.05)) &&
        near(v.gainDb, params.gainDb, 0.05) &&
        JSON.stringify(v.fx) === JSON.stringify(params.fx),
    ) ?? null
  );
}

export { near };
