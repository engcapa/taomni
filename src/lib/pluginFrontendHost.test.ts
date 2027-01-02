import * as React from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { deferred } from "./tests/pluginFrontendHarness";
import { requestBrowserWorkbench } from "./browserWorkbenchActivation";
import { createPluginFrontendApi, installPluginFrontendHost } from "./pluginFrontendHost";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), cancel: vi.fn().mockResolvedValue(true), open: vi.fn() }));
vi.mock("./webLinks/openWebLink", () => ({ openWebLink: mocks.open }));
vi.mock(import("./ipc/plugin"), async (original) => ({
  ...await original(), invokePlugin: mocks.invoke, cancelPluginRequest: mocks.cancel,
}));

beforeEach(() => { mocks.invoke.mockReset(); mocks.cancel.mockClear(); mocks.open.mockReset(); });

describe("shared module host and activation-scoped requests", () => {
  it("publishes the renderer's existing React instance and freezes the SDK", () => {
    const host = installPluginFrontendHost();
    expect(host.sandboxedModuleDocuments).toBe(true);
    expect(host.React).toBe(React);
    expect(host.React.useState).toBe(React.useState);
    expect(host.formatShortcutDisplay("Mod+F", true)).toBe("⌘F");
    expect(host.formatShortcutDisplay("Mod+F", false)).toBe("Ctrl+F");
    expect(installPluginFrontendHost()).toBe(host);
    expect(Object.isFrozen(host)).toBe(true);
    expect(Object.getOwnPropertyDescriptor(globalThis, "__taomniHost")?.writable).toBe(false);
  });

  it("delivers explicit browser entries only to the matching live main tab without replay", () => {
    let current = true;
    const api = createPluginFrontendApi("tao-browser", () => current, "plugin-owner");
    const show = vi.fn();
    requestBrowserWorkbench("plugin-owner");
    const stop = api.onBrowserWorkbenchRequested!(show);
    requestBrowserWorkbench("plugin-other");
    expect(show).not.toHaveBeenCalled();
    requestBrowserWorkbench("plugin-owner");
    expect(show).toHaveBeenCalledOnce();
    current = false;
    requestBrowserWorkbench("plugin-owner");
    expect(show).toHaveBeenCalledOnce();
    current = true;
    stop();
    requestBrowserWorkbench("plugin-owner");
    expect(show).toHaveBeenCalledOnce();
    api.onBrowserWorkbenchRequested!(show);
    api.dispose();
    requestBrowserWorkbench("plugin-owner");
    expect(show).toHaveBeenCalledOnce();

    for (const [slug, id] of [["tao-browser", "settings-tao-browser"], ["hello-plugin", "plugin-owner"]]) {
      const other = createPluginFrontendApi(slug, () => true, id);
      expect(other.onBrowserWorkbenchRequested).toBeUndefined();
      other.dispose();
    }
  });

  it("pins ordinary web links to the signed provider and cancels an unmounted caller", async () => {
    const pending = deferred<unknown>();
    mocks.open.mockReturnValueOnce(pending.promise);
    const api = createPluginFrontendApi("hello-plugin", () => true);
    const result = api.openBrowserLink!("https://example.test/a");
    await vi.waitFor(() => expect(mocks.open).toHaveBeenCalledTimes(1));
    const [request] = mocks.open.mock.calls[0];
    expect(request).toEqual({
      href: "https://example.test/a", moduleId: "taomni-plugin-hello-plugin",
      source: "signed-module", signal: expect.any(AbortSignal), isValid: expect.any(Function),
    });
    expect(request.isValid()).toBe(true);
    api.dispose();
    expect(request.signal.aborted).toBe(true);
    expect(request.isValid()).toBe(false);
    pending.resolve({ ok: true, handled: "cancel" });
    await expect(result).rejects.toMatchObject({ name: "AbortError" });
    await expect(api.openBrowserLink!("https://example.test/b")).rejects.toMatchObject({ name: "AbortError" });
    expect(mocks.open).toHaveBeenCalledTimes(1);
    expect(mocks.invoke).not.toHaveBeenCalled();
  });

  it("rejects a stale owner and surfaces only the bounded link status on failure", async () => {
    let current = true;
    const api = createPluginFrontendApi("hello-plugin", () => current);
    mocks.open.mockResolvedValueOnce({ ok: false, code: "system-failed", error: "https://private.example/" });
    await expect(api.openBrowserLink!("https://example.test/a")).rejects.toThrow(/^system-failed$/);
    current = false;
    await expect(api.openBrowserLink!("https://example.test/b")).rejects.toMatchObject({ name: "AbortError" });
    expect(mocks.open).toHaveBeenCalledTimes(1);
    api.dispose();
  });

  it("binds requests to the selected owner and rejects a result from a revoked activation", async () => {
    let current = true;
    const pending = deferred<unknown>();
    mocks.invoke.mockReturnValue(pending.promise);
    const api = createPluginFrontendApi("hello-plugin", () => current);
    const result = api.invoke("hello/read", { slug: "other" });
    expect(mocks.invoke).toHaveBeenCalledWith("hello-plugin", "hello/read", { slug: "other" }, { requestId: expect.any(String) });
    current = false;
    pending.resolve({ values: ["stale"] });
    await expect(result).rejects.toMatchObject({ name: "AbortError" });
    await expect(api.invoke("hello/read")).rejects.toMatchObject({ name: "AbortError" });
    expect(mocks.invoke).toHaveBeenCalledTimes(1);
  });

  it("unmount cancels pending native work and settles the caller before a late reply", async () => {
    const pending = deferred<unknown>();
    mocks.invoke.mockReturnValue(pending.promise);
    const api = createPluginFrontendApi("hello-plugin", () => true);
    const result = api.invoke("hello/read");
    api.dispose();
    await expect(result).rejects.toMatchObject({ name: "AbortError" });
    expect(mocks.cancel).toHaveBeenCalledWith("hello-plugin", mocks.invoke.mock.calls[0][3].requestId);
    pending.resolve({ values: ["late"] });
    await expect(api.invoke("hello/read")).rejects.toMatchObject({ name: "AbortError" });
  });

  it("supports caller cancellation without disposing other requests", async () => {
    const pending = deferred<unknown>();
    mocks.invoke.mockReturnValueOnce(pending.promise).mockResolvedValueOnce({ values: [] });
    const api = createPluginFrontendApi("hello-plugin", () => true);
    const controller = new AbortController();
    const result = api.invoke("hello/read", undefined, { signal: controller.signal });
    controller.abort();
    await expect(result).rejects.toMatchObject({ name: "AbortError" });
    await expect(api.invoke("hello/read")).resolves.toEqual({ values: [] });
    pending.resolve(null);
    api.dispose();
    expect(mocks.cancel).toHaveBeenCalledTimes(1);
  });

  it("releases an active tab's resources once without cancelling the cleanup RPC", () => {
    mocks.invoke.mockResolvedValue(null);
    const api = createPluginFrontendApi("taoffice-excel", () => true);
    const close = api.deferCleanup!("workbook/close", { id: "session" });
    api.dispose();
    close();
    expect(mocks.invoke).toHaveBeenCalledExactlyOnceWith(
      "taoffice-excel", "workbook/close", { id: "session" }, { requestId: expect.any(String) },
    );
    expect(mocks.cancel).not.toHaveBeenCalled();
  });

  it("leaves resource cleanup to the host when the module activation has ended", () => {
    let current = true;
    const api = createPluginFrontendApi("taoffice-excel", () => current);
    api.deferCleanup!("workbook/close", { id: "previous" });
    current = false;
    api.dispose();
    expect(mocks.invoke).not.toHaveBeenCalled();
  });

  it("retains structured native RPC codes and readable recovery advice, then permits a fresh request", async () => {
    const rejection = { code: -32004, message: "MODULE_HOST_NOEXEC: choose an executable XDG_DATA_HOME", data: { retryable: true } };
    mocks.invoke.mockRejectedValueOnce(rejection).mockResolvedValueOnce({ values: ["preserved"] });
    const api = createPluginFrontendApi("hello-plugin", () => true);
    const result = api.invoke("hello/read");
    await expect(result).rejects.toMatchObject({ code: -32004, message: rejection.message, data: rejection.data, cause: rejection });
    await expect(result.catch((error) => error.cause)).resolves.toBe(rejection);
    await expect(result.catch(String)).resolves.toContain("MODULE_HOST_NOEXEC");
    await expect(api.invoke("hello/read")).resolves.toEqual({ values: ["preserved"] });
    api.dispose();
    expect(mocks.cancel).not.toHaveBeenCalled();
  });
});
