import { retiredBrowserIpc } from "../../test/retiredBrowserIpc";
import type { LinkProposal, WebLinkPreference } from "./client";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { t } from "../i18n";
import {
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
  openExternalUrl: vi.fn(),
  clipboardWriteText: vi.fn(),
  read: vi.fn(), listen: vi.fn(), prepare: vi.fn(), decide: vi.fn(),
  dialog: vi.fn(), openSettings: vi.fn(), receiver: vi.fn(),
}));

vi.mock("../sftp", () => ({ openExternalUrl: mocks.openExternalUrl }));

vi.mock("./client", () => ({
  readWebLinkPreference: mocks.read,
  prepareWebLink: mocks.prepare,
  decideWebLink: mocks.decide,
  listenWebLinkPreference: mocks.listen,
}));
vi.mock("../appDialogs", () => ({ webLinkAppDialog: mocks.dialog }));
vi.mock("../settingsNavigation", () => ({ openSettingsSection: mocks.openSettings }));

const OPEN_RESULT = { main: true };
const request = { href: "https://example.test/a", source: "markdown", requestId: "gesture" };
let preferenceListeners = new Set<() => void>();
let preference: WebLinkPreference;
const tickets = new Map<string, string>();

function setClipboard(value: unknown): void {
  Object.defineProperty(navigator, "clipboard", { value, configurable: true });
}

beforeEach(() => {
  resetWebLinkState();
  preferenceListeners = new Set();
  tickets.clear();
  vi.resetAllMocks();
  preference = { target: "ask", revision: "choice:1", warning: false };
  mocks.read.mockImplementation(async () => preference);
  mocks.listen.mockImplementation(async (handler: () => void) => {
    preferenceListeners.add(handler);
    return () => preferenceListeners.delete(handler);
  });
  mocks.prepare.mockImplementation(async ({ href, target }: LinkProposal) => {
    const token = crypto.randomUUID();
    tickets.set(token, href);
    return { token, href, target: target === "default" ? preference.target : target,
      warning: target === "default" && preference.warning };
  });
  mocks.decide.mockImplementation(async (token: string, action: string) => {
    const href = tickets.get(token);
    if (!href) throw new Error("LINK_STALE");
    tickets.delete(token);
    if (action === "system") mocks.receiver(href);
    return OPEN_RESULT;
  });
  mocks.dialog.mockResolvedValue("system");
  mocks.clipboardWriteText.mockResolvedValue(undefined);
  setClipboard({ writeText: mocks.clipboardWriteText });
});

