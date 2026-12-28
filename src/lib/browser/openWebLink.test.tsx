import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { t } from "../i18n";
import {
  BROWSER_PREFERENCES_DOM_EVENT,
  buildWebLinkMenuItems,
  copyWebLink,
  getCachedLinkTarget,
  getDefaultLinkTarget,
  isMailtoHref,
  isWebLinkHref,
  openWebLink,
  refreshDefaultLinkTarget,
  resetWebLinkState,
  useWebLinkMenu,
  validateWebLinkHref,
  webLinkHostLabel,
  WEB_LINK_MENU_TEST_IDS,
} from "./openWebLink";

const mocks = vi.hoisted(() => ({
  browserRequestOpen: vi.fn(),
  browserLinkTargetRead: vi.fn(),
  listenBrowserPreferences: vi.fn(),
  openExternalUrl: vi.fn(),
  applyBrowserOpenDisposition: vi.fn(),
  clipboardWriteText: vi.fn(),
}));

vi.mock("../ipc/browser", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../ipc/browser")>();
  return {
    ...actual,
    browserRequestOpen: mocks.browserRequestOpen,
    browserLinkTargetRead: mocks.browserLinkTargetRead,
    listenBrowserPreferences: mocks.listenBrowserPreferences,
  };
});
vi.mock("../sftp", () => ({ openExternalUrl: mocks.openExternalUrl }));
vi.mock("./openBrowser", () => ({ applyBrowserOpenDisposition: mocks.applyBrowserOpenDisposition }));

const OPEN_RESULT = { operationId: "op-1", disposition: "opened" as const };
let preferenceListeners: Array<(event: { revision: number }) => void> = [];

function setClipboard(value: unknown): void {
  Object.defineProperty(navigator, "clipboard", { value, configurable: true });
}

beforeEach(() => {
  resetWebLinkState();
  preferenceListeners = [];
  vi.clearAllMocks();
  mocks.browserLinkTargetRead.mockResolvedValue({ linkTarget: "internal", revision: 1 });
  mocks.browserRequestOpen.mockResolvedValue(OPEN_RESULT);
  mocks.openExternalUrl.mockResolvedValue(undefined);
  mocks.listenBrowserPreferences.mockImplementation(async (handler: (event: { revision: number }) => void) => {
    preferenceListeners.push(handler);
    return () => {
      preferenceListeners = preferenceListeners.filter((entry) => entry !== handler);
    };
  });
  mocks.clipboardWriteText.mockResolvedValue(undefined);
  setClipboard({ writeText: mocks.clipboardWriteText });
});

