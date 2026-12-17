/**
 * Review round 4 regressions: transfer receipt binding, exit revalidation,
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

describe("review round 4", () => {
  it("review keeps the discard decision on an inline successful transfer", async () => {
    readyTabs([localTab("a", 0, "/docs/a.html")]);
    seedDoc("/docs/a.html", { revision: 3 });
    const { executeBrowserCommand } = await import("./browserCommands");
    const { browserApply } = await import("../ipc/browser");
    vi.mocked(browserApply).mockResolvedValueOnce({
      accepted: true, revision: 6, result: { transferId: "x-inline", committed: true, stayTabIds: [] },
    });
    const run = executeBrowserCommand("moveGroup");
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    expect(await run).toBe(true);
    useBrowserStore.setState((s) => ({
      snapshot: s.snapshot && { ...s.snapshot, group: { ...s.snapshot.group, tabs: [] } },
    }));
    const { handleBrowserTransferReceipt } = await import("./closeDiscard");
    handleBrowserTransferReceipt({ transferId: "x-inline", status: "committed",
      sourceWindow: "main", sourceGroupId: "group-main", sourceLeaseId: "lease-1",
      sourceEpoch: 7, movedTabIds: ["a"], stayTabIds: [] });
    expect(discardMock).toHaveBeenCalledTimes(1);
  });

  it("review keeps the draft when an old lease delivers the receipt", async () => {
    const { watchTransferSettlement, makeDiscardIntent } = await import("./closeDiscard");
    readyTabs([localTab("a", 0, "/docs/a.html")], { leaseId: "old", epoch: 7 });
    seedDoc("/docs/a.html", { revision: 3 });
    const intent = makeDiscardIntent({ path: "/docs/a.html", editVersion: 3,
      tabIds: ["a"], operationId: 1, intent: "transfer" });
    watchTransferSettlement({ transferId: "x-old", sourceWindow: "main",
      sourceGroupId: "group-main", tabIds: ["a"], intents: [intent] });
    readyTabs([webTab("w", 0)], { leaseId: "new", epoch: 8 });
    useBrowserStore.getState().applyBrowserChange({
      kind: "transfer", epoch: 7, groupId: "group-main", revision: 6,
      delta: { transferId: "x-old", status: "committed", sourceWindow: "main",
        sourceGroupId: "group-main", sourceLeaseId: "old", sourceEpoch: 7,
        movedTabIds: ["a"], stayTabIds: [] },
    });
    await vi.dynamicImportSettled();
    expect(discardMock).not.toHaveBeenCalled();
  });

  it("review keeps clean child approval until the final ACK", async () => {
    const { browserExitFinalizeAck } = await import("../ipc/browser");
    vi.mocked(browserExitFinalizeAck).mockClear();
    readyTabs([webTab("w", 0)]);
    harness.exitChild = true;
    await handleBrowserExitRequest({ operationId: "batch-clean", window: "browser-x", groupId: "g", intent: "exit" });
    expect(actionsOfType("close.commit")).toHaveLength(1);
    emitExitStatus({ operationId: "batch-clean", window: "browser-x", sourceWindow: "main", status: "finalized" });
    expect(browserExitFinalizeAck).toHaveBeenCalledTimes(1);
  });

  it("review keeps the exit guard closed for a newly opened dirty tab", async () => {
    const { verifyBrowserExitGuard } = await import("./exitCoordinator");
    readyTabs([webTab("w", 0)]);
    expect(await guardBrowserCloseBeforeExit()).toBe(true);
    readyTabs([webTab("w", 0), localTab("b", 1, "/docs/b.html")], { revision: 6 });
    seedDoc("/docs/b.html", { revision: 1, dirty: true });
    expect(verifyBrowserExitGuard()).toBe(false);
  });

  it("review keeps the address for the destination despite a source refresh", async () => {
    const { stashAddressDraftsForTransfer } = await import("./localHtmlTransferState");
    const { withTransferredAddressDrafts } = await import("./addressDrafts");
    const snapshot = readyTabs([webTab("w", 0)]);
    stashAddressDraftsForTransfer({ w: "unsubmitted input" });
    withTransferredAddressDrafts({ w: "unsubmitted input" }, snapshot);
    const target = { ...snapshot, group: { ...snapshot.group, id: "other", windowLabel: "browser-x" } };
    expect(withTransferredAddressDrafts({}, target).w).toBe("unsubmitted input");
  });

  it("review keeps unrelated batches from acknowledging stub exit", async () => {
    const { invokeBrowser } = await import("../../stubs/commands/browser");
    const ack = await invokeBrowser("browser_exit_finalize_ack", { operationId: "never-started" });
    expect(ack).toMatchObject({ accepted: false });
  });

  it("review keeps failed handoffs out of persistent storage", async () => {
    const { stashAddressDraftsForTransfer, clearAddressDraftTransfer } = await import("./localHtmlTransferState");
    try {
      stashAddressDraftsForTransfer({ w: "unsent-qa-input" });
      expect(localStorage.getItem("taomni.browser.addressDraftTransfer.v1") ?? "").not.toContain("unsent-qa-input");
    } finally {
      clearAddressDraftTransfer(["w"]);
    }
  });
});

describe("review round 5", () => {
  it("rejects a newly loaded dirty document on an existing page", async () => {
    const { verifyBrowserExitGuard } = await import("./exitCoordinator");
    readyTabs([localTab("a", 0, "/docs/a.html")]);
    expect(await guardBrowserCloseBeforeExit()).toBe(true);
    seedDoc("/docs/a.html", { revision: 1, dirty: true });
    expect(verifyBrowserExitGuard()).toBe(false);
  });

  it("rejects a receipt missing owner, lease and epoch", async () => {
    const { watchTransferSettlement, makeDiscardIntent, handleBrowserTransferReceipt } =
      await import("./closeDiscard");
    readyTabs([localTab("a", 0, "/docs/a.html")]);
    seedDoc("/docs/a.html", { revision: 3 });
    const intent = makeDiscardIntent({ path: "/docs/a.html", editVersion: 3,
      tabIds: ["a"], operationId: 1, intent: "transfer" });
    watchTransferSettlement({ transferId: "x5", sourceWindow: "main",
      sourceGroupId: "group-main", sourceLeaseId: "lease-1", sourceEpoch: 7,
      tabIds: ["a"], intents: [intent] });
    handleBrowserTransferReceipt({ transferId: "x5", status: "committed",
      movedTabIds: ["a"], stayTabIds: [] });
    expect(discardMock).not.toHaveBeenCalled();
  });

  it("waits for the real receipt after transfer.confirm", async () => {
    const { waitForLeave } = await import("./closeTestSupport");
    const { submitBrowserLeaveDecision } = await import("./closeCoordinator");
    const { executeBrowserCommand } = await import("./browserCommands");
    const { browserApply } = await import("../ipc/browser");
    const { handleBrowserTransferReceipt } = await import("./closeDiscard");
    readyTabs([localTab("a", 0, "/docs/a.html"), webTab("w", 1)]);
    seedDoc("/docs/a.html", { revision: 3 });
    vi.mocked(browserApply)
      .mockResolvedValueOnce({ accepted: true, revision: 5, result: {
        transferId: "x-confirm", committed: false, movedTabIds: [], stayTabIds: [],
        requiresReloadConfirm: true, reloadTabIds: ["w"], platformLeaveSupported: true,
      } })
      .mockResolvedValueOnce({ accepted: true, revision: 6, result: {
        transferId: "x-confirm", blocked: false, confirmed: true, committed: true,
      } });
    const run = executeBrowserCommand("moveGroup");
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    await waitForLeave();
    submitBrowserLeaveDecision(true);
    expect(await run).toBe(true);
    readyTabs([], { revision: 6 });
    const receipt = { transferId: "x-confirm", status: "committed",
      sourceWindow: "main", sourceGroupId: "group-main", sourceLeaseId: "lease-1",
      sourceEpoch: 7, movedTabIds: ["a", "w"], stayTabIds: [] };
    handleBrowserTransferReceipt(receipt);
    handleBrowserTransferReceipt(receipt);
    expect(discardMock).toHaveBeenCalledTimes(1);
  });

  it("refuses an ACK before the finalized event", async () => {
    const { invokeBrowser } = await import("../../stubs/commands/browser");
    const start = await invokeBrowser("browser_exit_prepare", { docs: [] });
    const operationId = (start as { result: { operationId: string } }).result.operationId;
    const commit = await invokeBrowser("browser_exit_commit", {
      operationId, decisions: [], confirmedLeave: [],
    });
    expect(commit).toMatchObject({ result: { mode: "confirmed" } });
    const response = await invokeBrowser("browser_exit_finalize_ack", { operationId });
    expect(response).toMatchObject({ accepted: false });
  });

  it("delivers an address across independent renderer modules", async () => {
    const source = await import("./localHtmlTransferState");
    source.setAddressDraftSourceProvider(() => ({ windowLabel: "main", groupId: "group-main" }));
    source.stashAddressDraftsForTransfer({ w: "typed-but-not-submitted" });
    vi.resetModules();
    const target = await import("./localHtmlTransferState");
    expect(target).not.toBe(source);
    expect(target.peekOrTakeAddressDraftForTransfer("w", false, {
      windowLabel: "browser-x", groupId: "target",
    })).toBe("typed-but-not-submitted");
  });
});
