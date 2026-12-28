/**
 * Review round 4 regressions: transfer receipt binding, exit revalidation,
 * exit batch ids, hidden-main decisions and preview stub exit protocol.
 */
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { BrowserAction } from "../ipc/browser";
import {
  actionsOfType,
  closeHarnessAfterEach,
  discardMock,
  emitExitStatus,
  harness,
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
} from "./closeCoordinator";
import { useBrowserStore } from "../../stores/browserStore";

beforeEach(resetCloseHarness);
afterEach(closeHarnessAfterEach);
vi.mock("@tauri-apps/api/event", async (original) => ({
  ...await original<typeof import("@tauri-apps/api/event")>(),
  emit: vi.fn(async () => undefined),
}));

it("A1 blocks an abort delivered while the main commit is in flight", async () => {
  const { browserExitCommit } = await import("../ipc/browser");
  const { verifyBrowserExitGuard } = await import("./exitCoordinator");
  readyTabs([webTab("w", 0)]);
  harness.exitWindows = [
    { window: "main", status: "pending", tabIds: ["w"] },
    { window: "browser-x", status: "pending", tabIds: ["x"] },
  ];
  const commit = vi.mocked(browserExitCommit).getMockImplementation()!;
  vi.mocked(browserExitCommit).mockImplementationOnce(async (...args) => {
    const result = await commit(...args);
    emitExitStatus({ operationId: args[0], window: "browser-x",
      sourceWindow: "browser-x", status: "aborted" });
    return result;
  });
  const guarded = guardBrowserCloseBeforeExit();
  await vi.waitFor(() => expect(harness.lastExitOperationId).toBeTruthy());
  emitExitStatus({ operationId: harness.lastExitOperationId, sourceWindow: "browser-x", status: "approved" });
  const accepted = await guarded;
  expect(accepted && verifyBrowserExitGuard()).toBe(false);
});

it("A2 invalidates the main approval on a lease change with identical pages", async () => {
  const { verifyBrowserExitGuard } = await import("./exitCoordinator");
  readyTabs([webTab("w", 0)]);
  expect(await guardBrowserCloseBeforeExit()).toBe(true);
  readyTabs([webTab("w", 0)], { leaseId: "other", epoch: 7 });
  expect(verifyBrowserExitGuard()).toBe(false);
});

it("A3 leaves an unrelated dirty text file to the viewer exit dialog", async () => {
  readyTabs([webTab("w", 0)]);
  seedDoc("/docs/notes.txt", { kind: "text", dirty: true });
  expect(await guardBrowserCloseBeforeExit()).toBe(true);
});

it("A4 does not apply the browser discard in the generic viewer before exit", async () => {
  const { confirmViewerExit, discardViewerChanges } = await import("../openFile/closeGuard");
  const { useDocumentStore } = await import("../../stores/documentStore");
  const { verifyBrowserExitGuard } = await import("./exitCoordinator");
  readyTabs([localTab("a", 0, "/docs/a.html")]);
  seedDoc("/docs/a.html");
  const prep = guardBrowserCloseBeforeExit();
  await waitForPrompt(0);
  submitBrowserCloseDecision("discard");
  expect(await prep).toBe(true);
  const next = confirmViewerExit([]);
  const request = useDocumentStore.getState().closeRequest;
  if (request) {
    for (const path of request.paths) await discardViewerChanges(path);
    useDocumentStore.setState({ closeRequest: undefined });
    request.proceed();
  }
  expect(await next).toBe(true);
  expect.soft(request?.paths ?? []).toEqual([]);
  expect.soft(discardMock).not.toHaveBeenCalled();
  expect(verifyBrowserExitGuard()).toBe(true);
});

it("A5 rejects a generation change while waiting on the final IPC", async () => {
  const { browserExitCommit } = await import("../ipc/browser");
  const { verifyBrowserExitGuard } = await import("./exitCoordinator");
  readyTabs([localTab("a", 0, "/docs/a.html")]);
  const commit = vi.mocked(browserExitCommit).getMockImplementation()!;
  vi.mocked(browserExitCommit).mockImplementationOnce(async (...args) => {
    const result = await commit(...args);
    readyTabs([localTab("a", 0, "/docs/a.html", { documentGeneration: 2 })], { revision: 6 });
    return result;
  });
  const accepted = await guardBrowserCloseBeforeExit();
  expect(accepted && verifyBrowserExitGuard()).toBe(false);
});