afterEach(() => {
  cleanup();
  resetWebLinkState();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("openWebLink input validation", () => {
  it.each([
    "https://example.test/docs?q=1#part",
    "http://example.test:8080/path",
    "  https://example.test/trimmed  ",
  ])("accepts complete absolute HTTP(S) link %s", async (href) => {
    const result = await openWebLink({ href, source: "markdown" });
    expect(result.ok).toBe(true);
    if (result.ok) expect(result.target).toBe("internal");
    expect(mocks.browserRequestOpen).toHaveBeenCalledTimes(1);
    expect(mocks.browserRequestOpen.mock.calls[0]![0]).toMatchObject({
      source: "markdown",
      resource: { kind: "web", url: href.trim() },
    });
  });

  it.each([
    ["javascript:alert(1)", "unsupported-scheme"],
    ["data:text/html,<b>x</b>", "unsupported-scheme"],
    ["file:///etc/passwd", "unsupported-scheme"],
    ["blob:https://example.test/id", "unsupported-scheme"],
    ["tauri://localhost/index.html", "unsupported-scheme"],
    ["mailto:dev@example.test", "unsupported-scheme"],
    ["ftp://example.test/file", "unsupported-scheme"],
    ["https://user:pass@example.test/", "credentials"],
    ["https://example.test/\u0000x", "control"],
    ["/absolute/path.md", "invalid"],
    ["relative/file.md", "invalid"],
    ["#anchor", "invalid"],
    ["", "empty"],
    ["https://taomni.localhost/", "reserved-address"],
    ["http://localhost:1980/control", "reserved-address"],
    ["http://169.254.169.254/latest", "reserved-address"],
  ])("rejects %s as invalid URL (%s) without searching or opening", async (href, reason) => {
    const result = await openWebLink({ href, source: "markdown" });
    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.code).toBe("invalid-url");
    expect(result.reason).toBe(reason);
    expect(result.retryable).toBe(false);
    expect(result.error).toBe(t("links.invalidUrl"));
    if (href) expect(result.error).not.toContain(href);
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();
    expect(mocks.openExternalUrl).not.toHaveBeenCalled();
  });

  it("never places the URL or its parameters into error text", async () => {
    const href = "https://example.test/private/report?token=top-secret-42";
    const invalid = await openWebLink({ href: "not a url " + href, source: "settings" });
    expect(invalid.ok).toBe(false);
    if (!invalid.ok) {
      expect(invalid.error).not.toContain("top-secret-42");
      expect(invalid.error).not.toContain("example.test");
    }
    mocks.openExternalUrl.mockRejectedValueOnce(new Error(`failed to launch ${href}`));
    const system = await openWebLink({ href, source: "settings", target: "system" });
    expect(system.ok).toBe(false);
    if (!system.ok) {
      expect(system.error).toBe(t("links.systemFailed"));
      expect(system.error).not.toContain("top-secret-42");
      expect(system.reason ?? "").not.toContain("top-secret-42");
      expect(system.reason ?? "").not.toContain("example.test");
    }
  });

  it("exposes small classification helpers for callers", () => {
    expect(isWebLinkHref("https://example.test/a")).toBe(true);
    expect(isWebLinkHref("mailto:dev@example.test")).toBe(false);
    expect(isWebLinkHref("./local.md")).toBe(false);
    expect(isMailtoHref("mailto:dev@example.test")).toBe(true);
    expect(isMailtoHref("https://example.test")).toBe(false);
    expect(validateWebLinkHref("https://example.test/a b").ok).toBe(true);
    expect(webLinkHostLabel("https://example.test/path?secret=1")).toBe("example.test");
    expect(webLinkHostLabel("not-a-url")).toBe("");
  });
});

describe("openWebLink target resolution", () => {
  it("does not dispatch an earlier preference after a newer preference event", async () => {
    let finish!: (value: { linkTarget: string; revision: number }) => void;
    mocks.browserLinkTargetRead.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    const pending = openWebLink({ href: "https://example.test/old", source: "workspace" });
    await vi.waitFor(() => expect(finish).toBeTypeOf("function"));
    mocks.browserLinkTargetRead.mockResolvedValue({ linkTarget: "internal", revision: 8 });
    window.dispatchEvent(new CustomEvent(BROWSER_PREFERENCES_DOM_EVENT));
    await waitFor(() => expect(getCachedLinkTarget()).toBe("internal"));
    finish({ linkTarget: "system", revision: 7 });
    expect(await pending).toMatchObject({ ok: false, code: "source-changed" });
    expect(getCachedLinkTarget()).toBe("internal");
    expect(mocks.openExternalUrl).not.toHaveBeenCalled();
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();
    expect(await openWebLink({ href: "https://example.test/old", source: "workspace" }))
      .toMatchObject({ ok: true, target: "internal" });
  });

  it("discards an unresolved preference on reset and releases the prior listener", async () => {
    let finish!: (value: { linkTarget: string; revision: number }) => void;
    mocks.browserLinkTargetRead.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    const pending = openWebLink({ href: "https://example.test/previous", source: "workspace" });
    await vi.waitFor(() => expect(finish).toBeTypeOf("function"));
    await Promise.resolve();
    resetWebLinkState();
    finish({ linkTarget: "system", revision: 1 });
    expect(await pending).toMatchObject({ ok: false, code: "source-changed" });
    expect(preferenceListeners).toHaveLength(0);
    expect(getCachedLinkTarget()).toBeNull();
    expect(mocks.openExternalUrl).not.toHaveBeenCalled();
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();
  });

  it("reads the committed preference and routes the default to the built-in browser", async () => {
    mocks.browserLinkTargetRead.mockResolvedValue({ linkTarget: "internal", revision: 3 });
    const result = await openWebLink({ href: "https://example.test/a", source: "workspace", requestId: "g-1" });
    expect(result).toMatchObject({ ok: true, target: "internal", requestId: "g-1" });
    expect(mocks.browserLinkTargetRead).toHaveBeenCalledTimes(1);
    expect(mocks.openExternalUrl).not.toHaveBeenCalled();
    expect(mocks.browserRequestOpen).toHaveBeenCalledWith({
      requestId: "g-1",
      source: "workspace",
      resource: { kind: "web", url: "https://example.test/a" },
    });
    expect(mocks.applyBrowserOpenDisposition).toHaveBeenCalledWith(OPEN_RESULT);
  });

  it("follows a system preference and applies disposition only for internal opens", async () => {
    mocks.browserLinkTargetRead.mockResolvedValue({ linkTarget: "system", revision: 4 });
    const result = await openWebLink({ href: "https://example.test/a", source: "workspace" });
    expect(result).toMatchObject({ ok: true, target: "system" });
    expect(mocks.openExternalUrl).toHaveBeenCalledWith("https://example.test/a");
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();
    expect(mocks.applyBrowserOpenDisposition).not.toHaveBeenCalled();
  });

  it("lets an explicit one-time override win without rewriting the preference", async () => {
    mocks.browserLinkTargetRead.mockResolvedValue({ linkTarget: "internal", revision: 5 });
    const system = await openWebLink({ href: "https://example.test/a", source: "markdown", target: "system" });
    expect(system).toMatchObject({ ok: true, target: "system" });
    expect(mocks.openExternalUrl).toHaveBeenCalledTimes(1);
    expect(mocks.browserLinkTargetRead).not.toHaveBeenCalled();

    mocks.openExternalUrl.mockClear();
    const internal = await openWebLink({ href: "https://example.test/a", source: "markdown", target: "internal" });
    expect(internal).toMatchObject({ ok: true, target: "internal" });
    expect(mocks.browserRequestOpen).toHaveBeenCalledTimes(1);
    expect(mocks.openExternalUrl).not.toHaveBeenCalled();
  });

  it("treats explicit \"default\" like an omitted target", async () => {
    mocks.browserLinkTargetRead.mockResolvedValue({ linkTarget: "system", revision: 6 });
    const result = await openWebLink({ href: "https://example.test/a", source: "settings", target: "default" });
    expect(result).toMatchObject({ ok: true, target: "system" });
    expect(mocks.openExternalUrl).toHaveBeenCalledTimes(1);
  });

  it("keeps the last confirmed value and refreshes it on browser://preferences events", async () => {
    mocks.browserLinkTargetRead.mockResolvedValueOnce({ linkTarget: "internal", revision: 1 });
    expect(await getDefaultLinkTarget()).toBe("internal");
    await refreshDefaultLinkTarget();
    expect(getCachedLinkTarget()).toBe("internal");
    expect(getDefaultLinkTarget()).toBe("internal");

    // A preference event refreshes the cache; the next open uses the new value.
    mocks.browserLinkTargetRead.mockResolvedValue({ linkTarget: "system", revision: 2 });
    await act(async () => {
      preferenceListeners.forEach((listener) => listener({ revision: 2 }));
      await Promise.resolve();
    });
    await waitFor(() => expect(getCachedLinkTarget()).toBe("system"));
    mocks.browserRequestOpen.mockClear();
    const result = await openWebLink({ href: "https://example.test/a", source: "terminal" });
    expect(result).toMatchObject({ ok: true, target: "system" });
    expect(mocks.openExternalUrl).toHaveBeenCalledTimes(1);
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();

    // The main window forwards browser preferences as a DOM event as well.
    mocks.browserLinkTargetRead.mockResolvedValue({ linkTarget: "internal", revision: 3 });
    await act(async () => {
      window.dispatchEvent(new CustomEvent(BROWSER_PREFERENCES_DOM_EVENT, { detail: { revision: 3 } }));
      await Promise.resolve();
    });
    await waitFor(() => expect(getCachedLinkTarget()).toBe("internal"));
  });

  it("fails in place when the preference cannot be read and nothing was confirmed yet", async () => {
    mocks.browserLinkTargetRead.mockRejectedValue(new Error("preference read failed for https://example.test/?secret=1"));
    const result = await openWebLink({ href: "https://example.test/a", source: "workspace" });
    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.code).toBe("preferences-failed");
    expect(result.retryable).toBe(true);
    expect(result.error).toBe(t("links.preferencesFailed"));
    expect(result.error).not.toContain("secret");
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();
    expect(mocks.openExternalUrl).not.toHaveBeenCalled();

    // Explicit retry re-reads the preference and succeeds once it recovers.
    mocks.browserLinkTargetRead.mockResolvedValue({ linkTarget: "internal", revision: 1 });
    const retried = await openWebLink({ href: "https://example.test/a", source: "workspace" });
    expect(retried).toMatchObject({ ok: true, target: "internal" });
  });

  it("keeps the last confirmed value when a later preference read fails", async () => {
    mocks.browserLinkTargetRead.mockResolvedValueOnce({ linkTarget: "system", revision: 1 });
    await refreshDefaultLinkTarget();
    mocks.browserLinkTargetRead.mockRejectedValue(new Error("temporary failure"));
    const state = await refreshDefaultLinkTarget();
    expect(state).toMatchObject({ target: "system", confirmed: false, stale: true });
    const result = await openWebLink({ href: "https://example.test/a", source: "workspace" });
    expect(result).toMatchObject({ ok: true, target: "system" });
    expect(mocks.openExternalUrl).toHaveBeenCalledTimes(1);
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();
  });

  it("dispatches one system open for an external authorization flow without an internal page", async () => {
    mocks.browserLinkTargetRead.mockResolvedValue({ linkTarget: "system", revision: 7 });
    const url = "https://accounts.example.test/oauth/authorize?client_id=qa&state=xyz";
    const result = await openWebLink({ href: url, source: "settings", requestId: "auth-gesture" });
    expect(result).toMatchObject({ ok: true, target: "system", requestId: "auth-gesture" });
    expect(mocks.openExternalUrl).toHaveBeenCalledTimes(1);
    expect(mocks.openExternalUrl).toHaveBeenCalledWith(url);
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();
    expect(mocks.applyBrowserOpenDisposition).not.toHaveBeenCalled();

    // The same gesture cannot launch the external flow twice.
    const duplicate = await openWebLink({ href: url, source: "settings", requestId: "auth-gesture" });
    expect(duplicate).toMatchObject({ ok: true, target: "system", deduplicated: true });
    expect(mocks.openExternalUrl).toHaveBeenCalledTimes(1);
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();
  });

  it("keeps external auth, mailto, file paths and credentials out of the internal browser", async () => {
    const cases: Array<[string, string]> = [
      ["https://user:secret@example.test/private", "credentials"],
      ["mailto:dev@example.test?subject=hello", "unsupported-scheme"],
      ["file:///tmp/report.html", "unsupported-scheme"],
      ["/tmp/report.html", "invalid"],
      ["./relative/report.html", "invalid"],
      ["#section", "invalid"],
    ];
    for (const [href, reason] of cases) {
      for (const target of ["internal", "system"] as const) {
        const result = await openWebLink({ href, source: "mail", target });
        expect(result.ok).toBe(false);
        if (result.ok) continue;
        expect(result.code).toBe("invalid-url");
        expect(result.reason).toBe(reason);
        expect(result.retryable).toBe(false);
        expect(result.error).not.toContain("secret");
      }
    }
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();
    expect(mocks.openExternalUrl).not.toHaveBeenCalled();
    expect(mocks.applyBrowserOpenDisposition).not.toHaveBeenCalled();
  });
});

