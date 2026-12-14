import { describe, expect, it } from "vitest";
import { parseEntry } from "./entry";

describe("parseEntry", () => {
  it("reads percentages in the unit shown", () => {
    expect(parseEntry("35", "60 %", 0, 1)).toBeCloseTo(0.35);
    expect(parseEntry("35%", "60 %", 0, 1)).toBeCloseTo(0.35);
  });

  it("reads decibels with or without the unit and a minus sign variant", () => {
    expect(parseEntry("-3.5", "+0.0 dB", -24, 24)).toBe(-3.5);
    expect(parseEntry("−6 dB", "+0.0 dB", -24, 24)).toBe(-6);
    expect(parseEntry("+2", "+0.0 dB", -24, 24)).toBe(2);
  });

  it("reads hertz and kilohertz", () => {
    expect(parseEntry("440", "80 Hz", 20, 2000)).toBe(440);
    expect(parseEntry("2k", "1.00 kHz", 20, 20000)).toBe(2000);
    expect(parseEntry("2.5", "1.00 kHz", 20, 20000)).toBe(2500);
    expect(parseEntry("2500 hz", "1.00 kHz", 20, 20000)).toBe(2500);
  });

  it("reads milliseconds, accepting seconds", () => {
    expect(parseEntry("350", "120 ms", 1, 2000)).toBe(350);
    expect(parseEntry("0.5 s", "120 ms", 1, 2000)).toBe(500);
  });

  it("clamps to the control's range and rejects non-numbers", () => {
    expect(parseEntry("99999", "80 Hz", 20, 2000)).toBe(2000);
    expect(parseEntry("-5", "10 ms", 1, 2000)).toBe(1);
    expect(parseEntry("abc", "10 ms", 1, 2000)).toBeNull();
    expect(parseEntry("", "10 ms", 1, 2000)).toBeNull();
  });
});
