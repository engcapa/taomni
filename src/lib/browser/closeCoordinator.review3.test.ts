/**
 * Review round 3 regressions: transfer receipt binding, exit revalidation,
 * exit batch ids, hidden-main decisions and preview stub exit protocol.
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
    browserExitFinalizeAck: vi.fn(async () => ({ accepted: true })),
    listenBrowserExitStatus: vi.fn(async (handler: (event: import("../ipc/browser").BrowserExitStatusEvent) => void) => {
      hooks()?.registerExitStatus(handler);
      return () => undefined;
    }),
    listenBrowserExitRequests: vi.fn(async () => () => undefined),
  };
});

import {
  guardBrowserCloseBeforeExit,
  handleBrowserExitRequest,
  submitBrowserCloseDecision,
  useBrowserClosePromptStore,
} from "./closeCoordinator";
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

describe("review round 3", () => {
  it("keeps the draft after transfer.prepare rejection and a new snapshot", async () => {
    readyTabs([localTab("a", 0, "/docs/a.html")]);
    seedDoc("/docs/a.html", { revision: 3 });
    const view = await import("../openFile/localHtmlTransferState");
    view.loadLocalHtmlUiState("a");
    const { executeBrowserCommand } = await import("./browserCommands");
    const ipc = await import("../ipc/browser");
    vi.mocked(ipc.browserApply).mockRejectedValueOnce({ code: "UNAVAILABLE", retryable: true });
    const run = executeBrowserCommand("moveGroup");
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    expect(await run).toBe(false);
    expect(view.takeLocalHtmlTransferUiState("a")).toBeNull();
    expect(view.consumeLocalHtmlTransferRetention("a", "/docs/a.html")).toBe(false);
    expect(ipc.browserApply).toHaveBeenCalledWith(expect.objectContaining({
      action: expect.objectContaining({ type: "transfer.prepare" }),
    }));
    expect(discardMock).not.toHaveBeenCalled();
    useBrowserStore.setState({ status: "idle", snapshot: null, leaseId: null });
    readyTabs([webTab("other", 0)]);
    expect(discardMock).not.toHaveBeenCalled();
  });

  it("keeps a child draft when another exit id finalizes", async () => {
    readyTabs([localTab("b", 0, "/docs/b.html")]);
    seedDoc("/docs/b.html", { revision: 3 });
    harness.exitChild = true;
    const run = handleBrowserExitRequest({ operationId: "new-exit", window: "main", groupId: "g", intent: "exit" });
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    await run;
    expect(discardMock).not.toHaveBeenCalled();
    emitExitStatus({ operationId: "older-exit", window: "main", sourceWindow: "main", status: "finalized" });
    expect(discardMock).not.toHaveBeenCalled();
  });

  it("keeps a new edit after main waited on a child", async () => {
    readyTabs([localTab("a", 0, "/docs/a.html")]);
    seedDoc("/docs/a.html", { revision: 3 });
    harness.exitWindows = detachedPending().exitWindows;
    const run = guardBrowserCloseBeforeExit();
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    await vi.waitFor(() => expect(useBrowserClosePromptStore.getState().active).toBe(false));
    seedDoc("/docs/a.html", { revision: 5, dirty: true, content: "newer" });
    emitExitStatus({ operationId: lastExitOperationId(), window: "browser-x", sourceWindow: "browser-x", status: "approved" });
    expect(await Promise.race([run, new Promise((resolve) => setTimeout(() => resolve("waiting"), 150))])).not.toBe(true);
  });

  it("keeps a visible user decision on hidden main", async () => {
    const { BrowserSurfaceSlot } = await import("../../layouts/main/BrowserSurfaceSlot");
    const { render } = await import("@testing-library/react/pure");
    const { createElement } = await import("react");
    const ui = render(createElement(BrowserSurfaceSlot, { active: false, tabStripHost: null }));
    useBrowserStore.setState({ status: "idle", snapshot: null, leaseId: null });
    harness.exitDirty = [{ tabId: "hidden-main", path: "/docs/hidden.html", editVersion: 4 }];
    seedDoc("/docs/hidden.html", { revision: 4 });
    const run = guardBrowserCloseBeforeExit();
    await waitForPrompt(0);
    try {
      expect(document.querySelector('[role="dialog"],[role="alertdialog"]')).not.toBeNull();
    } finally {
      submitBrowserCloseDecision("cancel");
      await run;
      ui.unmount();
    }
  });

  it("keeps the browser-mode exit protocol callable", async () => {
    const { invokeBrowser } = await import("../../stubs/commands/browser");
    const result = await invokeBrowser("browser_exit_prepare", { docs: [] });
    expect(result).toMatchObject({ accepted: true });
  });

  it("ignores finalized events with empty ids and accepts the matching batch", async () => {
    readyTabs([localTab("b", 0, "/docs/b.html")]);
    seedDoc("/docs/b.html", { revision: 3 });
    harness.exitChild = true;
    const run = handleBrowserExitRequest({ operationId: "batch-1", window: "main", groupId: "g", intent: "exit" });
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    await run;
    emitExitStatus({ operationId: "", window: "main", sourceWindow: "main", status: "finalized" });
    expect(discardMock).not.toHaveBeenCalled();
    emitExitStatus({ operationId: "batch-1", window: "main", sourceWindow: "main", status: "finalized" });
    expect(discardMock).toHaveBeenCalledTimes(1);
    expect(useDocumentStore.getState().documents["/docs/b.html"]?.dirty).toBe(false);
  });

  it("settles deferred transfer discards only on an explicit committed receipt", async () => {
    const { watchTransferSettlement, handleBrowserTransferReceipt, resetDiscardSettlementForTests } = await import("./closeDiscard");
    const { makeDiscardIntent } = await import("./closeDiscard");
    readyTabs([localTab("a", 0, "/docs/a.html"), webTab("w", 1)]);
    seedDoc("/docs/a.html", { revision: 3 });
    const intent = makeDiscardIntent({ path: "/docs/a.html", editVersion: 3, tabIds: ["a"], operationId: 1, intent: "transfer" });
    watchTransferSettlement({ transferId: "xfer-1", tabIds: ["a"], intents: [intent] });
    // A snapshot without the tab is not a success receipt.
    useBrowserStore.setState((state) => ({ snapshot: state.snapshot ? { ...state.snapshot, group: { ...state.snapshot.group, tabs: [webTab("w", 1)] } } : null }));
    expect(discardMock).not.toHaveBeenCalled();
    handleBrowserTransferReceipt({ transferId: "xfer-1", status: "committed", movedTabIds: ["a"], stayTabIds: [], sourceWindow: "main", sourceGroupId: "group-main", sourceLeaseId: "lease-1", sourceEpoch: 7 });
    expect(discardMock).toHaveBeenCalledTimes(1);
    resetDiscardSettlementForTests();
    void actionsOfType;
  });
});
