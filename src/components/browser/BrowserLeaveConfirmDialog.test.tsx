import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { BrowserAction, BrowserTab } from "../../lib/ipc/browser";

const harness = vi.hoisted(() => ({
  applyCalls: [] as BrowserAction[],
  leave: [] as { tabId: string; source: string }[],
  platformLeaveSupported: true,
  requiresReloadConfirm: false,
  reloadTabIds: [] as string[],
  blockedOnce: false,
}));

vi.mock("../../lib/ipc/browser", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc/browser")>();
  const applyMock = async (args: { action: BrowserAction }) => {
    harness.applyCalls.push(args.action);
    const action = args.action;
    const state = await import("../../stores/browserStore");
    const snapshot = state.useBrowserStore.getState().snapshot;
    const revision = snapshot?.revision ?? 5;
    if (action.type === "close.prepare") {
      const tabs = snapshot?.group.tabs ?? [];
      return {
        accepted: true,
        revision,
        result: {
          operationId: "op-1", kind: action.kind, target: action.kind === "window" ? "window" : "close",
          ownerWindow: snapshot?.group.windowLabel ?? "main", groupId: snapshot?.group.id ?? "group-main",
          revision, tabIds: tabs.map((tab) => tab.id),
          items: tabs.map((tab, order) => ({ tabId: tab.id, kind: tab.kind, title: tab.title, pinned: tab.pinned, order, navId: tab.navId, phase: tab.phase })),
          dirty: [], leave: harness.leave, platformLeaveSupported: harness.platformLeaveSupported, destructive: true,
          leaveState: harness.platformLeaveSupported ? "needs-confirm" : "unknown",
        },
      };
    }
    if (action.type === "close.commit") {
      return {
        accepted: true,
        revision,
        result: {
          operationId: action.operationId, cancelled: false, blocked: false, mode: "confirmed",
          closedTabs: [], activeTabId: snapshot?.group.activeTabId ?? null, merged: false, closing: false,
        },
      };
    }
    if (action.type === "transfer.prepare") {
      const transferId = "xfer-1";
      return {
        accepted: true,
        revision,
        result: {
          transferId, operationId: transferId, targetWindow: "browser-x", targetGroupId: "group-x", target: action.target,
          tabIds: action.tabIds, items: [], dirty: [], requiresReloadConfirm: harness.requiresReloadConfirm,
          reloadTabIds: harness.reloadTabIds, stayTabIds: [], leave: harness.leave,
          platformLeaveSupported: harness.platformLeaveSupported, destructive: harness.requiresReloadConfirm,
        },
      };
    }
    if (action.type === "transfer.confirm") {
      if (harness.blockedOnce) {
        harness.blockedOnce = false;
        return {
          accepted: true,
          revision,
          result: { transferId: action.transferId, confirmed: false, blocked: true, leave: harness.leave, platformLeaveSupported: true, committed: false },
        };
      }
      return { accepted: true, revision, result: { transferId: action.transferId, confirmed: true, blocked: false, committed: true } };
    }
    return { accepted: true, revision, result: undefined };
  };
  return {
    ...actual,
    browserApply: vi.fn(applyMock),
    browserSnapshot: vi.fn(async () => null),
    browserRelease: vi.fn(async () => undefined),
    listenBrowserChanges: vi.fn(async () => () => undefined),
    listenBrowserOpenRequests: vi.fn(async () => () => undefined),
    listenBrowserPreferences: vi.fn(async () => () => undefined),
    listenBrowserCommands: vi.fn(async () => () => undefined),
    listenBrowserExitRequests: vi.fn(async () => () => undefined),
    listenBrowserExitStatus: vi.fn(async () => () => undefined),
    browserExitPrepare: vi.fn(async (docs: import("../../lib/ipc/browser").LocalDocSnapshot[]) => {
      const result = await applyMock({ action: { type: "close.prepare", kind: "window", docs } });
      const value = result.result as Record<string, unknown>;
      return { ...result, result: { ...value, exitBatch: true, exitWindows: [{ window: "main", groupId: "group-main", hasLease: true, status: "pending", tabIds: value.tabIds ?? [], localTabs: [] }] } };
    }),
    browserExitCommit: vi.fn(async (operationId: string, decisions: import("../../lib/ipc/browser").LocalDocDecision[], confirmedLeave: string[]) => {
      const result = await applyMock({ action: { type: "close.commit", operationId, decisions, confirmedLeave } });
      return { ...result, result: { ...(result.result as Record<string, unknown>), exitBatch: true } };
    }),
    browserExitCancel: vi.fn(async (operationId: string) => applyMock({ action: { type: "close.cancel", operationId } })),
  };
});