afterEach(() => {
  expect(retiredBrowserIpc).not.toHaveBeenCalled();
  expect(mocks.openExternalUrl).not.toHaveBeenCalled();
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
    if (result.ok) expect(result.target).toBe("system");
    expect(mocks.receiver).toHaveBeenCalledWith(href.trim());
    expect(mocks.prepare).toHaveBeenCalledTimes(1);
    expect(mocks.prepare.mock.calls[0]![0]).toMatchObject({
      source: "markdown",
      href: href.trim(), target: "default",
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
    expect(mocks.prepare).not.toHaveBeenCalled();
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
    mocks.decide.mockRejectedValueOnce(new Error("LINK_SYSTEM_FAILED"));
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
    let finish!: () => void;
    mocks.prepare.mockImplementationOnce(() => new Promise((resolve) => {
      finish = () => {
        tickets.set("old", request.href);
        resolve({ href: request.href, token: "old", target: "system", warning: false });
      };
    }));
    const pending = openWebLink(request);
    await vi.waitFor(() => expect(preferenceListeners.size).toBe(1));
    preferenceListeners.forEach((fn) => fn());
    finish();
    expect(await pending).toMatchObject({ ok: false, code: "source-changed" });
    expect(mocks.decide).toHaveBeenCalledWith("old", "cancel");
    expect(mocks.receiver).not.toHaveBeenCalled();
    expect(getCachedLinkTarget()).toBe("ask");
  });

  it("discards an unresolved preference on reset and releases the prior listener", async () => {
    let finish!: (value: WebLinkPreference) => void;
    mocks.read.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    const pending = refreshDefaultLinkTarget();
    await vi.waitFor(() => expect(preferenceListeners.size).toBe(1));
    resetWebLinkState();
    finish({ target: "system", revision: "choice:0", warning: false });
    expect(await pending).toMatchObject({ target: "ask", confirmed: false });
    expect(getCachedLinkTarget()).toBeNull();
    expect(preferenceListeners.size).toBe(0);
  });

  it("asks before the first dispatch and consumes exactly the frozen URL", async () => {
    expect(getDefaultLinkTarget()).toBe("ask");
    expect(await openWebLink(request)).toMatchObject({ ok: true, target: "system" });
    expect(mocks.prepare).toHaveBeenCalledWith(expect.objectContaining({ ...request, target: "default" }));
    expect(mocks.dialog).toHaveBeenCalledWith(expect.objectContaining({
      href: request.href, pluginUnavailable: false, warning: false, origin: document,
    }));
    expect(mocks.decide).toHaveBeenCalledTimes(1);
    expect(mocks.receiver).toHaveBeenCalledWith(request.href);
    expect(getCachedLinkTarget()).toBe("ask");
  });

  it("follows a confirmed system preference without an extra prompt", async () => {
    preference.target = "system";
    expect(await openWebLink(request)).toMatchObject({ ok: true, target: "system" });
    expect(mocks.dialog).not.toHaveBeenCalled();
    expect(mocks.receiver).toHaveBeenCalledTimes(1);
    expect(getCachedLinkTarget()).toBe("system");
  });

  it.each(["internal", "plugin"] as const)("interprets %s as a single unavailable plugin override", async (target) => {
    preference.target = "system";
    await refreshDefaultLinkTarget();
    mocks.dialog.mockResolvedValueOnce("cancel");
    expect(await openWebLink({ ...request, target })).toMatchObject({ ok: true, handled: "cancel" });
    expect(mocks.prepare).toHaveBeenCalledWith(expect.objectContaining({ target: "plugin" }));
    expect(mocks.dialog).toHaveBeenCalledWith(expect.objectContaining({ pluginUnavailable: true }));
    expect(mocks.receiver).not.toHaveBeenCalled();
    expect(getDefaultLinkTarget()).toBe("system");
    expect(await openWebLink(request)).toMatchObject({ ok: true, target: "system" });
    expect(mocks.dialog).toHaveBeenCalledTimes(1);
  });

  it("treats explicit default like an omitted target", async () => {
    expect(await openWebLink({ ...request, target: "default" })).toMatchObject({ ok: true, target: "system" });
    expect(mocks.dialog).toHaveBeenCalledTimes(1);
    expect(await openWebLink(request)).toMatchObject({ deduplicated: true });
    expect(mocks.receiver).toHaveBeenCalledTimes(1);
  });

  it("refreshes the confirmed value only from Core and ignores retired messages", async () => {
    expect(await refreshDefaultLinkTarget()).toMatchObject({ target: "ask", confirmed: true });
    preference.target = "system";
    await act(async () => preferenceListeners.forEach((fn) => fn()));
    expect(getDefaultLinkTarget()).toBe("system");
    preference.target = "plugin";
    await act(async () => { window.dispatchEvent(new Event("taomni:browser-preferences")); });
    expect(getDefaultLinkTarget()).toBe("system");
    expect(mocks.read).toHaveBeenCalledTimes(2);
    await act(async () => preferenceListeners.forEach(fn => fn()));
    expect(getDefaultLinkTarget()).toBe("plugin");
    expect(mocks.read).toHaveBeenCalledTimes(3);
    expect(mocks.listen).toHaveBeenCalledTimes(1);
    expect(mocks.prepare).not.toHaveBeenCalled();
  });

  it("asks on an unreadable preference and never dispatches a stale system target", async () => {
    preference.target = "system";
    await refreshDefaultLinkTarget();
    mocks.read.mockRejectedValueOnce(new Error("storage unavailable"));
    expect(await refreshDefaultLinkTarget()).toMatchObject({
      target: "ask", confirmed: false, stale: false, retryable: true, error: t("webLinks.warning"),
    });
    expect(getCachedLinkTarget()).toBeNull();
    expect(getDefaultLinkTarget()).toBe("ask");
    preference = { target: "ask", warning: true, revision: "unavailable" };
    mocks.dialog.mockResolvedValueOnce("cancel");
    expect(await openWebLink(request)).toMatchObject({ handled: "cancel" });
    expect(mocks.dialog).toHaveBeenCalledWith(expect.objectContaining({ warning: true }));
    expect(mocks.receiver).not.toHaveBeenCalled();
  });

  it("shows the unavailable plugin without silently changing the saved preference", async () => {
    preference.target = "plugin";
    mocks.dialog.mockResolvedValueOnce("manage");
    expect(await openWebLink(request)).toMatchObject({ ok: true, handled: "manage" });
    expect(mocks.dialog).toHaveBeenCalledWith(expect.objectContaining({ pluginUnavailable: true }));
    expect(mocks.openSettings).toHaveBeenCalledWith("module-store");
    expect(getCachedLinkTarget()).toBe("plugin");
    expect(mocks.receiver).not.toHaveBeenCalled();
  });

  it("dispatches one system open for an external authorization flow without an internal page", async () => {
    preference.target = "system";
    const url = "https://accounts.example.test/oauth/authorize?client_id=qa&state=xyz";
    const result = await openWebLink({ href: url, source: "settings", requestId: "auth-gesture" });
    expect(result).toMatchObject({ ok: true, target: "system", requestId: "auth-gesture" });
    expect(mocks.receiver).toHaveBeenCalledTimes(1);
    expect(mocks.receiver).toHaveBeenCalledWith(url);
    expect(retiredBrowserIpc).not.toHaveBeenCalled();

    // The same gesture cannot launch the external flow twice.
    const duplicate = await openWebLink({ href: url, source: "settings", requestId: "auth-gesture" });
    expect(duplicate).toMatchObject({ ok: true, target: "system", deduplicated: true });
    expect(mocks.receiver).toHaveBeenCalledTimes(1);
    expect(retiredBrowserIpc).not.toHaveBeenCalled();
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
    expect(retiredBrowserIpc).not.toHaveBeenCalled();
    expect(mocks.receiver).not.toHaveBeenCalled();
  });
});