describe("openWebLink failure isolation and retry", () => {
  it("never calls the system path when the internal open fails and stays retryable", async () => {
    mocks.browserRequestOpen.mockRejectedValueOnce({ code: "TIMEOUT", retryable: true });
    const failed = await openWebLink({ href: "https://example.test/a", source: "markdown", requestId: "g-fail" });
    expect(failed.ok).toBe(false);
    if (failed.ok) return;
    expect(failed.code).toBe("internal-failed");
    expect(failed.target).toBe("internal");
    expect(failed.retryable).toBe(true);
    expect(failed.reason).toBe("TIMEOUT");
    expect(failed.error).toBe(t("links.internalFailed"));
    expect(mocks.openExternalUrl).not.toHaveBeenCalled();
    expect(mocks.applyBrowserOpenDisposition).not.toHaveBeenCalled();

    // Explicit retry with the same requestId is allowed after a failure.
    const retried = await openWebLink({ href: "https://example.test/a", source: "markdown", requestId: "g-fail" });
    expect(retried).toMatchObject({ ok: true, target: "internal" });
    expect(mocks.browserRequestOpen).toHaveBeenCalledTimes(2);
    expect(mocks.openExternalUrl).not.toHaveBeenCalled();
  });

  it("redacts URLs and parameters from internal failure diagnostics", async () => {
    mocks.browserRequestOpen.mockRejectedValueOnce(
      new Error("timeout opening https://example.test/private?token=top-secret-42"),
    );
    const failed = await openWebLink({ href: "https://example.test/a", source: "workspace" });
    expect(failed.ok).toBe(false);
    if (failed.ok) return;
    expect(failed.error).toBe(t("links.internalFailed"));
    expect(failed.error).not.toContain("top-secret-42");
    expect(failed.reason ?? "").not.toContain("top-secret-42");
    expect(failed.reason ?? "").not.toContain("example.test");
    expect(failed.reason).toContain("[url]");
  });

  it("never calls the built-in path when the system open fails", async () => {
    mocks.browserLinkTargetRead.mockResolvedValue({ linkTarget: "system", revision: 1 });
    mocks.openExternalUrl.mockRejectedValueOnce(new Error("xdg-open exited 1"));
    const failed = await openWebLink({ href: "https://example.test/a", source: "settings" });
    expect(failed.ok).toBe(false);
    if (failed.ok) return;
    expect(failed.code).toBe("system-failed");
    expect(failed.target).toBe("system");
    expect(failed.retryable).toBe(true);
    expect(failed.error).toBe(t("links.systemFailed"));
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();

    const retried = await openWebLink({ href: "https://example.test/a", source: "settings" });
    expect(retried).toMatchObject({ ok: true, target: "system" });
    expect(mocks.openExternalUrl).toHaveBeenCalledTimes(2);
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();
  });

  it("does not apply the main-window disposition when the internal result is focused", async () => {
    mocks.browserRequestOpen.mockResolvedValue({ operationId: "op-2", disposition: "focused" });
    const result = await openWebLink({ href: "https://example.test/a", source: "markdown" });
    expect(result).toMatchObject({ ok: true, target: "internal" });
    expect(mocks.applyBrowserOpenDisposition).toHaveBeenCalledWith({ operationId: "op-2", disposition: "focused" });
  });
});

