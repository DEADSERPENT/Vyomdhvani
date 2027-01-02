import { expect, it } from "vitest";
import { keepInReach } from "./useFloating";

const view = { w: 1680, h: 969 };
it("a moved panel keeps its title within reach on every side", () => {
  expect(keepInReach({ x: 200, y: 120 }, 1100, view)).toEqual({ x: 200, y: 120 });
  expect(keepInReach({ x: -5000, y: -50 }, 1100, view)).toEqual({ x: -940, y: 0 });
  expect(keepInReach({ x: 5000, y: 5000 }, 1100, view)).toEqual({ x: 1520, y: 933 });
});
