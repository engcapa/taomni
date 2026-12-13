import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.hoisted(() => vi.fn(async () => undefined));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
}));

import {
  installGlobalErrorHandlers,
  reportFrontendError,
  resetFrontendDiagnosticsForTests,
} from "./frontendDiagnostics";

describe("frontendDiagnostics", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date("2026-12-13T00:00:00Z"));
    resetFrontendDiagnosticsForTests();
    invokeMock.mockClear();
  });

  afterEach(() => {
    resetFrontendDiagnosticsForTests();
    vi.useRealTimers();
  });

  it("reports sanitized structured errors and deduplicates repeats within the cooldown window", () => {
    const err = new TypeError("Cannot read properties of undefined");
    reportFrontendError({
      phase: "plugin",
      error: err,
      componentStack: "  at PluginRoot\n  at Pane  ",
      pluginSlug: "taoffice-word",
    });

    expect(invokeMock).toHaveBeenCalledTimes(1);
    expect(invokeMock).toHaveBeenCalledWith(
      "frontend_error_report",
      expect.objectContaining({
        phase: "plugin",
        name: "TypeError",
        message: "Cannot read properties of undefined",
        componentStack: "at PluginRoot\n  at Pane",
        pluginSlug: "taoffice-word",
      }),
    );

    // Same error within 10s is suppressed.
    reportFrontendError({ phase: "plugin", error: err, pluginSlug: "taoffice-word" });
    expect(invokeMock).toHaveBeenCalledTimes(1);

    // After 10s it is reported again.
    vi.advanceTimersByTime(10_000);
    reportFrontendError({ phase: "plugin", error: err, pluginSlug: "taoffice-word" });
    expect(invokeMock).toHaveBeenCalledTimes(2);
  });

  it("enforces per-minute burst cap and swallows IPC rejections safely", () => {
    invokeMock.mockRejectedValue(new Error("ipc offline"));
    for (let i = 0; i < 15; i += 1) {
      expect(() =>
        reportFrontendError({ phase: "ui", error: new Error(`burst-${i}`) }),
      ).not.toThrow();
    }
    expect(invokeMock).toHaveBeenCalledTimes(10);

    vi.advanceTimersByTime(60_000);
    reportFrontendError({ phase: "ui", error: new Error("after-window") });
    expect(invokeMock).toHaveBeenCalledTimes(11);
  });

  it("installs window error and unhandledrejection listeners once per window", () => {
    const fakeTarget = new EventTarget() as unknown as Window;
    installGlobalErrorHandlers(fakeTarget);
    installGlobalErrorHandlers(fakeTarget);

    fakeTarget.dispatchEvent(
      new ErrorEvent("error", { error: new RangeError("bad index"), message: "bad index" }),
    );
    expect(invokeMock).toHaveBeenCalledWith(
      "frontend_error_report",
      expect.objectContaining({
        phase: "window",
        name: "RangeError",
        message: "bad index",
      }),
    );

    const rejection = new Event("unhandledrejection") as Event & { reason?: unknown };
    rejection.reason = "network timeout";
    fakeTarget.dispatchEvent(rejection);
    expect(invokeMock).toHaveBeenCalledWith(
      "frontend_error_report",
      expect.objectContaining({
        phase: "promise",
        message: "network timeout",
      }),
    );
  });
});
