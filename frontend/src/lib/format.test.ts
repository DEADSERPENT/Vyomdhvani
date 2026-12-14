import { describe, expect, it } from "vitest";
import { channelNames, clamp, fmtDb, fmtHz, fmtRate, fmtTime, layoutChannels } from "./format";

describe("fmtTime", () => {
  it("formats minutes, seconds and centiseconds", () => {
    expect(fmtTime(0)).toBe("00:00.00");
    expect(fmtTime(65.25)).toBe("01:05.25");
    expect(fmtTime(3599.99)).toBe("59:59.99");
  });
  it("can omit centiseconds", () => {
    expect(fmtTime(125.9, false)).toBe("02:05");
  });
  it("is safe for bad input", () => {
    expect(fmtTime(-3)).toBe("00:00.00");
    expect(fmtTime(Number.NaN)).toBe("00:00.00");
    expect(fmtTime(Number.POSITIVE_INFINITY)).toBe("00:00.00");
  });
});

describe("fmtDb", () => {
  it("shows a sign for positive values and -inf for silence", () => {
    expect(fmtDb(-12.34)).toBe("-12.3");
    expect(fmtDb(0.92)).toBe("+0.9");
    expect(fmtDb(-120)).toBe("-inf");
    expect(fmtDb(Number.NEGATIVE_INFINITY)).toBe("-inf");
    expect(fmtDb(-1.0449, 2)).toBe("-1.04");
  });
});

describe("fmtHz / fmtRate", () => {
  it("abbreviates kilohertz", () => {
    expect(fmtHz(80)).toBe("80");
    expect(fmtHz(1000)).toBe("1k");
    expect(fmtHz(2500)).toBe("2.5k");
    expect(fmtHz(12000)).toBe("12k");
  });
  it("formats sample rates", () => {
    expect(fmtRate(48000)).toBe("48 kHz");
    expect(fmtRate(44100)).toBe("44.1 kHz");
  });
});

describe("clamp", () => {
  it("limits to the range", () => {
    expect(clamp(5, 0, 1)).toBe(1);
    expect(clamp(-5, 0, 1)).toBe(0);
    expect(clamp(0.4, 0, 1)).toBe(0.4);
  });
});

describe("channel layouts", () => {
  it("lists channels in interleave order", () => {
    expect(channelNames("stereo")).toEqual(["FL", "FR"]);
    expect(channelNames("5.1")).toEqual(["FL", "FR", "FC", "LFE", "BL", "BR"]);
    expect(channelNames("7.1")).toEqual(["FL", "FR", "FC", "LFE", "BL", "BR", "SL", "SR"]);
    expect(channelNames(null)).toEqual(["FL", "FR"]);
  });
  it("counts channels", () => {
    expect(layoutChannels("7.1")).toBe(8);
    expect(layoutChannels("stereo")).toBe(2);
  });
});
