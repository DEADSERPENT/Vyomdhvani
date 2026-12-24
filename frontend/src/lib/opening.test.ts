import { expect, it } from "vitest";
import { actions, store } from "./store";

it("opens on the screen that asks for a file, and the first file leads on to Spatial", async () => {
  expect(store.get().page).toBe("bench");
  expect(store.get().track).toBeNull();
  await actions.openTrack("C:\\Music\\Take One.flac", false);
  expect(store.get().page).toBe("spatial");
  // after that, the Bench is a page like any other: a file opened there stays there
  actions.setPage("bench");
  await actions.openTrack("C:\\Music\\Quiet.wav", false);
  expect(store.get().page).toBe("bench");
});