describe("openWebLink failure isolation and retry", () => {
  it("fails in place when Core cannot prepare a request and permits explicit retry", async () => {
    mocks.prepare.mockRejectedValueOnce(new Error("storage error"));
    expect(await openWebLink(request)).toMatchObject({ ok: false, code: "preferences-failed", retryable: true });
    expect(mocks.dialog).not.toHaveBeenCalled();
    expect(mocks.receiver).not.toHaveBeenCalled();
    expect(await openWebLink(request)).toMatchObject({ ok: true, target: "system" });
    expect(mocks.receiver).toHaveBeenCalledTimes(1);
  });

  it("redacts URLs and parameters from failed decision diagnostics", async () => {
    mocks.decide.mockRejectedValueOnce(new Error("https://example.test/private?secret=42"));
    const failed = await openWebLink(request);
    expect(failed).toMatchObject({ ok: false, retryable: true });
    expect(JSON.stringify(failed)).not.toMatch(/example\.test|secret|private/);
    expect(mocks.receiver).not.toHaveBeenCalled();
  });

  it("never falls back after a system failure and retries under the original gesture", async () => {
    mocks.decide.mockRejectedValueOnce(new Error("LINK_SYSTEM_FAILED"));
    expect(await openWebLink(request)).toMatchObject({
      ok: false, code: "system-failed", target: "system", retryable: true,
      error: t("links.systemFailed"), reason: "system-open-failed",
    });
    expect(mocks.decide).toHaveBeenCalledTimes(1);
    expect(mocks.receiver).not.toHaveBeenCalled();
    expect(await openWebLink(request)).toMatchObject({ ok: true, target: "system" });
    expect(mocks.receiver).toHaveBeenCalledTimes(1);
  });

  it("rejects a stale native decision without any fallback or retry", async () => {
    mocks.decide.mockRejectedValueOnce("LINK_STALE");
    expect(await openWebLink(request)).toMatchObject({ ok: false, code: "source-changed", retryable: false });
    expect(mocks.receiver).not.toHaveBeenCalled();
    expect(mocks.prepare).toHaveBeenCalledTimes(1);
  });

  it("allows immediate retry after cancellation without considering it a completed handoff", async () => {
    mocks.dialog.mockResolvedValueOnce("cancel");
    expect(await openWebLink(request)).toMatchObject({ handled: "cancel" });
    expect(mocks.receiver).not.toHaveBeenCalled();
    expect(await openWebLink(request)).toMatchObject({ ok: true, target: "system" });
    expect(mocks.dialog).toHaveBeenCalledTimes(2);
    expect(mocks.receiver).toHaveBeenCalledTimes(1);
  });

  it("does not act on a source invalidated while the user was deciding", async () => {
    let valid = true;
    mocks.dialog.mockImplementationOnce(async () => { valid = false; return "system"; });
    expect(await openWebLink({ ...request, isValid: () => valid })).toMatchObject({ code: "source-changed" });
    expect(mocks.decide).toHaveBeenCalledWith(expect.any(String), "cancel");
    expect(mocks.receiver).not.toHaveBeenCalled();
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
    expect(first).toMatchObject({ ok: true, target: "system" });
    const collision = await openWebLink({ ...request, ...change });
    expect(collision).toMatchObject({ ok: false, code: "source-changed", retryable: false });
    expect(JSON.stringify(collision)).not.toContain("hidden");
    expect(collision).not.toHaveProperty("result");
    expect(mocks.decide).toHaveBeenCalledTimes(1);
    expect(mocks.openExternalUrl).not.toHaveBeenCalled();
    expect(await openWebLink(request)).toMatchObject({ ok: true, deduplicated: true });
  });

  it("does not share an in-flight receipt across modules with colliding gesture IDs", async () => {
    let finish!: (value: typeof OPEN_RESULT) => void;
    mocks.decide.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    const request = { href: "https://example.test/report", source: "signed-module",
      target: "internal" as const, requestId: "overlap", moduleId: "taomni-plugin-mail" };
    const first = openWebLink(request);
    const second = openWebLink({ ...request, moduleId: "taomni-plugin-other" });
    await vi.waitFor(() => expect(finish).toBeTypeOf("function"));
    finish(OPEN_RESULT);
    expect(await first).toMatchObject({ ok: true });
    expect(await second).toMatchObject({ ok: false, code: "source-changed" });
    expect(mocks.decide).toHaveBeenCalledTimes(1);
  });

  it("shares one in-flight dispatch for concurrent calls with the same requestId", async () => {
    let resolveOpen!: (value: typeof OPEN_RESULT) => void;
    mocks.decide.mockImplementationOnce(() => new Promise((resolve) => { resolveOpen = resolve; }));
    const first = openWebLink({ href: "https://example.test/a", source: "markdown", requestId: "gesture-1" });
    const second = openWebLink({ href: "https://example.test/a", source: "markdown", requestId: "gesture-1" });
    await vi.waitFor(() => expect(resolveOpen).toBeTypeOf("function"));
    resolveOpen(OPEN_RESULT);
    const [a, b] = await Promise.all([first, second]);
    expect(a).toMatchObject({ ok: true, target: "system" });
    expect(b).toMatchObject({ ok: true, target: "system", deduplicated: true });
    expect(mocks.decide).toHaveBeenCalledTimes(1);
  });

  it("suppresses a repeated gesture after success but allows a new gesture id", async () => {
    await openWebLink({ href: "https://example.test/a", source: "terminal", requestId: "gesture-2" });
    const duplicate = await openWebLink({ href: "https://example.test/a", source: "terminal", requestId: "gesture-2" });
    expect(duplicate).toMatchObject({ ok: true, target: "system", deduplicated: true });
    expect(mocks.decide).toHaveBeenCalledTimes(1);

    await openWebLink({ href: "https://example.test/a", source: "terminal", requestId: "gesture-3" });
    expect(mocks.decide).toHaveBeenCalledTimes(2);
  });

  it("dedupes source+href within 300ms without requestId and allows other sources or later clicks", async () => {
    vi.useFakeTimers();
    await openWebLink({ href: "https://example.test/a", source: "markdown" });
    const sameGesture = await openWebLink({ href: "https://example.test/a", source: "markdown" });
    expect(sameGesture).toMatchObject({ ok: true, deduplicated: true });
    expect(mocks.decide).toHaveBeenCalledTimes(1);

    // A consecutive open of the same link from another source is a distinct gesture.
    await openWebLink({ href: "https://example.test/a", source: "settings" });
    expect(mocks.decide).toHaveBeenCalledTimes(2);

    await vi.advanceTimersByTimeAsync(301);
    await openWebLink({ href: "https://example.test/a", source: "markdown" });
    expect(mocks.decide).toHaveBeenCalledTimes(3);
  });
});

