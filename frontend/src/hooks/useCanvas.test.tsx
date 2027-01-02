import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vitest";
import { useCanvas } from "./useCanvas";
import { WinContext } from "./useWin";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
afterEach(() => vi.restoreAllMocks());

it("on the second screen a drawing gets the main clock and that window's own observer", () => {
  const ctx = { clearRect() {}, setTransform() {} };
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(ctx as never);
  let frame: FrameRequestCallback | null = null;
  const observe = vi.fn();
  class Observer { observe = observe; disconnect() {} unobserve() {} }
  // a window opened just now: its frames are timed from zero, while the application has run for a while
  const second = { requestAnimationFrame: (f: FrameRequestCallback) => { frame = f; return 1; }, cancelAnimationFrame() {}, ResizeObserver: Observer, devicePixelRatio: 1, document } as unknown as Window & typeof globalThis;
  const times: number[] = [];
  const Drawing = () => <canvas ref={useCanvas((_c, _w, _h, t) => times.push(t), [], true)} />;
  const root = createRoot(document.createElement("div"));
  const before = performance.now();
  act(() => root.render(<WinContext.Provider value={second}><Drawing /></WinContext.Provider>));
  frame!(0);
  expect(times.length).toBeGreaterThan(0);
  expect(Math.min(...times)).toBeGreaterThanOrEqual(before);
  expect(observe).toHaveBeenCalled();
  act(() => root.unmount());
});