describe("openWebLink gesture deduplication", () => {
  it.each([
    { href: "https://other.test/changed?token=hidden" },
    { source: "other-source" },
    { target: "system" as const },
    { moduleId: "taomni-plugin-other" },
  ])("rejects reuse of a gesture with different frozen intent %o", async (change) => {
    const request = {
      href: "https://example.test/report", source: "mail", target: "internal" as const,
      requestId: "same-gesture", moduleId: "taomni-plugin-mail",
    };
    const first = await openWebLink(request);
    expect(first).toMatchObject({ ok: true, result: OPEN_RESULT });
    const collision = await openWebLink({ ...request, ...change });
    expect(collision).toMatchObject({ ok: false, code: "source-changed", retryable: false });
    expect(JSON.stringify(collision)).not.toContain("hidden");
    expect(collision).not.toHaveProperty("result");
    expect(mocks.browserRequestOpen).toHaveBeenCalledTimes(1);
    expect(mocks.openExternalUrl).not.toHaveBeenCalled();
    expect(await openWebLink(request)).toMatchObject({ ok: true, deduplicated: true });
  });

  it("does not share an in-flight receipt across modules with colliding gesture IDs", async () => {
    let finish!: (value: typeof OPEN_RESULT) => void;
    mocks.browserRequestOpen.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    const request = { href: "https://example.test/report", source: "signed-module",
      target: "internal" as const, requestId: "overlap", moduleId: "taomni-plugin-mail" };
    const first = openWebLink(request);
    const second = openWebLink({ ...request, moduleId: "taomni-plugin-other" });
    await vi.waitFor(() => expect(finish).toBeTypeOf("function"));
    finish(OPEN_RESULT);
    expect(await first).toMatchObject({ ok: true });
    expect(await second).toMatchObject({ ok: false, code: "source-changed" });
    expect(mocks.browserRequestOpen).toHaveBeenCalledTimes(1);
  });

  it("shares one in-flight dispatch for concurrent calls with the same requestId", async () => {
    let resolveOpen!: (value: typeof OPEN_RESULT) => void;
    mocks.browserRequestOpen.mockImplementationOnce(() => new Promise((resolve) => { resolveOpen = resolve; }));
    const first = openWebLink({ href: "https://example.test/a", source: "markdown", requestId: "gesture-1" });
    const second = openWebLink({ href: "https://example.test/a", source: "markdown", requestId: "gesture-1" });
    await vi.waitFor(() => expect(resolveOpen).toBeTypeOf("function"));
    resolveOpen(OPEN_RESULT);
    const [a, b] = await Promise.all([first, second]);
    expect(a).toMatchObject({ ok: true, target: "internal" });
    expect(b).toMatchObject({ ok: true, target: "internal", deduplicated: true });
    expect(mocks.browserRequestOpen).toHaveBeenCalledTimes(1);
  });

  it("suppresses a repeated gesture after success but allows a new gesture id", async () => {
    await openWebLink({ href: "https://example.test/a", source: "terminal", requestId: "gesture-2" });
    const duplicate = await openWebLink({ href: "https://example.test/a", source: "terminal", requestId: "gesture-2" });
    expect(duplicate).toMatchObject({ ok: true, target: "internal", deduplicated: true });
    expect(mocks.browserRequestOpen).toHaveBeenCalledTimes(1);

    await openWebLink({ href: "https://example.test/a", source: "terminal", requestId: "gesture-3" });
    expect(mocks.browserRequestOpen).toHaveBeenCalledTimes(2);
  });

  it("dedupes source+href within 300ms without requestId and allows other sources or later clicks", async () => {
    vi.useFakeTimers();
    await openWebLink({ href: "https://example.test/a", source: "markdown" });
    const sameGesture = await openWebLink({ href: "https://example.test/a", source: "markdown" });
    expect(sameGesture).toMatchObject({ ok: true, deduplicated: true });
    expect(mocks.browserRequestOpen).toHaveBeenCalledTimes(1);

    // A consecutive open of the same link from another source is a distinct gesture.
    await openWebLink({ href: "https://example.test/a", source: "settings" });
    expect(mocks.browserRequestOpen).toHaveBeenCalledTimes(2);

    await vi.advanceTimersByTimeAsync(301);
    await openWebLink({ href: "https://example.test/a", source: "markdown" });
    expect(mocks.browserRequestOpen).toHaveBeenCalledTimes(3);
  });
});

