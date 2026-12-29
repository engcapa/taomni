import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => {
  const listeners = new Set<(state: { snapshot: { group: { tabs: unknown[] } } }) => void>();
  return {
    listeners,
    grant: vi.fn(),
    revoke: vi.fn(),
    openLocal: vi.fn(),
    applyBrowserAction: vi.fn(),
    readPolicy: vi.fn(),
    state: { snapshot: { group: { tabs: [] as unknown[] } } },
  };
});
vi.mock("../ipc/localHtml", () => ({ cancelLocalHtmlGrant: mocks.revoke }));
vi.mock("../ipc/browser", async (original) => ({
  ...await original<typeof import("../ipc/browser")>(),
  browserLocalGrant: mocks.grant,
}));
vi.mock("./openBrowser", () => ({ openBrowserLocalGrant: mocks.openLocal }));
vi.mock("../openFile/documentPolicy", () => ({ readDocumentPreference: mocks.readPolicy }));
vi.mock("../../stores/browserStore", () => ({
  applyBrowserAction: mocks.applyBrowserAction,
  useBrowserStore: {
    getState: () => mocks.state,
    subscribe: (listener: (state: { snapshot: { group: { tabs: unknown[] } } }) => void) => {
      mocks.listeners.add(listener);
      return () => { mocks.listeners.delete(listener); };
    },
  },
}));
import { localHtmlErrorDetail, openLocalHtml, reopenLocalHtmlTab, setLocalHtmlTabWaitMsForTests } from "./openLocalHtml";

function localTab(id: string, path: string, source = "local", extra: Record<string, unknown> = {}) {
  return { id, kind: "local", local: { path, source, needsOpen: false, ...extra } };
}
function pushTab(tab: unknown) {
  mocks.state.snapshot = { group: { tabs: [...mocks.state.snapshot.group.tabs, tab] } };
  for (const listener of mocks.listeners) listener(mocks.state);
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.listeners.clear();
  mocks.state.snapshot = { group: { tabs: [] } };
  mocks.grant.mockResolvedValue({ grantId: "grant-1", path: "/docs/report.html", name: "report.html", source: "local", expiresAt: Date.now() + 10000 });
  mocks.openLocal.mockResolvedValue({ operationId: "op-1", disposition: "opened", tabId: "tab-1" });
  mocks.applyBrowserAction.mockResolvedValue({ accepted: true, revision: 2, result: { tabId: "tab-1" } });
  mocks.readPolicy.mockResolvedValue({ scripts: false, migration: "pending", authorScriptsAllowed: false });
});
afterEach(() => { setLocalHtmlTabWaitMsForTests(1200); });

