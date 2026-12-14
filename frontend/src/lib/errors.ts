/** Turn engine and OS error text into something a user can act on. Raw IDs and HRESULTs never lead. */

const UNAVAILABLE = /no active render device|output device is not available|device.*not available/i;
const AMBIGUOUS = /matches \d+ devices|more than one output device/i;

const RULES: { test: RegExp; text: string }[] = [
  {
    test: UNAVAILABLE,
    text: "The selected output device is not available. It may be unplugged or disabled, or its ID changed after a driver update.",
  },
  { test: AMBIGUOUS, text: "More than one output device matches that name. Choose one from the list." },
  { test: /0x88890004|device.*invalidated|AUDCLNT_E_DEVICE_INVALIDATED/i, text: "The audio device was removed or reset while in use." },
  { test: /0x8889000[a-f]|device.*in use|exclusive/i, text: "The audio device is in use by another application in exclusive mode." },
  { test: /0x80070005|access is denied/i, text: "Windows denied access to that file or device." },
];

/** A message safe to show: known failures are rewritten, and long GUID-like endpoint IDs are masked. */
export function friendlyError(raw: string): string {
  for (const r of RULES) if (r.test.test(raw)) return r.text;
  return raw.replace(/\{[0-9a-f.]+\}\.\{[0-9a-f-]+\}/gi, "the selected device");
}

/** True for errors that mean "this output cannot be opened", which the Devices page can recover from. */
export function isDeviceUnavailable(raw: string): boolean {
  return UNAVAILABLE.test(raw) || AMBIGUOUS.test(raw);
}
