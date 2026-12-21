import { beforeEach, describe, expect, it } from "vitest";
import { ensureMeasured, forgetMeasured, getLibMeta, measuredOf, passes, resetLibMeta, setRating, setTag } from "./libraryMeta";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

describe("library filters", () => {
  it("passes a file by its tag or by three stars and up", () => {
    expect(passes("all", undefined)).toBe(true);
    expect(passes("Music", { rating: 0, tag: "Music" })).toBe(true);
    expect(passes("Speech", { rating: 5, tag: "Music" })).toBe(false);
    expect(passes("rated", { rating: 3, tag: null })).toBe(true);
    expect(passes("rated", { rating: 2, tag: null })).toBe(false);
    expect(passes("rated", undefined)).toBe(false);
  });
});

describe("what the user sets", () => {
  beforeEach(() => { localStorage.clear(); resetLibMeta(); });
  it("keeps the rating and the tag, and the star that is the rating takes it away", () => {
    setRating("C:/Music/a.wav", 4);
    setTag("C:/Music/a.wav", "Speech");
    expect(JSON.parse(localStorage.getItem("vyom.library.meta")!)["C:/Music/a.wav"]).toEqual({ rating: 4, tag: "Speech" });
    setRating("C:/Music/a.wav", 4);
    expect(getLibMeta().user["C:/Music/a.wav"].rating).toBe(0);
    setTag("C:/Music/a.wav", null);
    expect(getLibMeta().user["C:/Music/a.wav"].tag).toBeNull();
  });
});

describe("measuring", () => {
  beforeEach(() => { localStorage.clear(); resetLibMeta(); });
  it("measures a file once, in the background, and forgets files that left the library", async () => {
    ensureMeasured("C:/Demo/one.flac");
    ensureMeasured("C:/Demo/one.flac");
    expect(getLibMeta().measured["C:/Demo/one.flac"]).toBe("pending");
    await wait(500);
    const m = measuredOf(getLibMeta().measured["C:/Demo/one.flac"]);
    expect(m).not.toBeNull();
    expect(m!.peaks.length).toBeGreaterThan(0);
    expect(typeof m!.truePeak).toBe("number");
    forgetMeasured(new Set());
    expect(getLibMeta().measured).toEqual({});
  });
});

describe("the measured cache", () => {
  beforeEach(() => { localStorage.clear(); resetLibMeta(); });
  it("keeps what was measured, so the next run does not decode the file again", async () => {
    ensureMeasured("C:/Demo/cached.flac");
    await wait(500);
    const saved = JSON.parse(localStorage.getItem("vyom.library.measured.v1") ?? "{}");
    expect(Object.keys(saved)).toContain("C:/Demo/cached.flac");
    expect(saved["C:/Demo/cached.flac"].peaks.length).toBeGreaterThan(0);
  });
});
