/** Windows names an endpoint "Speakers (Realtek(R) Audio)": what it is, and the unit it belongs to. */
export function splitName(full: string): { name: string; unit: string | null } {
  const m = /^(.+?)\s+\((.+)\)$/.exec(full.trim());
  return m ? { name: m[1], unit: m[2] } : { name: full, unit: null };
}
