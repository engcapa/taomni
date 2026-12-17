/**
 * Review round 2 S02: explicit tri-state leave confirmation. Loaded pages on a
 * platform without a reliable probe (or after a timeout/missing view) require an
 * explicit impact confirmation, including single-page close; blank/unloaded
 * pages and lossless live moves never prompt.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { BrowserAction } from "../ipc/browser";
import {
  actionsOfType,
  closeHarnessAfterEach,
  harness,
  readyTabs,
  resetCloseHarness,
  waitForLeave,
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
  confirmBrowserTransfer,
  requestBrowserClose,
  submitBrowserLeaveDecision,
  useBrowserLeavePromptStore,
  type BrowserTransferPrepareResult,
} from "./closeCoordinator";

beforeEach(resetCloseHarness);
afterEach(closeHarnessAfterEach);

describe("S02 tri-state leave confirmation", () => {
  it("prompts conservatively for a single loaded page when the platform cannot probe", async () => {
    readyTabs([webTab("web", 0), webTab("blank", 1)]);
    harness.platformLeaveSupported = false;
    harness.leave = [{ tabId: "web", source: "example.test" }];
    const run = requestBrowserClose("close", { tabId: "web" });
    await waitForLeave();
    expect(useBrowserLeavePromptStore.getState().request).toMatchObject({
      intent: "close",
      generic: true,
      platformLeaveSupported: false,
      leave: [{ tabId: "web", source: "example.test" }],
    });
    submitBrowserLeaveDecision(true);
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(actionsOfType("close.commit").at(-1)).toMatchObject({ confirmedLeave: ["web"] });
  });

  it("aborts a single-page close when the conservative impact confirmation is cancelled", async () => {
    readyTabs([webTab("web", 0)]);
    harness.platformLeaveSupported = false;
    harness.leave = [{ tabId: "web", source: "example.test" }];
    const run = requestBrowserClose("close", { tabId: "web" });
    await waitForLeave();
    submitBrowserLeaveDecision(false);
    await expect(run).resolves.toMatchObject({ closed: false, reason: "cancelled" });
    expect(actionsOfType("close.commit")).toHaveLength(0);
    expect(actionsOfType("close.cancel")).toHaveLength(1);
  });

  it("does not prompt for a blank or unloaded page on an unsupported platform", async () => {
    readyTabs([{ ...webTab("blank", 0), phase: "blank", committedUrl: null }]);
    harness.platformLeaveSupported = false;
    await expect(requestBrowserClose("close", { tabId: "blank" })).resolves.toMatchObject({ closed: true });
    expect(useBrowserLeavePromptStore.getState().active).toBe(false);
  });

  it("does not prompt for a lossless live move to another window", async () => {
    readyTabs([webTab("web", 0)]);
    const result: BrowserTransferPrepareResult = {
      transferId: "xfer-1",
      operationId: "xfer-1",
      targetWindow: "browser-x",
      targetGroupId: "group-x",
      target: "detached",
      tabIds: ["web"],
      items: [],
      dirty: [],
      requiresReloadConfirm: false,
      reloadTabIds: [],
      stayTabIds: [],
      leave: [],
      platformLeaveSupported: false,
      leaveState: "allowed",
      destructive: false,
    };
    await expect(confirmBrowserTransfer(result)).resolves.toMatchObject({ ok: true, reason: "confirmed" });
    expect(useBrowserLeavePromptStore.getState().active).toBe(false);
  });

  it("re-prompts leave when a page navigates after confirmation invalidates the guard", async () => {
    readyTabs([webTab("web", 0)]);
    harness.leave = [{ tabId: "web", source: "form.example" }];
    harness.conflictCommitOnce = true;
    const run = requestBrowserClose("close", { tabId: "web" });
    await waitForLeave();
    submitBrowserLeaveDecision(true);
    // Commit went stale (e.g. navigation after confirmation) and the guard was
    // re-prepared, so leave must be confirmed again before closing.
    await vi.waitFor(() => {
      expect(actionsOfType("close.prepare")).toHaveLength(2);
      expect(useBrowserLeavePromptStore.getState().active).toBe(true);
    });
    submitBrowserLeaveDecision(false);
    await expect(run).resolves.toMatchObject({ closed: false, reason: "cancelled" });
    expect(actionsOfType("close.commit")).toHaveLength(1);
    expect(actionsOfType("close.cancel").length).toBeGreaterThan(0);
    expect(harness.guards.size).toBe(0);
  });
});