describe("buildWebLinkMenuItems", () => {
  const translate = (key: string) => `tr:${key}`;
  const baseArgs = {
    href: "https://example.test/menu?secret=1",
    source: "markdown" as const,
    defaultTarget: "plugin" as const,
    translate,
  };

  it("marks the default item and offers single-use internal/system overrides plus copy", () => {
    const internalDefault = buildWebLinkMenuItems(baseArgs);
    const internal = internalDefault.find((item) => item.testId === WEB_LINK_MENU_TEST_IDS.openInternal)!;
    const system = internalDefault.find((item) => item.testId === WEB_LINK_MENU_TEST_IDS.openSystem)!;
    expect(internal.label).toBe("tr:webLinks.pluginMenu");
    expect(internal.detail).toBe("tr:links.default");
    expect(internal.checked).toBe(true);
    expect(internal.title).toBe("tr:webLinks.unavailable");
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
    await waitFor(() => expect(mocks.receiver).toHaveBeenCalledTimes(1));
    expect(mocks.prepare.mock.calls[0]![0].requestId).toBe("menu-gesture");
    expect(onOpen).toHaveBeenCalledTimes(1);
    expect(onError).not.toHaveBeenCalled();
  });

  it("routes a one-time system choice without reading or changing the preference", async () => {
    const onOpen = vi.fn();
    const items = buildWebLinkMenuItems({ ...baseArgs, requestId: "system-gesture", onOpen });
    const system = items.find((item) => item.testId === WEB_LINK_MENU_TEST_IDS.openSystem)!;
    system.onClick?.();
    await waitFor(() => expect(mocks.receiver).toHaveBeenCalledWith("https://example.test/menu?secret=1"));
    expect(mocks.read).not.toHaveBeenCalled();
    expect(retiredBrowserIpc).not.toHaveBeenCalled();
    expect(onOpen).toHaveBeenCalledWith(expect.objectContaining({ ok: true, target: "system" }));
  });

  it("one-shot plugin review leaves the system default intact after a cancellation", async () => {
    preference.target = "system";
    await refreshDefaultLinkTarget();
    mocks.dialog.mockResolvedValueOnce("cancel");
    const onOpen = vi.fn();
    const items = buildWebLinkMenuItems({
      ...baseArgs, href: request.href, defaultTarget: "system", requestId: "override-gesture", onOpen,
    });
    items.find((item) => item.testId === WEB_LINK_MENU_TEST_IDS.openInternal)!.onClick?.();
    await waitFor(() => expect(mocks.decide).toHaveBeenCalledWith(expect.any(String), "cancel"));
    expect(mocks.prepare).toHaveBeenCalledWith(expect.objectContaining({
      requestId: "override-gesture", href: request.href, target: "plugin",
    }));
    expect(mocks.dialog).toHaveBeenCalledWith(expect.objectContaining({ pluginUnavailable: true }));
    expect(mocks.receiver).not.toHaveBeenCalled();
    expect(onOpen).not.toHaveBeenCalled();
    expect(getCachedLinkTarget()).toBe("system");
    expect(await openWebLink(request)).toMatchObject({ ok: true, target: "system" });
    expect(mocks.receiver).toHaveBeenCalledTimes(1);
    expect(mocks.dialog).toHaveBeenCalledTimes(1);
  });

  it("closes without opening or substituting a selection when the source is no longer valid", async () => {
    const onError = vi.fn();
    const items = buildWebLinkMenuItems({ ...baseArgs, isValid: () => false, onError });
    const internal = items.find((item) => item.testId === WEB_LINK_MENU_TEST_IDS.openInternal)!;
    internal.onClick?.();
    await Promise.resolve();
    expect(retiredBrowserIpc).not.toHaveBeenCalled();
    expect(mocks.receiver).not.toHaveBeenCalled();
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
    expect(internal).toHaveAttribute("aria-checked", "false");
    expect(system).toHaveAttribute("aria-checked", "false");
    fireEvent.click(system);
    await waitFor(() => expect(mocks.receiver).toHaveBeenCalledWith("https://example.test/menu"));
    expect(retiredBrowserIpc).not.toHaveBeenCalled();
  });
});