it("A6 does not ACK a child revision that changed during close.commit", async () => {
  const { browserApply, browserExitFinalizeAck } = await import("../ipc/browser");
  vi.mocked(browserExitFinalizeAck).mockClear();
  const events = await import("@tauri-apps/api/event");
  const emit = vi.mocked(events.emit).mockClear();
  readyTabs([localTab("a", 0, "/docs/a.html")]);
  harness.snapshot!.group.windowLabel = "browser-x";
  useBrowserStore.setState({ windowLabel: "browser-x" });
  seedDoc("/docs/a.html", { revision: 3, dirty: false });
  harness.exitChild = true;
  const apply = vi.mocked(browserApply).getMockImplementation()!;
  vi.mocked(browserApply).mockImplementationOnce(apply).mockImplementationOnce(async (args) => {
    const result = await apply(args);
    seedDoc("/docs/a.html", { revision: 4, dirty: true });
    return result;
  });
  await handleBrowserExitRequest({ operationId: "batch-6", window: "browser-x",
    groupId: "group-main", intent: "exit" });
  expect(actionsOfType("close.commit")).toHaveLength(1);
  await vi.dynamicImportSettled();
  expect.soft(emit).toHaveBeenCalledWith("browser://exit-status",
    expect.objectContaining({ operationId: "batch-6", status: "aborted" }));
  emitExitStatus({ operationId: "batch-6", window: "browser-x", status: "finalized" });
  expect(browserExitFinalizeAck).not.toHaveBeenCalled();
});

it("A7 revokes a child approval on edits after the watcher is installed", async () => {
  const events = await import("@tauri-apps/api/event");
  const emit = vi.mocked(events.emit).mockClear();
  readyTabs([localTab("a", 0, "/docs/a.html")]);
  harness.snapshot!.group.windowLabel = "browser-x";
  useBrowserStore.setState({ windowLabel: "browser-x" });
  seedDoc("/docs/a.html", { revision: 3, dirty: false });
  harness.exitChild = true;
  await handleBrowserExitRequest({ operationId: "batch-7", window: "browser-x",
    groupId: "group-main", intent: "exit" });
  seedDoc("/docs/a.html", { revision: 4, dirty: true });
  await vi.dynamicImportSettled();
  expect(emit).toHaveBeenCalledWith("browser://exit-status",
    expect.objectContaining({ operationId: "batch-7", status: "aborted" }));
});

function startTransfer(id: string) {
  readyTabs([localTab("a", 0, "/docs/a.html")]);
  seedDoc("/docs/a.html", { revision: 3 });
  const owner = { transferId: id, sourceWindow: "main", sourceGroupId: "group-main",
    sourceLeaseId: "lease-1", sourceEpoch: 7 };
  return {
    watch: { ...owner, tabIds: ["a"], intents: [{ key: "/docs/a.html", path: "/docs/a.html",
      editVersion: 3, tabIds: ["a"], operationId: 2, intent: "transfer" as const }] },
    success: { ...owner, status: "committed", movedTabIds: ["a"], stayTabIds: [] },
  };
}

it("C1 keeps a valid early receipt after an invalid early receipt", async () => {
  const { handleBrowserTransferReceipt: send, watchTransferSettlement: watch } = await import("./closeDiscard");
  const t = startTransfer("x61");
  send({ ...t.success, movedTabIds: ["a", "a"] });
  send(t.success);
  watch(t.watch);
  expect(discardMock).toHaveBeenCalledTimes(1);
});

it("C2 rejects a cached receipt with a conflicting envelope", async () => {
  const { handleBrowserTransferReceipt: send, watchTransferSettlement: watch } = await import("./closeDiscard");
  const t = startTransfer("x62");
  send(t.success, { epoch: 6, groupId: "group-old" });
  watch(t.watch);
  expect.soft(discardMock).not.toHaveBeenCalled();
  send(t.success, { epoch: 7, groupId: "group-main" });
  expect(discardMock).toHaveBeenCalledTimes(1);
});

