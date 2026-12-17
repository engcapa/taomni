/**
 * Review round 2 S01 regressions: a deferred discard must survive a later
 * cancellation, leave refusal, save failure, commit failure or rollback, and
 * must only be applied after the final close/transfer commits at the same
 * edit version (bound to canonical path, owner tabs and operation).
 */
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

import { useDocumentStore } from "../../stores/documentStore";
import {
  prepareBrowserTransfer,
  requestBrowserClose,
  submitBrowserCloseDecision,
  submitBrowserLeaveDecision,
  useBrowserClosePromptStore,
} from "./closeCoordinator";

beforeEach(resetCloseHarness);
afterEach(closeHarnessAfterEach);

describe("S01 deferred discard", () => {
  it.each(["closeAll", "transfer"] as const)("review keeps draft after discard then cancel in %s", async (mode) => {
    readyTabs([localTab("a", 0, "/docs/a.html"), localTab("b", 1, "/docs/b.html")]);
    seedDoc("/docs/a.html", { revision: 3 });
    seedDoc("/docs/b.html", { revision: 4 });
    const before = useDocumentStore.getState().documents["/docs/a.html"];
    const run = mode === "closeAll" ? requestBrowserClose("closeAll") : prepareBrowserTransfer(["a", "b"], "detached");
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    await waitForPrompt(1);
    submitBrowserCloseDecision("cancel");
    await expect(run).resolves.toMatchObject({ reason: "cancelled" });
    expect(actionsOfType("close.commit")).toHaveLength(0);
    expect(useDocumentStore.getState().documents["/docs/a.html"]).toEqual(before);
    expect(discardMock).not.toHaveBeenCalled();
  });

  it("keeps a discarded draft when a later leave refusal cancels the batch", async () => {
    readyTabs([localTab("a", 0, "/docs/a.html"), webTab("w", 1)]);
    seedDoc("/docs/a.html", { revision: 3 });
    harness.leave = [{ tabId: "w", source: "form.example" }];
    const before = useDocumentStore.getState().documents["/docs/a.html"];
    const run = requestBrowserClose("closeAll");
    await waitForLeave();
    submitBrowserLeaveDecision(false);
    await expect(run).resolves.toMatchObject({ closed: false, reason: "cancelled" });
    expect(discardMock).not.toHaveBeenCalled();
    expect(useDocumentStore.getState().documents["/docs/a.html"]).toEqual(before);
  });

  it("keeps a discarded draft when a later save fails and the user cancels", async () => {
    readyTabs([localTab("a", 0, "/docs/a.html"), localTab("b", 1, "/docs/b.html")]);
    seedDoc("/docs/a.html", { revision: 3 });
    seedDoc("/docs/b.html", { revision: 4 });
    saveMock.mockRejectedValueOnce(new Error("conflict: File changed on disk"));
    const before = useDocumentStore.getState().documents["/docs/a.html"];
    const run = requestBrowserClose("closeAll");
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    await waitForPrompt(1);
    submitBrowserCloseDecision("save");
    await vi.waitFor(() => expect(useBrowserClosePromptStore.getState().error?.kind).toBe("conflict"));
    submitBrowserCloseDecision("cancel");
    await expect(run).resolves.toMatchObject({ closed: false, reason: "cancelled" });
    expect(discardMock).not.toHaveBeenCalled();
    expect(useDocumentStore.getState().documents["/docs/a.html"]).toEqual(before);
    expect(useDocumentStore.getState().documents["/docs/b.html"]?.dirty).toBe(true);
  });

  it("keeps a discarded draft when Core commit fails", async () => {
    readyTabs([localTab("a", 0, "/docs/a.html")]);
    seedDoc("/docs/a.html", { revision: 3 });
    harness.failCommitOnce = true;
    const before = useDocumentStore.getState().documents["/docs/a.html"];
    const run = requestBrowserClose("close", { tabId: "a" });
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    await expect(run).resolves.toMatchObject({ closed: false, reason: "failed" });
    expect(actionsOfType("close.commit")).toHaveLength(1);
    expect(discardMock).not.toHaveBeenCalled();
    expect(useDocumentStore.getState().documents["/docs/a.html"]).toEqual(before);
  });

  it("keeps a discarded draft when the commit conflicts and the retry is cancelled", async () => {
    readyTabs([localTab("a", 0, "/docs/a.html")]);
    seedDoc("/docs/a.html", { revision: 3 });
    harness.conflictCommitOnce = true;
    const before = useDocumentStore.getState().documents["/docs/a.html"];
    const run = requestBrowserClose("close", { tabId: "a" });
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    // The conflict restarts preflight with the still-dirty draft re-prompted.
    await vi.waitFor(() => {
      expect(useBrowserClosePromptStore.getState().active).toBe(true);
      expect(actionsOfType("close.prepare")).toHaveLength(2);
    });
    expect(useDocumentStore.getState().documents["/docs/a.html"]).toEqual(before);
    expect(discardMock).not.toHaveBeenCalled();
    submitBrowserCloseDecision("cancel");
    await expect(run).resolves.toMatchObject({ closed: false, reason: "cancelled" });
    expect(useDocumentStore.getState().documents["/docs/a.html"]).toEqual(before);
    expect(discardMock).not.toHaveBeenCalled();
  });

  it("applies discard once after a successful close commit at the same version", async () => {
    readyTabs([localTab("a", 0, "/docs/a.html")]);
    seedDoc("/docs/a.html", { revision: 3 });
    const run = requestBrowserClose("close", { tabId: "a" });
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({
      decisions: [{ tabId: "a", editVersion: 3, decision: "discarded" }],
    });
    expect(discardMock).toHaveBeenCalledTimes(1);
    expect(discardMock).toHaveBeenCalledWith("/docs/a.html");
    const after = useDocumentStore.getState().documents["/docs/a.html"];
    expect(after?.dirty).toBe(false);
    expect(after?.content).toBe("<h1>saved</h1>");
  });

  it("re-prompts instead of discarding when a newer edit lands after the decision", async () => {
    readyTabs([localTab("a", 0, "/docs/a.html")]);
    seedDoc("/docs/a.html", { revision: 3 });
    const run = requestBrowserClose("close", { tabId: "a" });
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    // A newer edit before commit invalidates the frozen version: Core is asked
    // to cancel this guard and preflight again instead of overwriting.
    seedDoc("/docs/a.html", { revision: 5, content: "<h1>newer</h1>", dirty: true });
    await vi.waitFor(() => {
      expect(actionsOfType("close.cancel").length).toBeGreaterThan(0);
      expect(useBrowserClosePromptStore.getState().active).toBe(true);
    });
    expect(actionsOfType("close.commit")).toHaveLength(0);
    expect(discardMock).not.toHaveBeenCalled();
    expect(useBrowserClosePromptStore.getState().entries[0]).toMatchObject({
      path: "/docs/a.html",
      editVersion: 5,
    });
    submitBrowserCloseDecision("cancel");
    await expect(run).resolves.toMatchObject({ closed: false, reason: "cancelled" });
    expect(useDocumentStore.getState().documents["/docs/a.html"]).toMatchObject({
      content: "<h1>newer</h1>",
      revision: 5,
      dirty: true,
    });
    expect(discardMock).not.toHaveBeenCalled();
  });

  it("skips discard when another open tab still owns the canonical path", async () => {
    readyTabs([localTab("a", 0, "/docs/a.html"), localTab("b", 1, "/docs/a.html"), webTab("w", 2)], { activeTabId: "w" });
    seedDoc("/docs/a.html", { revision: 3 });
    const run = requestBrowserClose("close", { tabId: "a" });
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(discardMock).not.toHaveBeenCalled();
    expect(releaseMock).not.toHaveBeenCalled();
    expect(useDocumentStore.getState().documents["/docs/a.html"]?.dirty).toBe(true);
  });

  it("applies discard once for a duplicated canonical path in one batch", async () => {
    readyTabs([localTab("a", 0, "/docs/a.html"), localTab("b", 1, "/docs/a.html")]);
    seedDoc("/docs/a.html", { revision: 3 });
    const run = requestBrowserClose("closeAll");
    await waitForPrompt(0);
    submitBrowserCloseDecision("discard");
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(discardMock).toHaveBeenCalledTimes(1);
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({
      decisions: [
        { tabId: "a", editVersion: 3, decision: "discarded" },
        { tabId: "b", editVersion: 3, decision: "discarded" },
      ],
    });
  });
});