describe("buildWebLinkMenuItems", () => {
  const translate = (key: string) => `tr:${key}`;
  const baseArgs = {
    href: "https://example.test/menu?secret=1",
    source: "markdown" as const,
    defaultTarget: "internal" as const,
    translate,
  };

  it("marks the default item and offers single-use internal/system overrides plus copy", () => {
    const internalDefault = buildWebLinkMenuItems(baseArgs);
    const internal = internalDefault.find((item) => item.testId === WEB_LINK_MENU_TEST_IDS.openInternal)!;
    const system = internalDefault.find((item) => item.testId === WEB_LINK_MENU_TEST_IDS.openSystem)!;
    expect(internal.label).toBe("tr:links.openInternal");
    expect(internal.detail).toBe("tr:links.default");
    expect(internal.checked).toBe(true);
    expect(internal.title).toBe("tr:links.defaultInternal");
    expect(system.detail).toBeUndefined();
    expect(system.checked).toBe(false);
    expect(internalDefault.some((item) => item.testId === WEB_LINK_MENU_TEST_IDS.copyLink)).toBe(true);

    const systemDefault = buildWebLinkMenuItems({ ...baseArgs, defaultTarget: "system" });
    const systemItem = systemDefault.find((item) => item.testId === WEB_LINK_MENU_TEST_IDS.openSystem)!;
    const internalItem = systemDefault.find((item) => item.testId === WEB_LINK_MENU_TEST_IDS.openInternal)!;
    expect(systemItem.detail).toBe("tr:links.default");
    expect(systemItem.checked).toBe(true);
    expect(internalItem.checked).toBe(false);
  });

  it("dispatches exactly once when click and keyboard activate the same item with one gesture id", async () => {
    const onOpen = vi.fn();
    const onError = vi.fn();
    const items = buildWebLinkMenuItems({ ...baseArgs, requestId: "menu-gesture", onOpen, onError });
    const internal = items.find((item) => item.testId === WEB_LINK_MENU_TEST_IDS.openInternal)!;
    internal.onClick?.();
    internal.onClick?.();
    await waitFor(() => expect(mocks.browserRequestOpen).toHaveBeenCalledTimes(1));
    expect(mocks.browserRequestOpen.mock.calls[0]![0].requestId).toBe("menu-gesture");
    expect(onOpen).toHaveBeenCalledTimes(1);
    expect(onError).not.toHaveBeenCalled();
  });

  it("routes a one-time system choice without reading or changing the preference", async () => {
    const onOpen = vi.fn();
    const items = buildWebLinkMenuItems({ ...baseArgs, requestId: "system-gesture", onOpen });
    const system = items.find((item) => item.testId === WEB_LINK_MENU_TEST_IDS.openSystem)!;
    system.onClick?.();
    await waitFor(() => expect(mocks.openExternalUrl).toHaveBeenCalledWith("https://example.test/menu?secret=1"));
    expect(mocks.browserLinkTargetRead).not.toHaveBeenCalled();
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();
    expect(onOpen).toHaveBeenCalledWith(expect.objectContaining({ ok: true, target: "system" }));
  });

  it("one-shot internal override opens only the built-in browser once and keeps the system default", async () => {
    mocks.browserLinkTargetRead.mockResolvedValue({ linkTarget: "system", revision: 11 });
    const onOpen = vi.fn();
    const items = buildWebLinkMenuItems({
      ...baseArgs,
      href: "https://example.test/override",
      defaultTarget: "system",
      requestId: "override-gesture",
      onOpen,
    });
    const internal = items.find((item) => item.testId === WEB_LINK_MENU_TEST_IDS.openInternal)!;
    internal.onClick?.();
    await waitFor(() => expect(mocks.browserRequestOpen).toHaveBeenCalledTimes(1));
    expect(mocks.browserRequestOpen.mock.calls[0]![0]).toMatchObject({
      requestId: "override-gesture",
      resource: { kind: "web", url: "https://example.test/override" },
    });
    expect(mocks.openExternalUrl).not.toHaveBeenCalled();
    expect(mocks.applyBrowserOpenDisposition).toHaveBeenCalledTimes(1);
    expect(onOpen).toHaveBeenCalledWith(expect.objectContaining({ ok: true, target: "internal" }));

    // The one-time override did not rewrite the default: a later plain open
    // still follows the committed system preference.
    const next = await openWebLink({ href: "https://example.test/override", source: "markdown" });
    expect(next).toMatchObject({ ok: true, target: "system" });
    expect(mocks.openExternalUrl).toHaveBeenCalledTimes(1);
    expect(mocks.browserRequestOpen).toHaveBeenCalledTimes(1);
    expect(mocks.applyBrowserOpenDisposition).toHaveBeenCalledTimes(1);
  });

  it("closes without opening or substituting a selection when the source is no longer valid", async () => {
    const onError = vi.fn();
    const items = buildWebLinkMenuItems({ ...baseArgs, isValid: () => false, onError });
    const internal = items.find((item) => item.testId === WEB_LINK_MENU_TEST_IDS.openInternal)!;
    internal.onClick?.();
    await Promise.resolve();
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();
    expect(mocks.openExternalUrl).not.toHaveBeenCalled();
    expect(onError).toHaveBeenCalledWith(expect.objectContaining({ code: "source-changed", retryable: false }));
  });

  it("copies the frozen link and reports success or retryable failure", async () => {
    const onCopied = vi.fn();
    const onCopyError = vi.fn();
    const items = buildWebLinkMenuItems({ ...baseArgs, onCopied, onCopyError });
    const copy = items.find((item) => item.testId === WEB_LINK_MENU_TEST_IDS.copyLink)!;
    copy.onClick?.();
    await waitFor(() => expect(mocks.clipboardWriteText).toHaveBeenCalledWith("https://example.test/menu?secret=1"));
    expect(onCopied).toHaveBeenCalledTimes(1);

    setClipboard({ writeText: vi.fn().mockRejectedValue(new Error("denied")) });
    const failed = await copyWebLink("https://example.test/menu?secret=1");
    expect(failed.ok).toBe(false);
    if (!failed.ok) {
      expect(failed.code).toBe("copy-failed");
      expect(failed.error).toBe(t("links.copyFailed"));
      expect(failed.error).not.toContain("secret");
    }
  });

  it("appends caller-owned extra items after a separator", () => {
    const items = buildWebLinkMenuItems({ ...baseArgs, extraItems: [{ label: "Inspect", onClick: vi.fn() }] });
    const copyIndex = items.findIndex((item) => item.testId === WEB_LINK_MENU_TEST_IDS.copyLink);
    expect(items[copyIndex + 1]).toMatchObject({ separator: true });
    expect(items[copyIndex + 2]).toMatchObject({ label: "Inspect" });
  });

  it("renders through the shared ContextMenu and dispatches once from a real menu click", async () => {
    function Harness() {
      const menu = useWebLinkMenu({ report: vi.fn() });
      const href = "https://example.test/menu";
      return (
        <div>
          <a href={href} onContextMenu={(event) => menu.showWebLink({ event, href, source: "markdown" })}>open</a>
          {menu.render}
        </div>
      );
    }
    render(<Harness />);
    fireEvent.contextMenu(screen.getByRole("link", { name: "open" }));
    const internal = await screen.findByTestId(WEB_LINK_MENU_TEST_IDS.openInternal);
    const system = screen.getByTestId(WEB_LINK_MENU_TEST_IDS.openSystem);
    expect(internal).toHaveAttribute("aria-checked", "true");
    expect(system).toHaveAttribute("aria-checked", "false");
    fireEvent.click(system);
    await waitFor(() => expect(mocks.openExternalUrl).toHaveBeenCalledWith("https://example.test/menu"));
    expect(mocks.browserRequestOpen).not.toHaveBeenCalled();
  });
});