describe("Mail host routing", () => {
  it("keeps module routing separate from an identical descriptive source", async () => {
    const { openMailWebLinkViaHost } = await import("../mail/webLinks");
    const href = "https://example.test/mail";
    await openWebLink({ href, source: "mail" });
    expect(mocks.prepare).toHaveBeenCalledWith(expect.objectContaining({ source: "mail", moduleId: undefined }));
    const result = await openMailWebLinkViaHost(href, "mail");
    expect(result).toEqual({ ok: true, target: "system" });
    expect(mocks.prepare).toHaveBeenLastCalledWith(expect.objectContaining({
      href, moduleId: "taomni-plugin-mail", source: "mail",
    }));
    await openMailWebLinkViaHost(href, "mail");
    expect(mocks.prepare).toHaveBeenCalledTimes(2);
    expect(mocks.receiver).toHaveBeenCalledTimes(2);
  });

  it("pins the Mail registration across renderer labels and respects a system override", async () => {
    const { openMailWebLinkViaHost } = await import("../mail/webLinks");
    const href = "https://example.test/reader";
    mocks.dialog.mockResolvedValueOnce("cancel");
    await openMailWebLinkViaHost(href, "reader", "internal", "mail-gesture");
    expect(mocks.prepare).toHaveBeenCalledWith(expect.objectContaining({
      source: "mail", requestId: "mail-gesture", moduleId: "taomni-plugin-mail", target: "plugin",
    }));
    expect(mocks.receiver).not.toHaveBeenCalled();
    await openMailWebLinkViaHost(href, "reader", "system", "external-gesture");
    expect(mocks.prepare).toHaveBeenCalledTimes(2);
    expect(mocks.receiver).toHaveBeenCalledWith(href);
    expect(mocks.dialog).toHaveBeenCalledTimes(1);
  });
});