it("C3 does not let a failure with no owner consume a valid watch", async () => {
  const { handleBrowserTransferReceipt: send, watchTransferSettlement: watch } = await import("./closeDiscard");
  const t = startTransfer("x63");
  watch(t.watch);
  send({ transferId: "x63", status: "failed" });
  send(t.success);
  expect(discardMock).toHaveBeenCalledTimes(1);
});

it("C4 waits for an actual terminal receipt after system merge", async () => {
  const { requestBrowserWindowClose } = await import("./closeCoordinator");
  const { browserApply } = await import("../ipc/browser");
  const { handleBrowserTransferReceipt: send } = await import("./closeDiscard");
  const t = startTransfer("x64");
  const snap = harness.snapshot!;
  snap.group.windowLabel = "browser-x";
  useBrowserStore.setState({ windowLabel: "browser-x" });
  const apply = vi.mocked(browserApply).getMockImplementation()!;
  vi.mocked(browserApply).mockImplementationOnce(apply).mockResolvedValueOnce({
    accepted: true, revision: 6, result: { operationId: "op-1", mode: "merge",
      merged: true, closing: true, transferId: "x64", closedTabs: [] },
  });
  const run = requestBrowserWindowClose();
  await waitForPrompt(0);
  submitBrowserCloseDecision("discard");
  expect((await run).approved).toBe(true);
  expect.soft(discardMock).not.toHaveBeenCalled();
  send({ ...t.success, sourceWindow: "browser-x" });
  expect(discardMock).toHaveBeenCalledTimes(1);
});

it("keeps the local handoff after a merge that leaves an online page behind", async () => {
  const { requestBrowserWindowClose, isBrowserWindowCloseApproved } = await import("./closeCoordinator");
  const { browserApply } = await import("../ipc/browser");
  const { handleBrowserTransferReceipt } = await import("./closeDiscard");
  const view = await import("../openFile/localHtmlTransferState");
  readyTabs([localTab("a", 0, "/docs/a.html"), webTab("w", 1)]);
  harness.snapshot!.group.windowLabel = "browser-x";
  useBrowserStore.setState({ windowLabel: "browser-x" });
  view.saveLocalHtmlUiState("a", { ...view.loadLocalHtmlUiState("a"), split: true });
  const apply = vi.mocked(browserApply).getMockImplementation()!;
  vi.mocked(browserApply).mockImplementationOnce(apply).mockResolvedValueOnce({
    accepted: true, revision: 6, result: { operationId: "op-1", mode: "merge",
      merged: true, closing: false, transferId: "partial", closedTabs: [] },
  });
  expect((await requestBrowserWindowClose()).approved).toBe(false);
  handleBrowserTransferReceipt({
    transferId: "partial", sourceWindow: "browser-x", sourceGroupId: "group-main",
    sourceLeaseId: "lease-1", sourceEpoch: 7, status: "committed", movedTabIds: ["a"], stayTabIds: ["w"],
  });
  expect(isBrowserWindowCloseApproved()).toBe(false);
  expect(view.takeLocalHtmlTransferUiState("a")?.split).toBe(true);
  expect(view.consumeLocalHtmlTransferRetention("a", "/docs/a.html")).toBe(true);
});

it("does not let delayed progress cleanup clear a new move of the same tab", async () => {
  const { executeBrowserCommand } = await import("./browserCommands");
  const { browserApply } = await import("../ipc/browser");
  const { handleBrowserTransferReceipt } = await import("./closeDiscard");
  readyTabs([localTab("a", 0, "/docs/a.html")]);
  vi.mocked(browserApply).mockResolvedValueOnce({
    accepted: true, revision: 6, result: { transferId: "old-progress" },
  });
  expect(await executeBrowserCommand("moveGroup")).toBe(true);
  vi.useFakeTimers();
  try {
    handleBrowserTransferReceipt({ transferId: "old-progress", status: "failed",
      sourceWindow: "main", sourceGroupId: "group-main", sourceLeaseId: "lease-1", sourceEpoch: 7 });
    const newer = { direction: "detached" as const, tabIds: ["a"], startedAt: Date.now() };
    useBrowserStore.getState().setTransfer(newer);
    vi.advanceTimersByTime(500);
    expect(useBrowserStore.getState().transfer).toBe(newer);
  } finally {
    vi.useRealTimers();
  }
});