describe("openLocalHtml single entry transaction", () => {
  it.each(["open", "restore"])("waits for the script policy before %s consumes a grant", async (kind) => {
    let complete!: () => void;
    mocks.readPolicy.mockReturnValueOnce(new Promise<void>((resolve) => { complete = resolve; }));
    const request = { path: "/docs/report.html", source: "local" as const };
    const pending = kind === "open"
      ? openLocalHtml({ ...request, documentKey: request.path })
      : reopenLocalHtmlTab({ ...request, tabId: "tab-restored" });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(mocks.openLocal).not.toHaveBeenCalled();
    expect(mocks.applyBrowserAction).not.toHaveBeenCalled();
    complete();
    await expect(pending).resolves.toMatchObject({ kind: kind === "open" ? "opened" : "reused" });
    expect(kind === "open" ? mocks.openLocal : mocks.applyBrowserAction).toHaveBeenCalledTimes(1);
  });

  it.each(["open", "restore"])("revokes a pending %s grant immediately on abort while policy is unresolved", async (kind) => {
    const controller = new AbortController();
    let complete!: () => void;
    mocks.readPolicy.mockReturnValueOnce(new Promise<void>((resolve) => { complete = resolve; }));
    const request = { path: "/docs/report.html", source: "local" as const, signal: controller.signal };
    const pending = kind === "open"
      ? openLocalHtml({ ...request, documentKey: request.path })
      : reopenLocalHtmlTab({ ...request, tabId: "tab-restored" });
    await new Promise((resolve) => setTimeout(resolve, 0));
    controller.abort();
    try {
      await vi.waitFor(() => expect(mocks.revoke).toHaveBeenCalledWith("grant-1"));
      await expect(pending).resolves.toEqual({ kind: "cancelled" });
    } finally {
      complete();
    }
    expect(mocks.revoke).toHaveBeenCalledTimes(1);
    expect(mocks.openLocal).not.toHaveBeenCalled();
    expect(mocks.applyBrowserAction).not.toHaveBeenCalled();
  });

  it("releases a late grant even when revocation fails after a window closes", async () => {
    const controller = new AbortController();
    mocks.grant.mockImplementationOnce(async () => {
      controller.abort();
      return { grantId: "late" };
    });
    mocks.revoke.mockRejectedValueOnce(new Error("closed window"));
    const result = await openLocalHtml({ documentKey: "/a.htm", path: "/a.htm", source: "local", signal: controller.signal });
    expect(result).toEqual({ kind: "cancelled" });
    expect(mocks.revoke).toHaveBeenCalledWith("late");
    expect(mocks.openLocal).not.toHaveBeenCalled();
  });

  it("releases only rejected handoffs and keeps accepted queued grants live", async () => {
    const request = { documentKey: "/a.htm", path: "/a.htm", source: "local" as const };
    mocks.openLocal.mockRejectedValueOnce({ code: "CANCELLED", retryable: false });
    await expect(openLocalHtml(request)).resolves.toEqual({ kind: "cancelled" });
    expect(mocks.revoke).toHaveBeenCalledWith("grant-1");
    mocks.applyBrowserAction.mockResolvedValueOnce({ accepted: false });
    await expect(reopenLocalHtmlTab({ ...request, tabId: "old" })).resolves.toMatchObject({ kind: "failed" });
    expect(mocks.revoke).toHaveBeenCalledTimes(2);
    mocks.openLocal.mockResolvedValueOnce({ operationId: "queued", disposition: "queued" });
    setLocalHtmlTabWaitMsForTests(0);
    await expect(openLocalHtml(request)).resolves.toMatchObject({ kind: "opened" });
    expect(mocks.revoke).toHaveBeenCalledTimes(2);
  });

  it("grants, requests the browser open and returns a stable reference", async () => {
    const outcome = await openLocalHtml({
      documentKey: "/docs/report.html", path: "/docs/report.html", originalPath: "/docs/./report.html",
      source: "local", requestId: "req-1",
    });
    expect(outcome).toEqual({
      kind: "opened", tabId: "tab-1", reference: "browser:tab-1", disposition: "opened",
      path: "/docs/report.html", source: "local",
    });
    expect(mocks.grant).toHaveBeenCalledWith({ path: "/docs/report.html", source: "local", requestId: "req-1" });
    expect(mocks.openLocal).toHaveBeenCalledWith("grant-1", "local-html", "req-1");
    expect(mocks.readPolicy).toHaveBeenCalledTimes(1);
  });

  it("forwards read-only temporary identity through the grant and reports a reused tab for an existing local tab", async () => {
    pushTab(localTab("existing-tab", "/tmp/attachment.html", "remote-temp"));
    mocks.grant.mockResolvedValueOnce({ grantId: "grant-temp", path: "/tmp/attachment.html", name: "attachment.html", source: "remote-temp", readOnlyReason: "Read-only copy", expiresAt: Date.now() + 10000 });
    mocks.openLocal.mockResolvedValueOnce({ operationId: "op-2", disposition: "opened", tabId: "existing-tab" });
    const outcome = await openLocalHtml({
      documentKey: "/tmp/attachment.html", path: "/tmp/attachment.html", source: "remote-temp", readOnlyReason: "Read-only copy",
    });
    expect(mocks.grant).toHaveBeenCalledWith({ path: "/tmp/attachment.html", source: "remote-temp", readOnlyReason: "Read-only copy" });
    expect(outcome).toMatchObject({ kind: "reused", tabId: "existing-tab", reference: "browser:existing-tab", source: "remote-temp" });
  });

  it("binds the mail attachment grant and cross-window open to the same generated request", async () => {
    mocks.grant.mockResolvedValueOnce({ grantId: "grant-mail", path: "/tmp/mail.html", name: "mail.html", source: "mail-attachment", readOnlyReason: "mail-attachment", expiresAt: Date.now() + 10000 });
    const outcome = await openLocalHtml({ documentKey: "/tmp/mail.html", path: "/tmp/mail.html", source: "mail-attachment" });
    const requestId = mocks.grant.mock.calls[0][0].requestId;
    expect(requestId).toEqual(expect.any(String));
    expect(requestId.length).toBeGreaterThan(0);
    expect(mocks.openLocal).toHaveBeenCalledWith("grant-mail", "local-html", requestId);
    expect(outcome).toMatchObject({ kind: "opened", source: "mail-attachment" });
  });

  it("waits briefly for the target window mount to publish the created tab when no tabId is returned", async () => {
    setLocalHtmlTabWaitMsForTests(500);
    mocks.openLocal.mockResolvedValueOnce({ operationId: "op-3", disposition: "opened" });
    const pending = openLocalHtml({ documentKey: "/docs/report.html", path: "/docs/report.html", source: "local" });
    await Promise.resolve();
    await Promise.resolve();
    pushTab(localTab("late-tab", "/docs/report.html"));
    await expect(pending).resolves.toMatchObject({ kind: "opened", tabId: "late-tab", reference: "browser:late-tab", disposition: "opened" });
  });

  it("falls back to the operation reference when a focused detached window owns the tab", async () => {
    mocks.openLocal.mockResolvedValueOnce({ operationId: "op-focused", disposition: "focused" });
    const outcome = await openLocalHtml({ documentKey: "/docs/report.html", path: "/docs/report.html", source: "local" });
    expect(outcome).toMatchObject({ kind: "opened", tabId: "", reference: "browser:op-focused", disposition: "focused" });
  });

  it("checks validity before and after granting, never requesting an open for stale work", async () => {
    let current = false;
    expect(await openLocalHtml({ documentKey: "/docs/report.html", path: "/docs/report.html", source: "local", stillCurrent: () => current })).toEqual({ kind: "stale" });
    expect(mocks.grant).not.toHaveBeenCalled();
    current = true;
    mocks.grant.mockImplementationOnce(async () => { current = true; return { grantId: "g", path: "/docs/report.html", name: "report.html", source: "local", expiresAt: Date.now() + 500 }; });
    const pending = openLocalHtml({ documentKey: "/docs/report.html", path: "/docs/report.html", source: "local", stillCurrent: () => current });
    current = false;
    expect(await pending).toEqual({ kind: "stale" });
    expect(mocks.openLocal).not.toHaveBeenCalled();
  });

  it("returns structured failures for grant and request-open errors without writing anything", async () => {
    mocks.grant.mockRejectedValueOnce({ code: "POLICY_DENIED", retryable: false, detailId: "symlink" });
    expect(await openLocalHtml({ documentKey: "/docs/link.html", path: "/docs/link.html", source: "local" })).toMatchObject({
      kind: "failed", code: "POLICY_DENIED", retryable: false, detailId: "symlink",
    });
    expect(mocks.openLocal).not.toHaveBeenCalled();
    mocks.grant.mockResolvedValueOnce({ grantId: "g2", path: "/docs/report.html", name: "report.html", source: "local", expiresAt: Date.now() + 500 });
    mocks.openLocal.mockRejectedValueOnce({ code: "TOO_LARGE", retryable: true, detailId: "too-many-previews" });
    const failed = await openLocalHtml({ documentKey: "/docs/report.html", path: "/docs/report.html", source: "local" });
    expect(failed).toMatchObject({ kind: "failed", code: "TOO_LARGE", retryable: true, detailId: "too-many-previews" });
    expect((failed as { detail: string }).detail).toContain("Close other browser tabs");
  });

  it("maps an aborted request and a cancelled Core response to cancelled", async () => {
    const controller = new AbortController();
    controller.abort();
    expect(await openLocalHtml({ documentKey: "/docs/report.html", path: "/docs/report.html", source: "local", signal: controller.signal }))
      .toEqual({ kind: "cancelled" });
    expect(mocks.grant).not.toHaveBeenCalled();
    mocks.grant.mockRejectedValueOnce({ code: "CANCELLED", retryable: false });
    expect(await openLocalHtml({ documentKey: "/docs/report.html", path: "/docs/report.html", source: "local" }))
      .toEqual({ kind: "cancelled" });
  });

  it("maps common local errors to safe, URL-free details", () => {
    expect(localHtmlErrorDetail({ code: "NOT_FOUND", retryable: false }).detail).toContain("could not be found");
    expect(localHtmlErrorDetail({ code: "SOURCE_CHANGED", retryable: false }).detail).toContain("changed on disk");
    expect(localHtmlErrorDetail({ code: "UNSUPPORTED", retryable: false }).detail).toContain(".html");
    expect(localHtmlErrorDetail({ code: "STALE_OWNER", retryable: true }).detail).toContain("expired");
  });

  it("never lets a read-only preference failure block or fail the open", async () => {
    mocks.readPolicy.mockRejectedValueOnce(new Error("storage down"));
    const outcome = await openLocalHtml({ documentKey: "/docs/report.html", path: "/docs/report.html", source: "local" });
    expect(outcome.kind).toBe("opened");
  });

  it("rejects an empty path without touching IPC", async () => {
    expect(await openLocalHtml({ documentKey: "", path: "   ", source: "local" })).toMatchObject({ kind: "failed", code: "NOT_FOUND" });
    expect(mocks.grant).not.toHaveBeenCalled();
  });
});

