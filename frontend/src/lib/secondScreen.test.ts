// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";

const invoke = vi.hoisted(() => vi.fn(() => Promise.resolve()));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("../services/audioBridge", async (real) => ({ ...(await real<object>()), isTauri: true }));
import { closeSecond, openSecond, secondWindow } from "./secondScreen";
import { store } from "./store";

afterEach(() => vi.restoreAllMocks());

it("in the application the shell closes the second window, so no empty frame is left", () => {
  const close = vi.fn();
  vi.spyOn(window, "open").mockReturnValue({ closed: false, close, focus: vi.fn() } as unknown as Window);
  openSecond();
  expect(store.get().second).not.toBeNull();
  closeSecond();
  expect(invoke).toHaveBeenCalledWith("close_second");
  expect(close).not.toHaveBeenCalled();
  expect(store.get().second).toBeNull();
  expect(secondWindow()).toBeNull();
});