import { setLocale } from "../../lib/i18n";
import { resetBrowserStoreForTests, useBrowserStore } from "../../stores/browserStore";
import { useDocumentStore } from "../../stores/documentStore";
import {
  confirmBrowserTransfer,
  guardBrowserCloseBeforeExit,
  requestBrowserWindowClose,
  resetBrowserCloseCoordinatorForTests,
  type BrowserTransferPrepareResult,
} from "../../lib/browser/closeCoordinator";
import { resetLocalHtmlTransferStateForTests } from "../../lib/openFile/localHtmlTransferState";
import { BrowserLeaveConfirmDialog } from "./BrowserLeaveConfirmDialog";

function webTab(id: string, order: number, url = "https://example.test/form"): BrowserTab {
  return {
    id, kind: "web", order, pinned: false, title: `Page ${id}`, committedUrl: url,
    pendingUrl: null, navId: 1, phase: "ready", canGoBack: false, canGoForward: false, zoom: 1,
  };
}

function readyTabs(tabs: BrowserTab[], windowLabel = "main"): void {
  useBrowserStore.setState({
    status: "ready",
    mountId: "browser-mount-1",
    leaseId: "lease-1",
    epoch: 7,
    groupId: "group-main",
    windowLabel,
    revision: 5,
    snapshot: {
      revision: 5,
      group: { id: "group-main", windowLabel, activeTabId: tabs[0]?.id ?? null, tabs },
      pendingRestore: null, downloads: [], offers: [], decisions: [],
    },
    notices: [],
    transfer: null,
  });
}

beforeEach(() => {
  setLocale("en");
  resetBrowserStoreForTests();
  resetBrowserCloseCoordinatorForTests();
  resetLocalHtmlTransferStateForTests();
  harness.applyCalls = [];
  harness.leave = [];
  harness.platformLeaveSupported = true;
  harness.requiresReloadConfirm = false;
  harness.reloadTabIds = [];
  harness.blockedOnce = false;
  useDocumentStore.setState({
    documents: {}, moduleDrafts: {},
    save: vi.fn() as never, discard: vi.fn() as never, release: vi.fn() as never,
  });
});

afterEach(() => {
  cleanup();
  resetBrowserCloseCoordinatorForTests();
  resetBrowserStoreForTests();
  resetLocalHtmlTransferStateForTests();
  document.body.innerHTML = "";
});

