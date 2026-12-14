import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.hoisted(() => vi.fn<(...args: unknown[]) => Promise<undefined>>(async () => undefined));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
}));

import {
  installGlobalErrorHandlers,
  reportFrontendError,
  resetFrontendDiagnosticsForTests,
  sanitizeDiagnosticText,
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

  it("never serializes arbitrary rejection objects, circular objects, or throwing getters", () => {
    const sensitiveRejection: Record<string, unknown> = {
      code: "E_AUTH_FAIL",
      status: 401,
      token: "SENSITIVE_TOKEN_VALUE",
      password: "SENSITIVE_PASSWORD",
      headers: { Authorization: "Bearer SUPER_SECRET" },
      payload: { email: "alice@example.com" },
    };
    sensitiveRejection.self = sensitiveRejection;

    reportFrontendError({ phase: "promise", error: sensitiveRejection });
    expect(invokeMock).toHaveBeenCalledTimes(1);
    const firstPayload = JSON.stringify(invokeMock.mock.calls[0][1]);
    expect(firstPayload).not.toContain("SENSITIVE_TOKEN_VALUE");
    expect(firstPayload).not.toContain("SENSITIVE_PASSWORD");
    expect(firstPayload).not.toContain("SUPER_SECRET");
    expect(firstPayload).not.toContain("alice@example.com");
    expect(invokeMock.mock.calls[0][1]).toMatchObject({
      phase: "promise",
      name: "NonErrorRejection",
      message: "Non-error rejection (code=E_AUTH_FAIL, status=401)",
    });

    const hostile = {
      get name() {
        throw new Error("getter-boom");
      },
      get message() {
        throw new Error("secret-getter-boom");
      },
      secret: "NEVER_LEAK_ME",
    };
    expect(() => reportFrontendError({ phase: "ui", error: hostile })).not.toThrow();
    const secondPayload = JSON.stringify(invokeMock.mock.calls[1][1]);
    expect(secondPayload).not.toContain("NEVER_LEAK_ME");
    expect(secondPayload).not.toContain("secret-getter-boom");
    expect(secondPayload).toContain("unreadable-property");
  });

  it("redacts paths, URLs, headers, and tokens in Error messages and stacks before IPC", () => {
    const err = new Error(
      "Failed /home/ and /home/LIN_SECRET/proj/a.ts and D:\\Users\\张 三\\docs\\b.txt and https://bob:PW_SECRET@host.local/api?access_token=TOK_SECRET&page=2 Authorization: Bearer BEARER_SECRET",
    );
    err.stack = "Error: boom\n    at file:///E:/Users/Jane Doe/src/App.tsx:42:9\n    at /Users/MAC_SECRET/app.js:1:1";

    reportFrontendError({ phase: "ui", error: err, pluginSlug: "taoffice-pdf" });
    expect(invokeMock).toHaveBeenCalledTimes(1);
    const args = invokeMock.mock.calls[0][1] as Record<string, string>;
    const serialized = JSON.stringify(args);
    for (const marker of ["LIN_SECRET", "张 三", "PW_SECRET", "TOK_SECRET", "BEARER_SECRET", "Jane Doe", "MAC_SECRET"]) {
      expect(serialized).not.toContain(marker);
    }
    expect(args.message).toContain("~/proj/a.ts");
    expect(args.message).toContain("~\\docs\\b.txt");
    expect(args.message).toContain("https://[redacted]@host.local/api?access_token=[redacted]&page=2");
    expect(args.stack).toContain("file:///~/src/App.tsx:42:9");
    expect(args.stack).toContain("~/app.js:1:1");
  });

  it("sanitizes long strings before truncation and preserves non-sensitive locations", () => {
    const out = sanitizeDiagnosticText("at /home/ /home/USER_A/a.ts and C:/Users/USER_B/b.ts");
    expect(out).toBe("at /home/ ~/a.ts and ~/b.ts");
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
