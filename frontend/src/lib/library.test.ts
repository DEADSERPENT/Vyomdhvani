import { describe, expect, it } from "vitest";
import { filterItems, fmtSize, folderOf, MAX_LIBRARY, mergeItems, sanitiseItems, sortItems, totalSecs, type LibraryItem } from "./library";

const it1 = (name: string, over: Partial<LibraryItem> = {}): LibraryItem => ({
  path: `C:\\Music\\${name}`, name, codec: "FLAC", sampleRate: 44100, channels: 2, bits: 24, durationSecs: 180, sizeBytes: 30_000_000, ...over,
});

describe("library", () => {
  it("merging adds new files, refreshes known ones in place and ignores case in paths", () => {
    const a = it1("a.flac");
    const { items, added } = mergeItems([a], [it1("b.flac"), { ...a, path: a.path.toUpperCase(), durationSecs: 200 }]);
    expect(added).toBe(1);
    expect(items).toHaveLength(2);
    expect(items[0].durationSecs).toBe(200);
    expect(mergeItems(items, [])).toEqual({ items, added: 0 });
  });

  it("the library is bounded", () => {
    const many = Array.from({ length: MAX_LIBRARY + 50 }, (_, i) => it1(`t${i}.wav`));
    const { items, added } = mergeItems([], many);
    expect(items).toHaveLength(MAX_LIBRARY);
    expect(added).toBe(MAX_LIBRARY);
  });

  it("search needs every word to match, in the name, codec or folder", () => {
    const list = [it1("Pink Study.wav", { codec: "WAV" }), it1("Second Take.flac"), it1("Third.mp3", { codec: "MP3", path: "D:\\Live\\Third.mp3" })];
    expect(filterItems(list, "").length).toBe(3);
    expect(filterItems(list, "pink").map((i) => i.name)).toEqual(["Pink Study.wav"]);
    expect(filterItems(list, "flac take").map((i) => i.name)).toEqual(["Second Take.flac"]);
    expect(filterItems(list, "live mp3").map((i) => i.name)).toEqual(["Third.mp3"]);
    expect(filterItems(list, "pink flac")).toEqual([]);
  });

  it("sorting is stable, natural for names and puts unknown lengths first when ascending", () => {
    const list = [it1("take 10.wav"), it1("take 2.wav"), it1("take 1.wav", { durationSecs: null })];
    expect(sortItems(list, "name").map((i) => i.name)).toEqual(["take 1.wav", "take 2.wav", "take 10.wav"]);
    expect(sortItems(list, "name", "desc").map((i) => i.name)).toEqual(["take 10.wav", "take 2.wav", "take 1.wav"]);
    expect(sortItems(list, "durationSecs")[0].name).toBe("take 1.wav");
    expect(list[0].name).toBe("take 10.wav"); // the input is not mutated
  });

  it("sizes, totals and folders", () => {
    expect([fmtSize(500), fmtSize(2048), fmtSize(3 * 1024 * 1024), fmtSize(250 * 1024 * 1024), fmtSize(2 * 1024 ** 3)]).toEqual(["500 B", "2 KB", "3.0 MB", "250 MB", "2.00 GB"]);
    expect(totalSecs([it1("a"), it1("b", { durationSecs: null }), it1("c", { durationSecs: 60 })])).toBe(240);
    expect(folderOf("C:\\Music\\Live\\a.wav")).toBe("C:\\Music\\Live");
    expect(folderOf("/home/x/a.wav")).toBe("/home/x");
    expect(folderOf("a.wav")).toBe("");
  });

  it("damaged saved data is dropped item by item, not trusted", () => {
    const good = it1("ok.flac");
    const got = sanitiseItems([good, null, 5, { path: "x" }, { ...good, sampleRate: "fast" }, { ...good, name: 7 }, { ...good, path: "D:\\b.wav", bits: "deep", durationSecs: NaN }]);
    expect(got).toHaveLength(2);
    expect(got[1]).toMatchObject({ path: "D:\\b.wav", bits: null, durationSecs: null });
    expect(sanitiseItems("nope")).toEqual([]);
    expect(sanitiseItems(undefined)).toEqual([]);
    expect(sanitiseItems([{ ...good, path: "x".repeat(5000) }])[0].path.length).toBe(1024);
  });
});