describe("BrowserLeaveConfirmDialog", () => {
  it("lists platform leave sources for exit, keeps Cancel focused, and aborts on Escape", async () => {
    readyTabs([webTab("web", 0)]);
    harness.leave = [{ tabId: "web", source: "form.example" }];
    render(<BrowserLeaveConfirmDialog />);
    const run = guardBrowserCloseBeforeExit();
    await waitFor(() => expect(screen.getByTestId("browser-leave-dialog")).toBeInTheDocument());
    expect(screen.getByTestId("browser-leave-dialog")).toHaveTextContent("Some pages may lose form input");
    expect(screen.getByTestId("browser-leave-meta")).toHaveAttribute("data-intent", "exit");
    expect(screen.getByTestId("browser-leave-meta")).not.toHaveAttribute("data-generic");
    expect(screen.getByTestId("browser-leave-source")).toHaveTextContent("form.example");
    expect(screen.getByTestId("browser-leave-cancel")).toHaveTextContent("Cancel");
    expect(screen.getByTestId("browser-leave-confirm")).toHaveTextContent("Close and discard");
    expect(screen.getByTestId("browser-leave-cancel")).toHaveFocus();
    fireEvent.keyDown(screen.getByTestId("browser-leave-cancel"), { key: "Escape" });
    await waitFor(() => expect(screen.queryByTestId("browser-leave-dialog")).toBeNull());
    await expect(run).resolves.toBe(false);
    expect(harness.applyCalls.map((action) => action.type)).toEqual(["close.prepare", "focus", "close.cancel"]);
  });

  it("shows the generic unsupported warning for destructive window close and confirms leave", async () => {
    readyTabs([webTab("web", 0)], "browser-win-1");
    harness.platformLeaveSupported = false;
    render(<BrowserLeaveConfirmDialog />);
    const run = requestBrowserWindowClose();
    await waitFor(() => expect(screen.getByTestId("browser-leave-dialog")).toBeInTheDocument());
    expect(screen.getByTestId("browser-leave-meta")).toHaveAttribute("data-intent", "close");
    expect(screen.getByTestId("browser-leave-meta")).toHaveAttribute("data-generic", "true");
    expect(screen.getByTestId("browser-leave-generic")).toHaveTextContent("cannot detect page leave protection");
    fireEvent.click(screen.getByTestId("browser-leave-confirm"));
    await waitFor(() => expect(screen.queryByTestId("browser-leave-dialog")).toBeNull());
    await expect(run).resolves.toMatchObject({ approved: true });
    const commit = harness.applyCalls.find((action) => action.type === "close.commit");
    expect(commit).toMatchObject({ type: "close.commit", confirmedLeave: [] });
  });

  it("labels reload impact for non-live transfers and aborts with transfer.abort on cancel", async () => {
    readyTabs([webTab("a", 0), webTab("b", 1)]);
    harness.requiresReloadConfirm = true;
    harness.reloadTabIds = ["a", "b"];
    harness.leave = [{ tabId: "a", source: "form.example" }];
    render(<BrowserLeaveConfirmDialog />);
    const result: BrowserTransferPrepareResult = {
      transferId: "xfer-1", operationId: "xfer-1", targetWindow: "browser-x", targetGroupId: "group-x",
      target: "detached", tabIds: ["a", "b"], items: [], dirty: [], requiresReloadConfirm: true,
      reloadTabIds: ["a", "b"], stayTabIds: [], leave: harness.leave, platformLeaveSupported: true, destructive: true,
    };
    const run = confirmBrowserTransfer(result);
    await waitFor(() => expect(screen.getByTestId("browser-leave-dialog")).toBeInTheDocument());
    expect(screen.getByTestId("browser-leave-dialog")).toHaveTextContent("Some pages have to reload");
    expect(screen.getByTestId("browser-leave-meta")).toHaveAttribute("data-intent", "transfer");
    expect(screen.getByTestId("browser-leave-meta")).toHaveAttribute("data-reload-count", "2");
    expect(screen.getByTestId("browser-leave-reload-count")).toHaveTextContent("2");
    expect(screen.getByTestId("browser-leave-cancel")).toHaveTextContent("Keep here");
    expect(screen.getByTestId("browser-leave-confirm")).toHaveTextContent("Move and reload");
    expect(screen.getByTestId("browser-leave-cancel")).toHaveFocus();
    fireEvent.click(screen.getByTestId("browser-leave-cancel"));
    await expect(run).resolves.toMatchObject({ ok: false, reason: "cancelled" });
    expect(harness.applyCalls.some((action) => action.type === "transfer.abort")).toBe(true);
    expect(harness.applyCalls.some((action) => action.type === "transfer.confirm")).toBe(false);
  });
});
