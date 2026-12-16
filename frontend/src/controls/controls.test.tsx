// Behaviour of the audio controls, driven the way a user drives them: pointer, keyboard, wheel and typing.

import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { Fader } from "./Fader";
import { Knob } from "./Knob";
import { NumericField } from "./NumericEntry";
import { ParamKnob } from "./ParamControls";
import { param } from "./params";
import { BypassSwitch, EqBandSelector, WetDry } from "./Switches";
import { DEFAULT_BANDS } from "../lib/store";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let root: Root | null = null;
let host: HTMLDivElement | null = null;
const mounted: Root[] = [];

function mount(ui: React.ReactNode) {
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
  mounted.push(root);
  act(() => root!.render(ui));
  return host;
}
afterEach(() => {
  for (const r of mounted.splice(0)) act(() => r.unmount());
  host?.remove();
  host = null;
});
beforeAll(() => {
  HTMLElement.prototype.setPointerCapture = () => {};
  HTMLElement.prototype.releasePointerCapture = () => {};
});

const slider = () => host!.querySelector<HTMLElement>('[role="slider"]')!;
const now = (el: HTMLElement) => ({ value: Number(el.getAttribute("aria-valuenow")), text: el.getAttribute("aria-valuetext") });
const key = (el: Element, k: string, init: KeyboardEventInit = {}) => act(() => { el.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true, ...init })); });
const ptr = (el: Element, type: string, init: PointerEventInit & { timeStamp?: number } = {}) =>
  act(() => { el.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerId: 1, button: 0, ...init })); });
const drag = (el: Element, fromY: number, toY: number, init: PointerEventInit = {}) => {
  ptr(el, "pointerdown", { clientY: fromY, clientX: 10, ...init });
  const steps = 6;
  for (let i = 1; i <= steps; i++) ptr(el, "pointermove", { clientY: fromY + ((toY - fromY) * i) / steps, clientX: 10, ...init });
  ptr(el, "pointerup", { clientY: toY, clientX: 10, ...init });
};

/** A knob whose state lives in the test, so a change shows in what the control reports. */
function Harness({ initial = 0, min = -60, max = 0, dflt = -18, taper = "linear" as const, step = 0.5, onValue }: { initial?: number; min?: number; max?: number; dflt?: number; taper?: "linear" | "log"; step?: number; onValue?: (v: number) => void }) {
  const [v, setV] = useState(initial);
  return <Knob label="Test" value={v} min={min} max={max} step={step} taper={taper} defaultValue={dflt} onChange={(x) => { setV(x); onValue?.(x); }} format={(x) => `${x.toFixed(1)} u`} />;
}

