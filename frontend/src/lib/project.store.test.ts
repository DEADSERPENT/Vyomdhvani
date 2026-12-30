// Projects (.vyom): work from any page goes into one file and comes back the same, wherever it was made.

import { beforeAll, expect, it, vi } from "vitest";
import { bridge } from "../services/audioBridge";
import { isProject } from "./session";
import { actions, store } from "./store";

beforeAll(async () => { await actions.init(); });

it("work made on the EQ page alone is a project: saved, changed, asked about, and opened again on that page", async () => {
  const told = vi.spyOn(bridge, "projectChanged");
  actions.setPage("eq");
  actions.patchBand(2, { gainDb: 4.5 });
  expect(await actions.saveProject()).toBe(true);
  const file = store.get().studio!.path!;
  expect(file).toMatch(/\.vyom$/);
  // saved: nothing to ask, and a second save needs no name
  const pick = vi.spyOn(bridge, "pickProjectSave");
  expect(await actions.saveProject()).toBe(true);
  expect(pick).not.toHaveBeenCalled();

  actions.patchBand(2, { gainDb: -9 });
  await vi.waitFor(() => expect(told).toHaveBeenLastCalledWith(true));
  actions.setPage("dsp");
  const opening = actions.openTrack(file); // from Open, a drop or a double-click: any way a file comes in
  await vi.waitFor(() => expect(store.get().leaving).not.toBeNull());
  actions.leave("discard");
  await opening;
  expect(store.get().params.eq[2].gainDb).toBe(4.5);
  expect(store.get().page).toBe("eq");
  expect(told).toHaveBeenLastCalledWith(false);
  vi.restoreAllMocks();
});

it("the Studio's tracks and the other pages travel together", async () => {
  await actions.studioNew();
  await actions.studioImport(["C:\\Audio\\Vox.wav"]);
  actions.patchParams({ gainDb: -2 });
  store.set({ page: "studio" });
  expect(await actions.saveProject()).toBe(true);
  const file = store.get().studio!.path!;
  await actions.studioNew();
  expect(store.get().studio!.tracks).toHaveLength(1);
  await actions.openProject(file);
  expect(store.get().studio!.tracks.map((t) => t.name)).toContain("Vox");
  expect(store.get().params.gainDb).toBe(-2);
  expect(store.get().page).toBe("studio");
});

it("a session file of an earlier version is kept, and the project is saved beside it", async () => {
  const pick = vi.spyOn(bridge, "pickProjectSave");
  store.set({ studio: { ...store.get().studio!, path: "C:\\Old\\Mix.vydsession" } });
  await actions.saveProject();
  expect(pick).toHaveBeenCalledTimes(1);
  expect(["a.vyom", "B.VYOM", "c.vydsession", "d.wav", "vyom"].map(isProject)).toEqual([true, true, true, false, true]);
  vi.restoreAllMocks();
});