it("uses an available signed browser for a Markdown click and honors explicit system and warning decisions", async () => {
  const href = "https://example.org/markdown#topic";
  const offer = { href, warning: false, browserReady: true, token: "markdown", target: "ask" };
  mocks.prepare.mockResolvedValueOnce(offer);
  tickets.set(offer.token, href);
  expect(await openWebLink({ href, source: "markdown" })).toMatchObject({ ok: true, target: "plugin" });
  expect(mocks.decide).toHaveBeenCalledWith(offer.token, "plugin");
  expect(mocks.dialog).not.toHaveBeenCalled();
  expect(mocks.receiver).not.toHaveBeenCalled();
  const explicit = href + "-outside";
  expect(await openWebLink({ href: explicit, source: "markdown", target: "system" })).toMatchObject({ target: "system" });
  expect(mocks.receiver).toHaveBeenCalledExactlyOnceWith(explicit);
  mocks.prepare.mockResolvedValueOnce({ ...offer, token: "warning", warning: true });
  mocks.dialog.mockResolvedValueOnce("cancel");
  const result = await openWebLink({ href: href + "-warning", source: "markdown" });
  expect(result).toMatchObject({ handled: "cancel" });
  expect(mocks.dialog).toHaveBeenCalledWith(expect.objectContaining({ browserReady: true, warning: true }));
});