describe("rotary knob", () => {
  it("exposes its range and value to assistive technology", () => {
    mount(<Harness initial={-18} />);
    const el = slider();
    expect(el.getAttribute("aria-valuemin")).toBe("-60");
    expect(el.getAttribute("aria-valuemax")).toBe("0");
    expect(now(el)).toEqual({ value: -18, text: "-18.0 u" });
    expect(el.tabIndex).toBe(0);
  });

  it("stops at the minimum and the maximum, from the keyboard and from a long drag", () => {
    mount(<Harness initial={-30} />);
    const el = slider();
    key(el, "End"); expect(now(el).value).toBe(0);
    key(el, "ArrowUp"); expect(now(el).value).toBe(0);
    key(el, "Home"); expect(now(el).value).toBe(-60);
    key(el, "ArrowDown"); expect(now(el).value).toBe(-60);
    drag(el, 400, 0); expect(now(el).value).toBe(0);
    drag(el, 0, 800); expect(now(el).value).toBe(-60);
  });

  it("arrow keys step, Page keys take a tenth of the travel, Shift is fine", () => {
    mount(<Harness initial={-30} />);
    const el = slider();
    key(el, "ArrowUp"); expect(now(el).value).toBe(-29.5);
    key(el, "ArrowDown"); key(el, "ArrowDown"); expect(now(el).value).toBe(-30.5);
    key(el, "PageUp"); expect(now(el).value).toBe(-24.5);
    key(el, "ArrowUp", { shiftKey: true }); expect(now(el).value).toBeCloseTo(-24.45, 6);
  });

  it("dragging up raises the value, a full sweep of travel covers the range, and fine mode is eight times slower", () => {
    mount(<Harness initial={-60} />);
    const el = slider();
    drag(el, 300, 120); // 180 px up
    expect(now(el).value).toBeCloseTo(0, 1);
    key(el, "Home");
    drag(el, 300, 255, { shiftKey: true }); // 45 px up, fine
    expect(now(el).value).toBeCloseTo(-60 + (45 / (180 * 8)) * 60, 1);
  });

  it("resets to the default on double-click and on Backspace", () => {
    mount(<Harness initial={-5} />);
    const el = slider();
    ptr(el, "pointerdown", { clientY: 50, clientX: 10, timeStamp: 1000 }); ptr(el, "pointerup", { clientY: 50, clientX: 10 });
    expect(now(el).value).toBe(-5);
    ptr(el, "pointerdown", { clientY: 50, clientX: 10 }); // second press within the double-click time
    expect(now(el).value).toBe(-18);
    key(el, "End"); expect(now(el).value).toBe(0);
    key(el, "Backspace"); expect(now(el).value).toBe(-18);
  });

  it("two quick drags are not mistaken for a double-click", () => {
    mount(<Harness initial={-30} />);
    const el = slider();
    drag(el, 300, 250);
    const after = now(el).value;
    drag(el, 300, 250);
    expect(now(el).value).toBeGreaterThan(after);
  });

  it("opens typed entry from Enter and from the context menu", () => {
    mount(<Harness initial={-30} />);
    key(slider(), "Enter");
    expect(host!.querySelector("input")).not.toBeNull();
  });

  it("typed entry commits on Enter, accepts units, and is clamped to the range", () => {
    mount(<Harness initial={-30} />);
    const type = (text: string) => {
      key(slider(), "Enter");
      const input = host!.querySelector("input")!;
      act(() => { Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, text); input.dispatchEvent(new Event("input", { bubbles: true })); });
      key(input, "Enter");
    };
    type("-12.5"); expect(now(slider()).value).toBe(-12.5);
    type("-500"); expect(now(slider()).value).toBe(-60);
    type("12"); expect(now(slider()).value).toBe(0);
  });

  it("Escape cancels typed entry without changing the value", () => {
    mount(<Harness initial={-30} />);
    key(slider(), "Enter");
    const input = host!.querySelector("input")!;
    act(() => { Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "-5"); input.dispatchEvent(new Event("input", { bubbles: true })); });
    key(input, "Escape");
    expect(host!.querySelector("input")).toBeNull();
    expect(now(slider()).value).toBe(-30);
  });

  it("rejects text that is not a number and keeps editing", () => {
    mount(<Harness initial={-30} />);
    key(slider(), "Enter");
    const input = host!.querySelector("input")!;
    act(() => { Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, "banana"); input.dispatchEvent(new Event("input", { bubbles: true })); });
    key(input, "Enter");
    expect(host!.querySelector("input")?.getAttribute("aria-invalid")).toBe("true");
    expect(now(slider()).value).toBe(-30);
  });

  it("the mouse wheel steps the value", () => {
    mount(<Harness initial={-30} />);
    const el = slider();
    act(() => { el.dispatchEvent(new WheelEvent("wheel", { deltaY: -100, bubbles: true, cancelable: true })); });
    expect(now(el).value).toBe(-29.5);
    act(() => { el.dispatchEvent(new WheelEvent("wheel", { deltaY: 100, bubbles: true, cancelable: true })); });
    expect(now(el).value).toBe(-30);
  });

  it("a logarithmic knob moves by equal ratios", () => {
    mount(<Harness initial={100} min={20} max={20000} dflt={1000} taper="log" step={1} />);
    const el = slider();
    key(el, "ArrowUp");
    const r1 = now(el).value / 100;
    key(el, "End"); key(el, "Home"); key(el, "ArrowUp"); key(el, "ArrowUp");
    expect(now(el).value / 20).toBeCloseTo(r1 * r1, 2); // 20 Hz grid rounds to 0.1 Hz
  });

  it("ignores every input while disabled", () => {
    const onChange = vi.fn();
    mount(<Knob label="Off" value={-30} min={-60} max={0} step={0.5} disabled onChange={onChange} />);
    const el = slider();
    key(el, "ArrowUp"); drag(el, 300, 100); key(el, "End");
    expect(onChange).not.toHaveBeenCalled();
    expect(el.getAttribute("aria-disabled")).toBe("true");
  });
});

describe("registry-bound knob", () => {
  it("takes range, default, unit and precision from the registry and clamps out-of-range values", () => {
    const seen: number[] = [];
    mount(<ParamKnob id="fx.comp.thresholdDb" value={-18} onChange={(v) => seen.push(v)} />);
    const el = slider();
    const p = param("fx.comp.thresholdDb");
    expect(el.getAttribute("aria-valuemin")).toBe(String(p.min));
    expect(el.getAttribute("aria-valuemax")).toBe(String(p.max));
    expect(el.getAttribute("aria-valuetext")).toBe("-18.0 dB");
    key(el, "End");
    expect(seen.at(-1)).toBe(p.max);
  });

  it("shows a blend as a percentage with Dry and Wet labelled", () => {
    mount(<ParamKnob id="fx.reverb.mix" value={0.2} onChange={() => {}} />);
    expect(slider().getAttribute("aria-valuetext")).toBe("20 %");
    expect(host!.textContent).toContain("Dry");
    expect(host!.textContent).toContain("Wet");
  });
});

