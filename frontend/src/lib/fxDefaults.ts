// Effects rack defaults: everything off. The values live in fxDefaults.json, which a Rust test
// compares with FxSettings::OFF so the UI and the engine cannot drift apart.

import type { Fx } from "../services/types";
import defaults from "./fxDefaults.json";

export const DEFAULT_FX = defaults as Fx;

export const cloneFx = (fx: Fx = DEFAULT_FX): Fx => JSON.parse(JSON.stringify(fx)) as Fx;