describe("reopenLocalHtmlTab for restored needsOpen tabs", () => {
  it("does not publish a late reopen receipt or failure after a change of owner", async () => {
    for (const fails of [false, true]) {
      let current = true;
      mocks.applyBrowserAction.mockImplementationOnce(async () => {
        current = false;
        if (fails) throw { code: "NOT_FOUND", retryable: false };
        return { accepted: true };
      });
      await expect(reopenLocalHtmlTab({
        tabId: "tab-restored", path: "/docs/report.html", source: "local", stillCurrent: () => current,
      })).resolves.toEqual({ kind: "stale" });
    }
  });

  it("grants the file and applies local.open{tabId} without request_open", async () => {
    const outcome = await reopenLocalHtmlTab({ tabId: "tab-restored", path: "/docs/report.html", source: "local", readOnlyReason: "Read only" });
    expect(mocks.grant).toHaveBeenCalledWith({ path: "/docs/report.html", source: "local", readOnlyReason: "Read only" });
    expect(mocks.applyBrowserAction).toHaveBeenCalledWith({ type: "local.open", tabId: "tab-restored", grantId: "grant-1" });
    expect(outcome).toMatchObject({ kind: "reused", tabId: "tab-restored", reference: "browser:tab-restored" });
  });

  it("reports apply failures and grant errors without retrying automatically", async () => {
    mocks.applyBrowserAction.mockRejectedValueOnce({ code: "NOT_FOUND", retryable: false, detailId: "missing" });
    expect(await reopenLocalHtmlTab({ tabId: "tab-restored", path: "/docs/missing.html", source: "local" })).toMatchObject({
      kind: "failed", code: "NOT_FOUND", retryable: false,
    });
    mocks.grant.mockRejectedValueOnce({ code: "SOURCE_CHANGED", retryable: true });
    expect(await reopenLocalHtmlTab({ tabId: "tab-restored", path: "/docs/report.html", source: "local" })).toMatchObject({
      kind: "failed", code: "SOURCE_CHANGED", retryable: true,
    });
    expect(mocks.applyBrowserAction).toHaveBeenCalledTimes(1);
  });

  it("does not grant when the tab was already closed or the request is stale", async () => {
    expect(await reopenLocalHtmlTab({ tabId: "", path: "/docs/report.html", source: "local" })).toMatchObject({ kind: "failed", code: "NOT_FOUND" });
    expect(await reopenLocalHtmlTab({ tabId: "tab-restored", path: "/docs/report.html", source: "local", stillCurrent: () => false })).toEqual({ kind: "stale" });
    expect(mocks.grant).not.toHaveBeenCalled();
  });
});