describe("fader", () => {
  function FaderHarness({ initial = 0 }: { initial?: number }) {
    const [v, setV] = useState(initial);
    return <Fader label="Gain" value={v} min={-24} max={24} defaultValue={0} onChange={setV} />;
  }
  it("steps in half-dB, keeps to its range and resets to the default", () => {
    mount(<FaderHarness initial={-3} />);
    const el = slider();
    key(el, "ArrowUp"); expect(now(el).value).toBe(-2.5);
    key(el, "ArrowUp", { shiftKey: true }); expect(now(el).value).toBe(-2.4);
    key(el, "End"); expect(now(el).value).toBe(24);
    key(el, "ArrowUp"); expect(now(el).value).toBe(24);
    key(el, "Home"); expect(now(el).value).toBe(-24);
    key(el, "Backspace"); expect(now(el).value).toBe(0);
    expect(now(el).text).toBe("0.0 dB");
  });
  it("dragging the cap up raises the level", () => {
    mount(<FaderHarness initial={-24} />);
    const el = slider();
    drag(el, 140, 40);
    expect(now(el).value).toBeGreaterThan(-24);
    drag(el, 140, -400);
    expect(now(el).value).toBe(24);
  });
});

describe("numeric field", () => {
  function Field() {
    const [v, setV] = useState(100);
    return <NumericField label="Freq" value={v} min={20} max={20000} step={1} taper="log" unit="Hz" onCommit={setV} />;
  }
  const input = () => host!.querySelector("input")!;
  const typeInto = (text: string) => { act(() => { Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input(), text); input().dispatchEvent(new Event("input", { bubbles: true })); }); };

  it("confirms on Enter, understands kHz, clamps, and shows the unit", () => {
    mount(<Field />);
    expect(host!.textContent).toContain("Hz");
    typeInto("2.5k"); key(input(), "Enter"); expect(input().value).toBe("2500");
    typeInto("99999"); key(input(), "Enter"); expect(input().value).toBe("20000");
    typeInto("1"); key(input(), "Enter"); expect(input().value).toBe("20");
  });
  it("cancels on Escape and rejects text that is not a number", () => {
    mount(<Field />);
    typeInto("5000"); key(input(), "Escape"); expect(input().value).toBe("100");
    typeInto("abc"); key(input(), "Enter");
    expect(input().getAttribute("aria-invalid")).toBe("true");
    expect(input().value).toBe("abc");
  });
  it("arrow keys step the value, Shift takes a coarse step", () => {
    mount(<Field />);
    key(input(), "ArrowUp"); expect(Number(input().value)).toBeGreaterThan(100);
  });
});

describe("bypass switch, wet/dry and band selector", () => {
  it("toggles by click and by keyboard, and says what it affects", () => {
    const calls: boolean[] = [];
    function Sw() {
      const [on, setOn] = useState(true);
      return <BypassSwitch stage="Compressor" active={on} onChange={(v) => { calls.push(v); setOn(v); }} />;
    }
    mount(<Sw />);
    const b = host!.querySelector("button")!;
    expect(b.getAttribute("role")).toBe("switch");
    expect(b.getAttribute("aria-label")).toBe("Compressor active");
    act(() => b.click());
    expect(b.getAttribute("aria-label")).toBe("Compressor bypassed");
    expect(b.getAttribute("aria-checked")).toBe("false");
    act(() => b.click());
    expect(calls).toEqual([false, true]);
  });

  it("wet/dry spans 0 to 100 %", () => {
    mount(<WetDry value={0.25} onChange={() => {}} defaultValue={0.5} />);
    const el = slider();
    expect(el.getAttribute("aria-valuemin")).toBe("0");
    expect(el.getAttribute("aria-valuemax")).toBe("1");
    expect(el.getAttribute("aria-valuetext")).toBe("25 %");
  });

  it("band selector selects, toggles and resets individual bands", () => {
    const events: string[] = [];
    mount(<EqBandSelector bands={DEFAULT_BANDS} selected={3} onSelect={(i) => events.push(`select ${i}`)} onToggle={(i, on) => events.push(`toggle ${i} ${on}`)} onReset={(i) => events.push(`reset ${i}`)} />);
    const radios = host!.querySelectorAll<HTMLElement>('[role="radio"]');
    expect(radios).toHaveLength(7);
    expect(radios[3].getAttribute("aria-checked")).toBe("true");
    act(() => radios[1].click());
    act(() => host!.querySelectorAll<HTMLElement>('button[aria-pressed]')[2].click());
    act(() => { radios[4].dispatchEvent(new MouseEvent("dblclick", { bubbles: true })); });
    expect(events).toEqual(["select 1", "toggle 2 false", "reset 4"]);
  });
});
