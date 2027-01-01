import { describe, expect, it, vi } from "vitest";
import { initialPreviewAppProxy, PREVIEW_APP_PROXY_KEY, readPreviewAppProxyStrict, writePreviewAppProxy } from "./applicationProxyStorage";

describe("independent browser preview application proxy storage", () => {
  it("reconstructs the committed settings with an independent reader after renderer reload", () => {
    const cells = new Map<string, string>();
    const writer = { setItem: (key: string, value: string) => cells.set(key, value) };
    const reader = { getItem: (key: string) => cells.get(key) ?? null };
    const saved = { ...initialPreviewAppProxy(), enabled: true, host: "127.0.0.1", port: 8111 };
    expect(readPreviewAppProxyStrict(reader)).toEqual(initialPreviewAppProxy());
    writePreviewAppProxy(saved, writer);
    expect(readPreviewAppProxyStrict({ ...reader })).toEqual(saved);
    expect(cells.get(PREVIEW_APP_PROXY_KEY)).not.toContain("editId");
  });
  it("does not persist a raw password reference or username", () => {
    const writer = { setItem: vi.fn() };
    expect(() => writePreviewAppProxy({ ...initialPreviewAppProxy(), password_ref: "vault:fixture" }, writer)).toThrow();
    expect(() => writePreviewAppProxy({ ...initialPreviewAppProxy(), username: "raw-user" }, writer)).toThrow();
    expect(writer.setItem).not.toHaveBeenCalled();
  });
  it("fails closed on malformed saved data and surfaces failed writes", () => {
    const reader = { getItem: () => JSON.stringify({ ...initialPreviewAppProxy(), enabled: true, port: -1 }) };
    expect(() => readPreviewAppProxyStrict(reader)).toThrow("proxy-preview-storage");
    expect(() => readPreviewAppProxyStrict({ getItem: () => "{broken" })).toThrow();
    expect(() => writePreviewAppProxy(initialPreviewAppProxy(), {
      setItem: () => { throw new Error("quota"); },
    })).toThrow("quota");
  });
});
