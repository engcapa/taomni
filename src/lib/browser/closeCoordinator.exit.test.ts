/**
 * Review round 2 S03: app exit covers hidden main groups and all detached
 * windows, waits for every window's approval and keeps drafts/edits on any
 * cancellation (including later exit-step cancellation).
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BrowserAction } from "../ipc/browser";
import {
  actionsOfType,
  closeHarnessAfterEach,
  discardMock,
  emitExitStatus,
  harness,
  lastExitOperationId,
  localTab,
  readyTabs,
  resetCloseHarness,
  seedDoc,
  waitForPrompt,
  webTab,
} from "./closeTestSupport";

vi.mock("../ipc/browser", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../ipc/browser")>();
  type Hooks = import("./closeTestSupport").CloseTestHooks;
  const hooks = () => (globalThis as unknown as { __closeTestHooks?: Hooks }).__closeTestHooks;
  return {
    ...actual,
    browserApply: vi.fn(async (args: { action: BrowserAction; baseRevision: number; leaseId: string; epoch: number }) => {
      const current = hooks();
      if (!current) throw new Error("close test hooks missing");
      return current.apply(args);
    }),
    browserSnapshot: vi.fn(async () => hooks()?.snapshot() ?? null),
    browserRelease: vi.fn(async () => undefined),
    listenBrowserChanges: vi.fn(async () => () => undefined),
    listenBrowserOpenRequests: vi.fn(async () => () => undefined),
    listenBrowserPreferences: vi.fn(async () => () => undefined),
    listenBrowserCommands: vi.fn(async () => () => undefined),
    browserExitPrepare: vi.fn(async (docs: import("../ipc/browser").LocalDocSnapshot[]) => {
      const current = hooks();
      if (!current) throw new Error("close test hooks missing");
      return current.exitPrepare(docs);
    }),
    browserExitCommit: vi.fn(async (operationId: string, decisions: import("../ipc/browser").LocalDocDecision[], confirmedLeave: string[]) => {
      const current = hooks();
      if (!current) throw new Error("close test hooks missing");
      return current.exitCommit(operationId, decisions, confirmedLeave);
    }),
    browserExitCancel: vi.fn(async (operationId: string) => {
      const current = hooks();
      if (!current) throw new Error("close test hooks missing");
      return current.exitCancel(operationId);
    }),
    listenBrowserExitStatus: vi.fn(async (handler: (event: import("../ipc/browser").BrowserExitStatusEvent) => void) => {
      hooks()?.registerExitStatus(handler);
      return () => undefined;
    }),
    listenBrowserExitRequests: vi.fn(async () => () => undefined),
  };
});

import {
  finalizeBrowserExit,
  guardBrowserCloseBeforeExit,
  handleBrowserExitRequest,
  releaseBrowserExitGuard,
  submitBrowserCloseDecision,
  useBrowserClosePromptStore,
} from "./closeCoordinator";
import { prepareDocumentExitApproval } from "../openFile/documentExit";
import { useDocumentStore } from "../../stores/documentStore";
import { useBrowserStore } from "../../stores/browserStore";

beforeEach(resetCloseHarness);
afterEach(closeHarnessAfterEach);

function detachedPending() {
  return {
    exitWindows: [
      { window: "main", status: "pending", tabIds: ["a"] },
      { window: "browser-x", status: "pending", tabIds: ["b"] },
    ],
  };
}

describe("S03 exit across windows", () => {
  it("retains approvals arriving while Core is still returning the prepare response", async () => {
    readyTabs([webTab("w", 0)]);
    harness.exitWindows = detachedPending().exitWindows;
    const { browserExitPrepare } = await import("../ipc/browser");
    const prepare = vi.mocked(browserExitPrepare).getMockImplementation()!;
    vi.mocked(browserExitPrepare).mockImplementationOnce(async (...args) => {
      const p = await prepare(...args);
      emitExitStatus({ operationId: lastExitOperationId(), window: "main", sourceWindow: "browser-x", status: "approved" });
      return p;
    });
    await expect(guardBrowserCloseBeforeExit()).resolves.toBe(true);
    expect(actionsOfType("close.commit")).toHaveLength(1);
    await releaseBrowserExitGuard(lastExitOperationId());
  });
  it("sends the main editor's hidden dirty document even when another identity has a ready snapshot", async () => {
    readyTabs([webTab("visible", 0)]);
    seedDoc("/docs/other-id.html", { revision: 9 });
    const { browserExitPrepare } = await import("../ipc/browser");
    vi.mocked(browserExitPrepare).mockRejectedValueOnce(new Error("fixture cancelled before commit"));
    await expect(guardBrowserCloseBeforeExit()).resolves.toBe(false);
    expect(vi.mocked(browserExitPrepare)).toHaveBeenLastCalledWith(expect.arrayContaining([expect.objectContaining({ tabId: "", path: "/docs/other-id.html", editVersion: 9, dirty: true })]));
    expect(discardMock).not.toHaveBeenCalled();
  });
  it("waits for a detached window to approve before committing the exit", async () => {
    readyTabs([localTab("a", 0, "/docs/a.html"), webTab("w", 1)]);
    seedDoc("/docs/a.html", { revision: 3 });
    harness.exitWindows = detachedPending().exitWindows;
    const run = guardBrowserCloseBeforeExit();
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    // Main's own decisions are done, but the exit must wait for browser-x.
    await vi.waitFor(() => expect(actionsOfType("close.prepare").length).toBeGreaterThan(0));
    expect(actionsOfType("close.commit")).toHaveLength(0);
    emitExitStatus({ operationId: lastExitOperationId(), window: "browser-x", sourceWindow: "browser-x", status: "approved" });
    await expect(run).resolves.toBe(true);
    expect(actionsOfType("close.commit")).toHaveLength(1);
    // Discard is deferred until the exit commits.
    expect(discardMock).not.toHaveBeenCalled();
    expect(useDocumentStore.getState().documents["/docs/a.html"]?.dirty).toBe(true);
    await finalizeBrowserExit(lastExitOperationId());
    expect(discardMock).toHaveBeenCalledTimes(1);
    expect(useDocumentStore.getState().documents["/docs/a.html"]?.dirty).toBe(false);
  });

  it("aborts and keeps the draft when a detached window cancels", async () => {
    readyTabs([localTab("a", 0, "/docs/a.html"), webTab("w", 1)]);
    seedDoc("/docs/a.html", { revision: 3 });
    harness.exitWindows = detachedPending().exitWindows;
    const run = guardBrowserCloseBeforeExit();
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    await vi.waitFor(() => expect(actionsOfType("close.prepare").length).toBeGreaterThan(0));
    emitExitStatus({ operationId: lastExitOperationId(), window: "browser-x", sourceWindow: "browser-x", status: "cancelled" });
    await expect(run).resolves.toBe(false);
    expect(actionsOfType("close.commit")).toHaveLength(0);
    expect(discardMock).not.toHaveBeenCalled();
    expect(useDocumentStore.getState().documents["/docs/a.html"]?.dirty).toBe(true);
  });

  it("covers a hidden main group when the main browser surface is released", async () => {
    useBrowserStore.setState({ status: "idle", snapshot: null, leaseId: null });
    harness.exitDirty = [{ tabId: "hidden-main", path: "/docs/hidden.html", editVersion: 4 }];
    seedDoc("/docs/hidden.html", { revision: 4 });
    harness.exitWindows = [
      { window: "main", status: "pending", tabIds: ["hidden-main"] },
      { window: "browser-x", status: "pending", tabIds: ["b"] },
    ];
    const run = guardBrowserCloseBeforeExit();
    await waitForPrompt(0);
    expect(useBrowserStore.getState().snapshot).toBeNull();
    submitBrowserCloseDecision("discard");
    await vi.waitFor(() => expect(useBrowserClosePromptStore.getState().active).toBe(false));
    emitExitStatus({ operationId: lastExitOperationId(), window: "browser-x", sourceWindow: "browser-x", status: "approved" });
    await expect(run).resolves.toBe(true);
    expect(discardMock).not.toHaveBeenCalled();
    expect(useDocumentStore.getState().documents["/docs/hidden.html"]?.dirty).toBe(true);
    await finalizeBrowserExit(lastExitOperationId());
    expect(discardMock).toHaveBeenCalledTimes(1);
    expect(discardMock).toHaveBeenCalledWith("/docs/hidden.html");
    expect(useDocumentStore.getState().documents["/docs/hidden.html"]?.dirty).toBe(false);
  });

  it("releases guards and preserves edits when a later exit step is cancelled", async () => {
    readyTabs([localTab("a", 0, "/docs/a.html")]);
    seedDoc("/docs/a.html", { revision: 3 });
    const run = guardBrowserCloseBeforeExit();
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    await expect(run).resolves.toBe(true);
    expect(discardMock).not.toHaveBeenCalled();
    // A later confirmation (viewer / open tabs / backup / cleanup) cancelled.
    await releaseBrowserExitGuard(lastExitOperationId());
    expect(useDocumentStore.getState().documents["/docs/a.html"]).toMatchObject({
      content: "<h1>draft</h1>",
      dirty: true,
      revision: 3,
    });
    expect(discardMock).not.toHaveBeenCalled();
    expect(actionsOfType("close.cancel").length).toBeGreaterThan(0);
  });

  it("runs a detached window's exit preflight and releases its draft only after exit finalizes", async () => {
    readyTabs([localTab("b", 0, "/docs/b.html"), webTab("w", 1)]);
    seedDoc("/docs/b.html", { revision: 3 });
    harness.exitChild = true;
    const run = handleBrowserExitRequest({ operationId: "exit-main", window: "main", groupId: "g", intent: "exit" });
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    await run;
    expect(actionsOfType("close.commit")).toHaveLength(1);
    expect(discardMock).not.toHaveBeenCalled();
    expect(useDocumentStore.getState().documents["/docs/b.html"]?.dirty).toBe(true);
    emitExitStatus({ operationId: "exit-main", status: "finalized" });
    expect(discardMock).toHaveBeenCalledTimes(1);
    expect(discardMock).toHaveBeenCalledWith("/docs/b.html");
  });

  it.each(["release", "finalize"] as const)(
    "ignores late %s after native finalization while a different exit owns the draft",
    async (terminal) => {
      readyTabs([webTab("w", 0)]);
      const previous = (await prepareDocumentExitApproval())!;
      const previousId = previous.operationId()!;
      emitExitStatus({ operationId: previousId, status: "finalized" });
      expect(previous.isCurrent()).toBe(false);

      readyTabs([localTab("new", 0, "/docs/new.html")]);
      seedDoc("/docs/new.html", { revision: 7 });
      const pending = prepareDocumentExitApproval();
      await waitForPrompt(0);
      submitBrowserCloseDecision("discard");
      const current = (await pending)!;
      expect(current.operationId()).not.toBe(previousId);
      expect(current.isCurrent()).toBe(true);

      await previous[terminal]();
      await previous.release();
      expect(discardMock).not.toHaveBeenCalled();
      expect(current.isCurrent()).toBe(true);
      expect(actionsOfType("close.cancel")).toHaveLength(0);
      expect(useDocumentStore.getState().documents["/docs/new.html"]).toMatchObject({
        content: "<h1>draft</h1>",
        dirty: true,
        revision: 7,
      });
      await current.release();
      expect(actionsOfType("close.cancel")).toMatchObject([{ operationId: lastExitOperationId() }]);
      expect(discardMock).not.toHaveBeenCalled();
    },
  );

  it("keeps a new pending prompt open when the previous restart finishes cleanup", async () => {
    readyTabs([webTab("w", 0)]);
    const previous = (await prepareDocumentExitApproval())!;
    emitExitStatus({ operationId: previous.operationId(), status: "finalized" });

    readyTabs([localTab("new", 0, "/docs/new.html")]);
    seedDoc("/docs/new.html", { revision: 7 });
    const pending = prepareDocumentExitApproval();
    await waitForPrompt(0);
    const prompt = useBrowserClosePromptStore.getState();
    await previous.finalize();
    await previous.release();
    expect(useBrowserClosePromptStore.getState().active).toBe(true);
    expect(useBrowserClosePromptStore.getState().operationId).toBe(prompt.operationId);
    expect(await prepareDocumentExitApproval()).toBeNull();
    submitBrowserCloseDecision("cancel");
    expect(await pending).toBeNull();
    expect(discardMock).not.toHaveBeenCalled();
    expect(useDocumentStore.getState().documents["/docs/new.html"]?.dirty).toBe(true);
  });

  it("keeps the next editor frozen until its own terminal callback", async () => {
    readyTabs([webTab("w", 0)]);
    const previous = (await prepareDocumentExitApproval())!;
    emitExitStatus({ operationId: previous.operationId(), status: "finalized" });
    const current = (await prepareDocumentExitApproval())!;
    const editor = document.createElement("section");
    editor.className = "html-preview";
    document.body.appendChild(editor);
    try {
      emitExitStatus({ operationId: current.operationId(), status: "checking", receiptId: "current-check" });
      expect(editor.inert).toBe(true);
      await previous.release();
      expect(editor.inert).toBe(true);
      expect(current.isCurrent()).toBe(true);
      await current.finalize();
      expect(editor.inert).toBe(false);
      expect(actionsOfType("close.cancel")).toHaveLength(0);
    } finally {
      await current.release();
      editor.remove();
    }
  });

  it("does not prompt for a clean web-only exit and commits without leaving guards", async () => {
    readyTabs([webTab("w", 0)]);
    await expect(guardBrowserCloseBeforeExit()).resolves.toBe(true);
    expect(actionsOfType("close.commit")).toHaveLength(1);
    await finalizeBrowserExit(lastExitOperationId());
  });
});