describe("Mail host routing", () => {
  it("keeps module routing separate from an identical descriptive source", async () => {
    const { openMailWebLinkViaHost } = await import("../mail/webLinks");
    const href = "https://example.test/mail";
    await openWebLink({ href, source: "mail" });
    expect(mocks.browserRequestOpen).toHaveBeenCalledWith(expect.objectContaining({ source: "mail" }));
    const result = await openMailWebLinkViaHost(href, "mail");
    expect(result).toEqual({ ok: true, target: "internal" });
    expect(mocks.browserRequestOpen).toHaveBeenLastCalledWith(
      expect.objectContaining({ resource: { kind: "web", url: href } }),
      { moduleId: "taomni-plugin-mail" },
    );
    await openMailWebLinkViaHost(href, "mail");
    expect(mocks.browserRequestOpen).toHaveBeenCalledTimes(2);
  });

  it("pins the Mail registration across source labels and respects a system override", async () => {
    const { openMailWebLinkViaHost } = await import("../mail/webLinks");
    const href = "https://example.test/reader";
    await openMailWebLinkViaHost(href, "reader", "internal", "mail-gesture");
    expect(mocks.browserRequestOpen).toHaveBeenCalledWith(
      expect.objectContaining({ source: "reader", requestId: "mail-gesture" }),
      { moduleId: "taomni-plugin-mail" },
    );
    await openMailWebLinkViaHost(href, "reader", "system", "external-gesture");
    expect(mocks.browserRequestOpen).toHaveBeenCalledTimes(1);
    expect(mocks.openExternalUrl).toHaveBeenCalledWith(href);
  });
});
