import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BrowserAction } from "../ipc/browser";
import {
  actionsOfType,
  closeHarnessAfterEach,
  discardMock,
  harness,
  localTab,
  readyTabs,
  releaseMock,
  resetCloseHarness,
  saveMock,
  seedDoc,
  snapshotOf,
  waitForLeave,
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

import { useBrowserStore } from "../../stores/browserStore";
import { useDocumentStore } from "../../stores/documentStore";
import {
  browserCloseTabIds,
  collectDirtyLocalDocuments,
  confirmBrowserTransfer,
  guardBrowserCloseBeforeExit,
  isBrowserWindowCloseApproved,
  prepareBrowserTransfer,
  requestBrowserClose,
  requestBrowserWindowClose,
  resetBrowserWindowCloseApproval,
  submitBrowserCloseDecision,
  useBrowserClosePromptStore,
  useBrowserLeavePromptStore,
  type BrowserTransferPrepareResult,
} from "./closeCoordinator";

beforeEach(resetCloseHarness);
afterEach(closeHarnessAfterEach);

describe("browserCloseTabIds and dirty collection", () => {
  it("freezes close candidates in visible tab order for every close command", () => {
    const snapshot = snapshotOf([webTab("a", 0), webTab("b", 1), webTab("c", 2), webTab("d", 3)], "b");
    expect(browserCloseTabIds("close", "b", snapshot)).toEqual(["b"]);
    expect(browserCloseTabIds("closeOthers", "b", snapshot)).toEqual(["a", "c", "d"]);
    expect(browserCloseTabIds("closeRight", "b", snapshot)).toEqual(["c", "d"]);
    expect(browserCloseTabIds("closeAll", undefined, snapshot)).toEqual(["a", "b", "c", "d"]);
    expect(browserCloseTabIds("close", "missing", snapshot)).toBeNull();
    expect(browserCloseTabIds("closeRight", "d", snapshot)).toEqual([]);
  });
  it("collects dirty local documents by canonical path and includes background tabs", () => {
    const tabs = [webTab("a", 0), localTab("b", 1, "/docs/report.html"), localTab("c", 2, "/docs/clean.html"), localTab("d", 3, "/docs/report.html")];
    readyTabs(tabs);
    seedDoc("/docs/report.html", { revision: 4 });
    seedDoc("/docs/clean.html", { dirty: false });
    const dirty = collectDirtyLocalDocuments(["a", "b", "c", "d"]);
    expect(dirty).toHaveLength(1);
    expect(dirty[0]).toMatchObject({ tabId: "b", path: "/docs/report.html", key: "/docs/report.html", editVersion: 4 });
  });
});
describe("requestBrowserClose", () => {
  it("passes clean closes through prepare/commit with the frozen base revision", async () => {
    readyTabs([webTab("a", 0), localTab("b", 1, "/docs/clean.html")]);
    seedDoc("/docs/clean.html", { dirty: false });
    const result = await requestBrowserClose("close", { tabId: "a" });
    expect(result).toMatchObject({ handled: true, closed: true, requestedTabIds: ["a"], reason: "done", mode: "closed" });
    expect(actionsOfType("close.prepare")).toEqual([{ type: "close.prepare", kind: "tab", tabId: "a", docs: [] }]);
    expect(harness.applyCalls[0]).toMatchObject({ baseRevision: 5, leaseId: "lease-1", epoch: 7 });
    expect(actionsOfType("close.commit")).toHaveLength(1);
    expect(actionsOfType("close.cancel")).toHaveLength(0);
  });
  it("routes close others, right and all through prepare/commit with frozen anchors", async () => {
    readyTabs([webTab("a", 0), webTab("b", 1), webTab("c", 2)], { activeTabId: "b" });
    expect(await requestBrowserClose("closeOthers", { tabId: "b" })).toMatchObject({ closed: true, requestedTabIds: ["a", "c"] });
    expect(actionsOfType("close.prepare").at(-1)).toMatchObject({ type: "close.prepare", kind: "others", tabId: "b" });
    expect(await requestBrowserClose("closeRight", { tabId: "a" })).toMatchObject({ closed: true, requestedTabIds: ["b", "c"] });
    expect(actionsOfType("close.prepare").at(-1)).toMatchObject({ type: "close.prepare", kind: "right", tabId: "a" });
    expect(await requestBrowserClose("closeAll")).toMatchObject({ closed: true, requestedTabIds: ["a", "b", "c"] });
    expect(actionsOfType("close.prepare").at(-1)).toMatchObject({ type: "close.prepare", kind: "all" });
  });
  it("prompts for a dirty local HTML tab and cancels Core's guard without closing on cancel", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    const run = requestBrowserClose("close", { tabId: "local" });
    await waitForPrompt();
    expect(useBrowserClosePromptStore.getState().entries[0]).toMatchObject({ path: "/docs/report.html", editVersion: 3, canSave: true });
    submitBrowserCloseDecision("cancel");
    await expect(run).resolves.toMatchObject({ handled: true, closed: false, reason: "cancelled" });
    expect(actionsOfType("close.commit")).toHaveLength(0);
    expect(actionsOfType("close.cancel")).toHaveLength(1);
    expect(saveMock).not.toHaveBeenCalled();
    expect(discardMock).not.toHaveBeenCalled();
    expect(useDocumentStore.getState().documents["/docs/report.html"]?.dirty).toBe(true);
  });
  it("saves a dirty local HTML document before committing saved decisions", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    const run = requestBrowserClose("close", { tabId: "local" });
    await waitForPrompt();
    submitBrowserCloseDecision("save");
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(saveMock).toHaveBeenCalledTimes(1);
    expect(saveMock).toHaveBeenCalledWith("/docs/report.html");
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({
      type: "close.commit",
      decisions: [{ tabId: "local", editVersion: 3, decision: "saved" }],
    });
    expect(useDocumentStore.getState().documents["/docs/report.html"]?.dirty).toBe(false);
  });
  it("discards changes without saving when the user discards", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    const run = requestBrowserClose("close", { tabId: "local" });
    await waitForPrompt();
    submitBrowserCloseDecision("discard");
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(saveMock).not.toHaveBeenCalled();
    expect(discardMock).toHaveBeenCalledWith("/docs/report.html");
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({ decisions: [{ tabId: "local", editVersion: 3, decision: "discarded" }] });
  });
  it("keeps the dialog open with an inline conflict error when saving fails, then retries", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    saveMock.mockRejectedValueOnce(new Error("conflict: File changed on disk"));
    const run = requestBrowserClose("close", { tabId: "local" });
    await waitForPrompt();
    submitBrowserCloseDecision("save");
    await vi.waitFor(() => {
      const prompt = useBrowserClosePromptStore.getState();
      expect(prompt.active).toBe(true);
      expect(prompt.pending).toBeNull();
      expect(prompt.error?.kind).toBe("conflict");
    });
    expect(actionsOfType("close.commit")).toHaveLength(0);
    expect(useDocumentStore.getState().documents["/docs/report.html"]?.dirty).toBe(true);
    submitBrowserCloseDecision("save");
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(saveMock).toHaveBeenCalledTimes(2);
    expect(actionsOfType("close.commit")).toHaveLength(1);
  });
  it("aborts a batch when a later document is cancelled and commits only after every decision", async () => {
    readyTabs([localTab("local-a", 0, "/docs/a.html"), localTab("local-b", 1, "/docs/b.html")]);
    seedDoc("/docs/a.html", { revision: 3 });
    seedDoc("/docs/b.html", { revision: 4 });
    const first = requestBrowserClose("closeAll");
    await waitForPrompt(0);
    expect(useBrowserClosePromptStore.getState().entries.map((entry) => entry.path)).toEqual(["/docs/a.html", "/docs/b.html"]);
    submitBrowserCloseDecision("save");
    await waitForPrompt(1);
    submitBrowserCloseDecision("cancel");
    await expect(first).resolves.toMatchObject({ handled: true, closed: false, reason: "cancelled" });
    expect(saveMock).toHaveBeenCalledTimes(1);
    expect(actionsOfType("close.commit")).toHaveLength(0);
    expect(actionsOfType("close.cancel")).toHaveLength(1);
    expect(useDocumentStore.getState().documents["/docs/b.html"]?.dirty).toBe(true);

    const second = requestBrowserClose("closeAll");
    await waitForPrompt(0);
    expect(useBrowserClosePromptStore.getState().entries).toHaveLength(1);
    submitBrowserCloseDecision("save");
    await expect(second).resolves.toMatchObject({ closed: true, requestedTabIds: ["local-a", "local-b"] });
    // local-a was already saved by the first attempt, so only local-b is dirty now.
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({
      type: "close.commit",
      decisions: [{ tabId: "local-b", editVersion: 4, decision: "saved" }],
    });
  });
  it("ignores duplicate submissions while saving and rejects overlapping operations", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    let finishSave!: () => void;
    saveMock.mockImplementationOnce(() => new Promise<void>((resolve) => {
      finishSave = () => {
        useDocumentStore.setState((state) => {
          const document = state.documents["/docs/report.html"];
          return { documents: { ...state.documents, "/docs/report.html": { ...document, dirty: false, revision: document.revision + 1 } } };
        });
        resolve();
      };
    }));
    const run = requestBrowserClose("close", { tabId: "local" });
    await waitForPrompt();
    await expect(requestBrowserClose("closeAll")).resolves.toMatchObject({ handled: true, closed: false, reason: "busy" });
    await expect(prepareBrowserTransfer(["local"], "detached")).resolves.toMatchObject({ ok: false, reason: "busy" });
    submitBrowserCloseDecision("save");
    await vi.waitFor(() => expect(saveMock).toHaveBeenCalledTimes(1));
    expect(useBrowserClosePromptStore.getState().pending).toBe("save");
    submitBrowserCloseDecision("save");
    submitBrowserCloseDecision("discard");
    submitBrowserCloseDecision("cancel");
    expect(useBrowserClosePromptStore.getState().pending).toBe("save");
    finishSave();
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(saveMock).toHaveBeenCalledTimes(1);
    expect(actionsOfType("close.commit")).toHaveLength(1);
  });
  it("cancels and re-prepares when the frozen state changes while the dialog is open", async () => {
    readyTabs([webTab("a", 0), localTab("b", 1, "/docs/b.html")], { activeTabId: "a" });
    seedDoc("/docs/b.html", { revision: 3 });
    const run = requestBrowserClose("closeOthers", { tabId: "a" });
    await waitForPrompt(0);
    readyTabs([webTab("a", 0), localTab("b", 1, "/docs/b.html"), localTab("c", 2, "/docs/c.html")], { activeTabId: "a", revision: 6 });
    seedDoc("/docs/c.html", { revision: 2 });
    submitBrowserCloseDecision("save");
    await vi.waitFor(() => {
      const prompt = useBrowserClosePromptStore.getState();
      expect(prompt.active).toBe(true);
      expect(prompt.entries.map((entry) => entry.path)).toEqual(["/docs/b.html", "/docs/c.html"]);
    });
    expect(saveMock).not.toHaveBeenCalled();
    expect(actionsOfType("close.cancel")).toHaveLength(1);
    expect(actionsOfType("close.prepare")).toHaveLength(2);
    submitBrowserCloseDecision("save");
    await waitForPrompt(1);
    submitBrowserCloseDecision("save");
    await expect(run).resolves.toMatchObject({ closed: true, requestedTabIds: ["b", "c"] });
    expect(saveMock.mock.calls.map(([path]) => path)).toEqual(["/docs/b.html", "/docs/c.html"]);
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({ type: "close.commit" });
    expect(harness.applyCalls.at(-1)?.baseRevision).toBe(6);
  });
  it("re-collects when a document editVersion changes before the decision applies", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    const run = requestBrowserClose("close", { tabId: "local" });
    await waitForPrompt(0);
    seedDoc("/docs/report.html", { revision: 5, content: "<h1>newer</h1>" });
    submitBrowserCloseDecision("save");
    await vi.waitFor(() => {
      const prompt = useBrowserClosePromptStore.getState();
      expect(prompt.active).toBe(true);
      expect(prompt.entries[0].editVersion).toBe(5);
    });
    expect(saveMock).not.toHaveBeenCalled();
    expect(actionsOfType("close.cancel")).toHaveLength(1);
    submitBrowserCloseDecision("save");
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(saveMock).toHaveBeenCalledTimes(1);
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({ decisions: [{ tabId: "local", editVersion: 5, decision: "saved" }] });
  });
  it("re-prepares after a Core close-stale rejection", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    harness.conflictCommitOnce = true;
    const run = requestBrowserClose("close", { tabId: "local" });
    await waitForPrompt();
    submitBrowserCloseDecision("discard");
    // The deferred discard survives the stale rejection, so the restarted
    // preflight re-prompts for the same still-dirty document.
    await vi.waitFor(() => {
      expect(actionsOfType("close.prepare")).toHaveLength(2);
      expect(useBrowserClosePromptStore.getState().active).toBe(true);
    });
    expect(actionsOfType("close.commit")).toHaveLength(1);
    expect(harness.applyCalls.filter((call) => call.action.type === "close.prepare").map((call) => call.baseRevision)).toEqual([5, 6]);
    submitBrowserCloseDecision("discard");
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(actionsOfType("close.commit")).toHaveLength(2);
    expect(discardMock).toHaveBeenCalledTimes(1);
  });
  it("re-prompts for leave after Core blocks a commit with a newly blocked page", async () => {
    readyTabs([webTab("web", 0)]);
    harness.commitLeaveExtra = [{ tabId: "web", source: "form.example" }];
    const run = requestBrowserClose("close", { tabId: "web" });
    await waitForLeave();
    expect(useBrowserLeavePromptStore.getState().request).toMatchObject({ intent: "close", generic: false, leave: [{ tabId: "web", source: "form.example" }] });
    const { submitBrowserLeaveDecision } = await import("./closeCoordinator");
    submitBrowserLeaveDecision(true);
    await vi.waitFor(() => expect(actionsOfType("close.commit")).toHaveLength(2));
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({ type: "close.commit", confirmedLeave: ["web"] });
    await expect(run).resolves.toMatchObject({ closed: true });
  });
  it("confirms reported platform leave sources before closing and aborts on cancel", async () => {
    readyTabs([webTab("web", 0)]);
    harness.leave = [{ tabId: "web", source: "form.example" }];
    const cancelled = requestBrowserClose("close", { tabId: "web" });
    await waitForLeave();
    expect(useBrowserLeavePromptStore.getState().request).toMatchObject({ intent: "close", leave: [{ tabId: "web", source: "form.example" }], generic: false });
    const { submitBrowserLeaveDecision } = await import("./closeCoordinator");
    submitBrowserLeaveDecision(false);
    await expect(cancelled).resolves.toMatchObject({ handled: true, closed: false, reason: "cancelled" });
    expect(actionsOfType("close.commit")).toHaveLength(0);
    expect(actionsOfType("close.cancel")).toHaveLength(1);

    const confirmed = requestBrowserClose("close", { tabId: "web" });
    await waitForLeave();
    submitBrowserLeaveDecision(true);
    await expect(confirmed).resolves.toMatchObject({ closed: true });
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({ confirmedLeave: ["web"] });
  });
  it("shows the generic unsupported-leave warning for destructive batches and passes no confirmedLeave", async () => {
    readyTabs([webTab("a", 0), webTab("b", 1)]);
    harness.platformLeaveSupported = false;
    const run = requestBrowserClose("closeAll");
    await waitForLeave();
    expect(useBrowserLeavePromptStore.getState().request).toMatchObject({ intent: "close", generic: true, platformLeaveSupported: false, leave: [] });
    const { submitBrowserLeaveDecision } = await import("./closeCoordinator");
    submitBrowserLeaveDecision(true);
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({ confirmedLeave: [] });
  });
  it("releases background local tabs once and leaves the active tab to its pane cleanup", async () => {
    readyTabs([webTab("web", 0), localTab("bg", 1, "/docs/bg.html")], { activeTabId: "web" });
    seedDoc("/docs/bg.html", { revision: 3 });
    const run = requestBrowserClose("closeAll");
    await waitForPrompt();
    submitBrowserCloseDecision("discard");
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(releaseMock).toHaveBeenCalledTimes(1);
    expect(releaseMock).toHaveBeenCalledWith("/docs/bg.html");
  });
  it("does not release the active local tab from the coordinator", async () => {
    readyTabs([localTab("active", 0, "/docs/active.html")], { activeTabId: "active" });
    seedDoc("/docs/active.html", { revision: 3 });
    const run = requestBrowserClose("close", { tabId: "active" });
    await waitForPrompt();
    submitBrowserCloseDecision("discard");
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(releaseMock).not.toHaveBeenCalled();
  });
  it("reports a failed Core commit and keeps the document state", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    harness.failCommitOnce = true;
    const run = requestBrowserClose("close", { tabId: "local" });
    await waitForPrompt();
    submitBrowserCloseDecision("discard");
    await expect(run).resolves.toMatchObject({ handled: true, closed: false, reason: "failed" });
    expect(useBrowserStore.getState().notices.some((notice) => notice.code === "action-failed")).toBe(true);
    expect(actionsOfType("close.commit")).toHaveLength(1);
  });
});
describe("prepareBrowserTransfer", () => {
  it("prompts for dirty local documents before a transfer and aborts without Core on cancel", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html"), webTab("web", 1)]);
    seedDoc("/docs/report.html", { revision: 3 });
    const run = prepareBrowserTransfer(["local", "web"], "detached");
    await waitForPrompt();
    expect(useBrowserClosePromptStore.getState().intent).toBe("transfer");
    expect(harness.applyCalls).toHaveLength(0);
    submitBrowserCloseDecision("cancel");
    await expect(run).resolves.toMatchObject({ ok: false, reason: "cancelled" });
    expect(harness.applyCalls).toHaveLength(0);
    expect(saveMock).not.toHaveBeenCalled();
  });
  it("resolves dirty docs and returns snapshots for every target local tab", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html"), webTab("web", 1), localTab("clean", 2, "/docs/clean.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    seedDoc("/docs/clean.html", { dirty: false, revision: 1 });
    const run = prepareBrowserTransfer(["local", "web", "clean"], "main");
    await waitForPrompt();
    submitBrowserCloseDecision("save");
    const result = await run;
    expect(result).toMatchObject({ ok: true, reason: "ready", tabIds: ["local", "web", "clean"], baseRevision: 5 });
    expect(result.docs).toEqual([
      { tabId: "local", path: "/docs/report.html", editVersion: 3, dirty: true, readOnly: false, decision: "saved" },
      { tabId: "clean", path: "/docs/clean.html", editVersion: 1, dirty: false, readOnly: false, decision: "none" },
    ]);
    expect(saveMock).toHaveBeenCalledTimes(1);
    expect(harness.applyCalls).toHaveLength(0);
  });
  it("does not prompt for clean, read-only or needs-open local tabs", async () => {
    readyTabs([
      localTab("ro", 0, "/docs/remote.html", { readOnlyReason: "Remote temporary copy", source: "remote-temp" }),
      localTab("needs", 1, "/docs/restored.html", { needsOpen: true }),
    ]);
    seedDoc("/docs/remote.html", { dirty: false, readOnly: true, readOnlyReason: "Remote temporary copy" });
    const result = await prepareBrowserTransfer(["ro", "needs"], "detached");
    expect(result).toMatchObject({ ok: true, reason: "ready", tabIds: ["ro", "needs"] });
    expect(result.docs).toEqual([
      { tabId: "ro", path: "/docs/remote.html", editVersion: 3, dirty: false, readOnly: true, decision: "none" },
      { tabId: "needs", path: "/docs/restored.html", editVersion: 0, dirty: false, readOnly: false, decision: "none" },
    ]);
    expect(useBrowserClosePromptStore.getState().active).toBe(false);
  });
});
describe("confirmBrowserTransfer", () => {
  function prepareResult(overrides: Partial<BrowserTransferPrepareResult> = {}): BrowserTransferPrepareResult {
    return {
      transferId: "xfer-1", operationId: "xfer-1", targetWindow: "browser-x", targetGroupId: "group-x",
      target: "detached", tabIds: ["a", "b"], items: [], dirty: [], requiresReloadConfirm: true,
      reloadTabIds: ["a", "b"], stayTabIds: [], leave: [], platformLeaveSupported: true, destructive: true,
      ...overrides,
    };
  }
  it("shows the reload warning, cancels with transfer.abort, and confirms with transfer.confirm", async () => {
    readyTabs([webTab("a", 0), webTab("b", 1)]);
    const result = prepareResult({ leave: [{ tabId: "a", source: "form.example" }] });
    const cancelled = confirmBrowserTransfer(result);
    await waitForLeave();
    expect(useBrowserLeavePromptStore.getState().request).toMatchObject({ intent: "transfer", reloadCount: 2, leave: [{ tabId: "a", source: "form.example" }] });
    const { submitBrowserLeaveDecision } = await import("./closeCoordinator");
    submitBrowserLeaveDecision(false);
    await expect(cancelled).resolves.toMatchObject({ ok: false, reason: "cancelled" });
    expect(actionsOfType("transfer.abort")).toHaveLength(1);

    harness.transferGuards.set("xfer-1", { transferId: "xfer-1", tabIds: ["a", "b"], requiresReloadConfirm: true });
    const confirmed = confirmBrowserTransfer(result);
    await waitForLeave();
    submitBrowserLeaveDecision(true);
    await expect(confirmed).resolves.toMatchObject({ ok: true, reason: "confirmed" });
    expect(actionsOfType("transfer.confirm").at(-1)).toMatchObject({ type: "transfer.confirm", transferId: "xfer-1", confirmedLeave: ["a"] });
  });
  it("re-prompts when Core blocks transfer.confirm with a newly blocked leave page", async () => {
    readyTabs([webTab("a", 0)]);
    harness.transferGuards.set("xfer-1", { transferId: "xfer-1", tabIds: ["a"], requiresReloadConfirm: true });
    harness.transferConfirmBlockedOnce = true;
    harness.transferConfirmLeave = [{ tabId: "a", source: "late.example" }];
    const run = confirmBrowserTransfer(prepareResult({ tabIds: ["a"], reloadTabIds: ["a"] }));
    await waitForLeave();
    const { submitBrowserLeaveDecision } = await import("./closeCoordinator");
    submitBrowserLeaveDecision(true);
    await vi.waitFor(() => expect(useBrowserLeavePromptStore.getState().active).toBe(true));
    expect(useBrowserLeavePromptStore.getState().request?.leave).toEqual([{ tabId: "a", source: "late.example" }]);
    submitBrowserLeaveDecision(true);
    await expect(run).resolves.toMatchObject({ ok: true, reason: "confirmed" });
    expect(actionsOfType("transfer.confirm")).toHaveLength(2);
    expect(actionsOfType("transfer.confirm").at(-1)).toMatchObject({ confirmedLeave: ["a"] });
  });
});
describe("window close and exit guards", () => {
  it("allows exit when no browser surface is mounted", async () => {
    useBrowserStore.setState({ status: "idle", snapshot: null });
    await expect(guardBrowserCloseBeforeExit()).resolves.toBe(true);
  });
  it("confirms a clean main-window exit through close.prepare/commit (mode confirmed)", async () => {
    readyTabs([webTab("a", 0)]);
    await expect(guardBrowserCloseBeforeExit()).resolves.toBe(true);
    expect(actionsOfType("close.prepare")).toEqual([{ type: "close.prepare", kind: "window", docs: [] }]);
    expect(actionsOfType("close.commit")).toHaveLength(1);
    expect(actionsOfType("close.cancel")).toHaveLength(0);
  });
  it("aborts exit on cancel and keeps unsaved source intact", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    const run = guardBrowserCloseBeforeExit();
    await waitForPrompt();
    expect(useBrowserClosePromptStore.getState().intent).toBe("exit");
    submitBrowserCloseDecision("cancel");
    await expect(run).resolves.toBe(false);
    expect(useDocumentStore.getState().documents["/docs/report.html"]?.dirty).toBe(true);
    expect(actionsOfType("close.commit")).toHaveLength(0);
    expect(actionsOfType("close.cancel")).toHaveLength(1);
  });
  it("saves dirty source then confirms exit without mutating tabs", async () => {
    readyTabs([localTab("local", 0, "/docs/report.html")]);
    seedDoc("/docs/report.html", { revision: 3 });
    const run = guardBrowserCloseBeforeExit();
    await waitForPrompt();
    submitBrowserCloseDecision("save");
    await expect(run).resolves.toBe(true);
    expect(saveMock).toHaveBeenCalledTimes(1);
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({ decisions: [{ tabId: "local", editVersion: 3, decision: "saved" }] });
  });
  it("approves detached window close through the window close flow and resets on rollback", async () => {
    readyTabs([webTab("a", 0)]);
    harness.snapshot = { ...harness.snapshot!, group: { ...harness.snapshot!.group, windowLabel: "browser-win-1" } };
    const run = requestBrowserWindowClose();
    await expect(run).resolves.toMatchObject({ approved: true });
    expect(isBrowserWindowCloseApproved()).toBe(true);
    expect(actionsOfType("close.prepare").at(-1)).toMatchObject({ type: "close.prepare", kind: "window" });
    expect(actionsOfType("close.commit")).toHaveLength(1);
    resetBrowserWindowCloseApproval();
    expect(isBrowserWindowCloseApproved()).toBe(false);
  });
});