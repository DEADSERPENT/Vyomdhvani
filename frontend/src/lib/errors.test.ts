import { describe, expect, it } from "vitest";
import { friendlyError, isDeviceUnavailable } from "./errors";

describe("friendlyError", () => {
  it("rewrites the raw endpoint error so no GUID is shown", () => {
    const raw = "no active render device matches '{0.0.0.00000000}.{9bc1f192-0581-405e-bee9-fd96d5074660}'";
    const out = friendlyError(raw);
    expect(out).toMatch(/not available/);
    expect(out).not.toMatch(/9bc1f192|\{0\.0\.0/);
    expect(isDeviceUnavailable(raw)).toBe(true);
  });

  it("accepts the new backend wording as the same condition", () => {
    expect(isDeviceUnavailable("The selected output device is not available. It may be unplugged or disabled, or its ID changed after a driver update.")).toBe(true);
  });

  it("masks endpoint IDs inside other messages", () => {
    const out = friendlyError("stream failed on {0.0.0.00000000}.{9bc1f192-0581-405e-bee9-fd96d5074660}: unexpected");
    expect(out).toBe("stream failed on the selected device: unexpected");
  });

  it("explains known HRESULTs and leaves unknown messages alone", () => {
    expect(friendlyError("Initialize failed (HRESULT 0x88890004)")).toMatch(/removed or reset/);
    expect(friendlyError("The file is damaged")).toBe("The file is damaged");
    expect(isDeviceUnavailable("The file is damaged")).toBe(false);
  });
});
