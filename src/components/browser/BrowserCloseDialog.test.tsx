import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { BrowserAction, BrowserApplyResult, BrowserTab } from "../../lib/ipc/browser";
import { documentPathKey } from "../../lib/openFile/pathIdentity";

const harness = vi.hoisted(() => ({
  applyCalls: [] as { action: BrowserAction; baseRevision: number }[],
  windowClose: false,
  cancelReply: null as ((operationId: string) => Promise<BrowserApplyResult>) | null,
}));

vi.mock("../../lib/ipc/browser", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc/browser")>();
  return {
    ...actual,
    browserApply: vi.fn(async (args: { action: BrowserAction; baseRevision: number }) => {
      harness.applyCalls.push({ action: args.action, baseRevision: args.baseRevision });
      if (args.action.type === "close.cancel" && harness.cancelReply) return harness.cancelReply(args.action.operationId);
      return fakeApply(args.action);
    }),
    browserSnapshot: vi.fn(async () => null),
    browserRelease: vi.fn(async () => undefined),
    listenBrowserChanges: vi.fn(async () => () => undefined),
    listenBrowserOpenRequests: vi.fn(async () => () => undefined),
    listenBrowserPreferences: vi.fn(async () => () => undefined),
    listenBrowserCommands: vi.fn(async () => () => undefined),
    listenBrowserExitRequests: vi.fn(async () => () => undefined),
    listenBrowserExitStatus: vi.fn(async () => () => undefined),
    browserExitPrepare: vi.fn(async (docs: import("../../lib/ipc/browser").LocalDocSnapshot[]) => {
      harness.applyCalls.push({ action: { type: "close.prepare", kind: "window", docs }, baseRevision: 5 });
      const result = fakeApply({ type: "close.prepare", kind: "window", docs });
      const value = result.result as Record<string, unknown>;
      return { ...result, result: { ...value, exitBatch: true, exitWindows: [{ window: "main", groupId: "group-main", hasLease: true, status: "pending", tabIds: value.tabIds ?? [], localTabs: [] }] } };
    }),
    browserExitCommit: vi.fn(async (operationId: string, decisions: import("../../lib/ipc/browser").LocalDocDecision[], confirmedLeave: string[]) => {
      harness.applyCalls.push({ action: { type: "close.commit", operationId, decisions, confirmedLeave }, baseRevision: 5 });
      const result = fakeApply({ type: "close.commit", operationId, decisions, confirmedLeave });
      return { ...result, result: { ...(result.result as Record<string, unknown>), exitBatch: true } };
    }),
    browserExitCancel: vi.fn(async (operationId: string) => {
      harness.applyCalls.push({ action: { type: "close.cancel", operationId }, baseRevision: 5 });
      return fakeApply({ type: "close.cancel", operationId });
    }),
  };
});

import { setLocale } from "../../lib/i18n";
import { resetBrowserStoreForTests, useBrowserStore } from "../../stores/browserStore";
import { useDocumentStore } from "../../stores/documentStore";
import {
  requestBrowserClose,
  resetBrowserCloseCoordinatorForTests,
  useBrowserClosePromptStore,
} from "../../lib/browser/closeCoordinator";
import { resetLocalHtmlTransferStateForTests } from "../../lib/openFile/localHtmlTransferState";
import { BrowserCloseDialog } from "./BrowserCloseDialog";

const saveMock = vi.fn<(path: string) => Promise<void>>();
const discardMock = vi.fn<(path: string) => void>();

function localTab(id: string, order: number, path: string): BrowserTab {
  return {
    id, kind: "local", order, pinned: false, title: path.split("/").pop() ?? path, committedUrl: null,
    pendingUrl: null, navId: 1, phase: "ready", canGoBack: false, canGoForward: false, zoom: 1,
    local: {
      path, name: path.split("/").pop() ?? path, allowScripts: true, allowNetwork: false,
      needsOpen: false, documentGeneration: 1, source: "local",
    },
  };
}

function docFor(path: string, overrides: Record<string, unknown> = {}) {
  return {
    key: documentPathKey(path), path, kind: "html", content: "<h1>draft</h1>", savedContent: "<h1>saved</h1>",
    savedHash: "hash", encoding: "UTF-8", savedEncoding: "UTF-8", bom: false, savedBom: false, eol: "LF", savedEol: "LF",
    originalLineEndings: [], dirty: true, mtime: 1, size: 10, readOnly: false, loading: false, saving: false,
    large: false, truncated: false, revision: 3, chunkOffset: 0, nextOffset: 10, eof: true, ...overrides,
  };
}

function seedReady(paths: string[]): void {
  const tabs = paths.map((path, index) => localTab(`tab-${index}`, index, path));
  useBrowserStore.setState({
    status: "ready",
    mountId: "browser-mount-main-1",
    leaseId: "lease-1",
    epoch: 7,
    groupId: "group-main",
    windowLabel: "main",
    revision: 5,
    snapshot: {
      revision: 5,
      group: { id: "group-main", windowLabel: "main", activeTabId: tabs[0]?.id ?? null, tabs },
      pendingRestore: null,
      downloads: [],
      offers: [],
      decisions: [],
    },
    notices: [],
    transfer: null,
  });
  for (const path of paths) {
    const document = docFor(path);
    useDocumentStore.setState((state) => ({ documents: { ...state.documents, [document.key]: document as never } }));
  }
}

function fakeApply(action: BrowserAction) {
  const state = useBrowserStore.getState();
  const snapshot = state.snapshot;
  const revision = snapshot?.revision ?? 5;
  if (action.type === "close.prepare") {
    const tabs = snapshot ? [...snapshot.group.tabs].sort((a, b) => a.order - b.order) : [];
    const tabIds = action.kind === "all" || action.kind === "window"
      ? tabs.map((tab) => tab.id)
      : action.kind === "tab"
        ? [action.tabId ?? ""]
        : action.kind === "others"
          ? tabs.filter((tab) => tab.id !== action.tabId).map((tab) => tab.id)
          : tabs.slice(tabs.findIndex((tab) => tab.id === action.tabId) + 1).map((tab) => tab.id);
    const docs = (action.docs ?? []).map((doc) => ({
      tabId: doc.tabId, path: doc.path, editVersion: doc.editVersion ?? 0,
      dirty: Boolean(doc.dirty), readOnly: Boolean(doc.readOnly), canSave: !doc.readOnly,
    }));
    const items = tabIds.map((id, order) => {
      const tab = snapshot?.group.tabs.find((item) => item.id === id);
      const doc = docs.find((entry) => entry.tabId === id);
      return {
        tabId: id, kind: tab?.kind ?? "local", title: tab?.title ?? id, pinned: tab?.pinned ?? false,
        order, navId: tab?.navId ?? 1, phase: tab?.phase ?? "ready",
        ...(tab?.local ? { local: {
          path: tab.local.path, name: tab.local.name,
          ...(tab.local.readOnlyReason ? { readOnlyReason: tab.local.readOnlyReason } : {}),
          documentGeneration: tab.local.documentGeneration, needsOpen: tab.local.needsOpen,
          source: tab.local.source, allowNetwork: tab.local.allowNetwork, hasPreview: Boolean(tab.local.preview),
        } } : {}),
        ...(doc ? { doc: { path: doc.path, editVersion: doc.editVersion, dirty: doc.dirty, readOnly: doc.readOnly, canSave: doc.canSave } } : {}),
      };
    });
    return {
      accepted: true,
      revision,
      result: {
        operationId: `op-${harness.applyCalls.filter((call) => call.action.type === "close.prepare").length}`,
        kind: action.kind, target: action.kind === "window" ? "window" : "close",
        ownerWindow: snapshot?.group.windowLabel ?? "main", groupId: snapshot?.group.id ?? "group-main",
        revision, tabIds, items, dirty: docs.filter((doc) => doc.dirty),
        leave: [], platformLeaveSupported: true, destructive: true,
      },
    };
  }
  if (action.type === "close.commit") {
    if (state.snapshot?.group.windowLabel === "main" && action.operationId) {
      // The fake close.prepare above is used for both tab and window closes; a
      // window close is recognized by its prepare kind stored on the guard.
    }
    return {
      accepted: true,
      revision,
      result: {
        operationId: action.operationId ?? "op", cancelled: false, blocked: false,
        mode: harness.windowClose ? "confirmed" : "closed",
        closedTabs: harness.windowClose ? [] : ["tab-0", "tab-1"],
        activeTabId: null, merged: false, closing: false,
      },
    };
  }
  if (action.type === "close.cancel") {
    return { accepted: true, revision, result: { operationId: action.operationId, cancelled: true, closedTabs: [] } };
  }
  return { accepted: true, revision, result: undefined };
}

beforeEach(() => {
  harness.cancelReply = null;
  setLocale("en");
  resetBrowserStoreForTests();
  resetBrowserCloseCoordinatorForTests();
  resetLocalHtmlTransferStateForTests();
  harness.applyCalls = [];
  harness.windowClose = false;
  saveMock.mockReset();
  discardMock.mockReset();
  useDocumentStore.setState({
    documents: {},
    moduleDrafts: {},
    save: saveMock as never,
    discard: discardMock as never,
    release: vi.fn() as never,
  });
  saveMock.mockImplementation(async (path: string) => {
    const key = documentPathKey(path);
    useDocumentStore.setState((state) => {
      const document = state.documents[key];
      if (!document) return state;
      return { documents: { ...state.documents, [key]: { ...document, dirty: false, savedContent: document.content, revision: document.revision + 1 } } };
    });
  });
  discardMock.mockImplementation((path: string) => {
    const key = documentPathKey(path);
    useDocumentStore.setState((state) => {
      const document = state.documents[key];
      if (!document) return state;
      return { documents: { ...state.documents, [key]: { ...document, dirty: false, content: document.savedContent, revision: document.revision + 1 } } };
    });
  });
});

afterEach(() => {
  cleanup();
  resetBrowserCloseCoordinatorForTests();
  resetBrowserStoreForTests();
  resetLocalHtmlTransferStateForTests();
  vi.restoreAllMocks();
  document.body.innerHTML = "";
});

describe("BrowserCloseDialog", () => {
  for (const gesture of ["button", "Escape"] as const) {
    it(`keeps a cancelled dirty document visible and safe until its original close is released by Core: ${gesture}`, async () => {
      seedReady(["/docs/report.html"]);
      render(<BrowserCloseDialog />);
      let release!: () => void, cancels = 0;
      harness.cancelReply = (operationId) => new Promise((resolve) => {
        cancels++;
        release = () => resolve({ accepted: true, revision: 5, result: { operationId, cancelled: true, closedTabs: [] } });
      });
      const first = requestBrowserClose("close", { tabId: "tab-0" });
      const cancel = await screen.findByTestId("browser-close-cancel");
      if (gesture === "button") fireEvent.click(cancel);
      else fireEvent.keyDown(cancel, { key: "Escape" });
      await waitFor(() => expect(cancels).toBe(1));
      expect(screen.getByTestId("browser-close-dialog")).toBeVisible();
      expect(cancel).toBeDisabled();
      expect(cancel).toHaveAccessibleName(/Cancelling/);
      expect(screen.getByTestId("browser-close-discard")).toBeDisabled();
      expect(screen.getByTestId("browser-close-save")).toBeDisabled();
      expect(useDocumentStore.getState().documents[documentPathKey("/docs/report.html")].dirty).toBe(true);
      await expect(requestBrowserClose("close", { tabId: "tab-0" })).resolves.toMatchObject({ reason: "busy" });
      expect(harness.applyCalls.some(({ action }) => action.type === "close.commit")).toBe(false);
      await act(async () => { release(); await first; });
      expect(screen.queryByTestId("browser-close-dialog")).toBeNull();
      const later = requestBrowserClose("close", { tabId: "tab-0" });
      const again = await screen.findByTestId("browser-close-cancel");
      expect(again).toBeEnabled();
      expect(again).toHaveFocus();
      harness.cancelReply = null;
      fireEvent.click(again);
      await expect(later).resolves.toMatchObject({ reason: "cancelled", closed: false });
    });
  }

  it.each(["rejected", "missing", "wrong", "closed-tabs"] as const)(
    "does not report a cancellation as confirmed for an invalid original reply: %s", async (kind) => {
      seedReady(["/docs/report.html"]);
      render(<BrowserCloseDialog />);
      harness.cancelReply = async (operationId) => ({
        accepted: kind !== "rejected", revision: 5,
        result: kind === "missing" ? undefined : {
          operationId: kind === "wrong" ? "different" : operationId, cancelled: true,
          closedTabs: kind === "closed-tabs" ? ["tab-0"] : [],
        },
      });
      const run = requestBrowserClose("close", { tabId: "tab-0" });
      fireEvent.click(await screen.findByTestId("browser-close-cancel"));
      await expect(run).resolves.toMatchObject({ reason: "failed", closed: false });
      expect(useBrowserStore.getState().notices.at(-1)?.code).toBe("close-cancel-unconfirmed");
      expect(useDocumentStore.getState().documents[documentPathKey("/docs/report.html")].dirty).toBe(true);
      expect(harness.applyCalls.filter(({ action }) => action.type === "close.cancel")).toHaveLength(1);
      expect(harness.applyCalls.some(({ action }) => action.type === "close.commit")).toBe(false);
    });

  it.each(["before", "during"] as const)("does not cancel or notify a different lease when it changes %s IPC", async (when) => {
    seedReady(["/docs/report.html"]);
    render(<BrowserCloseDialog />);
    let release!: () => void, calls = 0;
    harness.cancelReply = (operationId) => new Promise((resolve) => {
      calls++;
      release = () => resolve({ accepted: true, revision: 5, result: { operationId, cancelled: true, closedTabs: [] } });
    });
    const run = requestBrowserClose("close", { tabId: "tab-0" });
    const cancel = await screen.findByTestId("browser-close-cancel");
    const replace = () => useBrowserStore.setState({ leaseId: "replacement", epoch: 2 });
    if (when === "before") act(replace);
    fireEvent.click(cancel);
    if (when === "during") {
      await waitFor(() => expect(calls).toBe(1));
      act(replace);
      release();
    }
    await expect(run).resolves.toMatchObject({ reason: "failed", closed: false });
    expect(calls).toBe(when === "before" ? 0 : 1);
    expect(useBrowserStore.getState().notices).toHaveLength(0);
    expect(harness.applyCalls.some(({ action }) => action.type === "close.commit")).toBe(false);
    expect(useDocumentStore.getState().documents[documentPathKey("/docs/report.html")].dirty).toBe(true);
  });

  it("shows the dirty local HTML decision with safe initial focus and cancels on Escape", async () => {
    seedReady(["/docs/report.html"]);
    const trigger = document.createElement("button");
    trigger.textContent = "close";
    document.body.appendChild(trigger);
    trigger.focus();
    render(<BrowserCloseDialog />);
    const run = requestBrowserClose("close", { tabId: "tab-0" });
    await waitFor(() => expect(screen.getByTestId("browser-close-dialog")).toBeInTheDocument());
    const dialog = screen.getByTestId("browser-close-dialog");
    expect(dialog).toHaveAttribute("role", "dialog");
    expect(dialog).toHaveTextContent("Save changes before closing?");
    expect(screen.getByTestId("browser-close-path")).toHaveTextContent("/docs/report.html");
    expect(screen.getByTestId("browser-close-progress")).toHaveTextContent("1 / 1");
    expect(screen.getByTestId("browser-close-meta")).toHaveAttribute("data-intent", "close");
    expect(screen.getByTestId("browser-close-save")).toHaveTextContent("Save");
    expect(screen.getByTestId("browser-close-discard")).toHaveTextContent("Discard changes");
    expect(screen.getByTestId("browser-close-cancel")).toHaveTextContent("Cancel");
    expect(screen.getByTestId("browser-close-cancel")).toHaveFocus();
    fireEvent.keyDown(screen.getByTestId("browser-close-cancel"), { key: "Escape" });
    await waitFor(() => expect(screen.queryByTestId("browser-close-dialog")).toBeNull());
    await expect(run).resolves.toMatchObject({ handled: true, closed: false, reason: "cancelled" });
    expect(harness.applyCalls.some((call) => call.action.type === "close.commit")).toBe(false);
    expect(harness.applyCalls.some((call) => call.action.type === "close.cancel")).toBe(true);
    expect(saveMock).not.toHaveBeenCalled();
    expect(useDocumentStore.getState().documents["/docs/report.html"]?.dirty).toBe(true);
    expect(trigger).toHaveFocus();
  });

  it("disables duplicate submission while saving and closes after success", async () => {
    seedReady(["/docs/report.html"]);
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
    render(<BrowserCloseDialog />);
    const run = requestBrowserClose("close", { tabId: "tab-0" });
    await waitFor(() => expect(screen.getByTestId("browser-close-dialog")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("browser-close-save"));
    await waitFor(() => expect(screen.getByTestId("browser-close-save")).toHaveAttribute("data-busy", "true"));
    expect(screen.getByTestId("browser-close-save")).toBeDisabled();
    expect(screen.getByTestId("browser-close-discard")).toBeDisabled();
    expect(screen.getByTestId("browser-close-cancel")).toBeDisabled();
    // Repeated clicks/keys while I/O is pending are ignored.
    fireEvent.click(screen.getByTestId("browser-close-discard"));
    fireEvent.click(screen.getByTestId("browser-close-save"));
    fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
    expect(saveMock).toHaveBeenCalledTimes(1);
    expect(useBrowserClosePromptStore.getState().pending).toBe("save");
    finishSave();
    await waitFor(() => expect(screen.queryByTestId("browser-close-dialog")).toBeNull());
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(saveMock).toHaveBeenCalledTimes(1);
    const commit = harness.applyCalls.find((call) => call.action.type === "close.commit");
    expect(commit?.action).toMatchObject({
      type: "close.commit",
      decisions: [{ tabId: "tab-0", editVersion: 3, decision: "saved" }],
    });
    expect(commit?.baseRevision).toBe(5);
    expect(harness.applyCalls.some((call) => call.action.type === "close.prepare")).toBe(true);
  });

  it("keeps the dialog open with an inline error after a save conflict, then discards", async () => {
    seedReady(["/docs/report.html"]);
    saveMock.mockRejectedValueOnce(new Error("conflict: File changed on disk"));
    render(<BrowserCloseDialog />);
    const run = requestBrowserClose("close", { tabId: "tab-0" });
    await waitFor(() => expect(screen.getByTestId("browser-close-dialog")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("browser-close-save"));
    const error = await screen.findByTestId("browser-close-error");
    expect(error).toHaveAttribute("role", "alert");
    expect(error).toHaveTextContent("The file changed on disk and could not be saved");
    expect(screen.getByTestId("browser-close-dialog")).toBeInTheDocument();
    expect(screen.getByTestId("browser-close-save")).toBeEnabled();
    expect(screen.getByTestId("browser-close-cancel")).toBeEnabled();
    await waitFor(() => expect(screen.getByTestId("browser-close-cancel")).toHaveFocus());
    fireEvent.click(screen.getByTestId("browser-close-discard"));
    await waitFor(() => expect(screen.queryByTestId("browser-close-dialog")).toBeNull());
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(discardMock).toHaveBeenCalledWith("/docs/report.html");
  });

  it("advances through a batch with progress and resets focus to Cancel for each document", async () => {
    seedReady(["/docs/a.html", "/docs/b.html"]);
    render(<BrowserCloseDialog />);
    const run = requestBrowserClose("closeAll");
    await waitFor(() => expect(screen.getByTestId("browser-close-dialog")).toBeInTheDocument());
    expect(screen.getByTestId("browser-close-path")).toHaveTextContent("/docs/a.html");
    expect(screen.getByTestId("browser-close-progress")).toHaveTextContent("1 / 2");
    expect(screen.getByTestId("browser-close-meta")).toHaveAttribute("data-total", "2");
    expect(screen.getByTestId("browser-close-dialog")).toHaveTextContent("2 local HTML files have unsaved changes");
    expect(screen.getByTestId("browser-close-cancel")).toHaveFocus();
    fireEvent.click(screen.getByTestId("browser-close-save"));
    await waitFor(() => expect(screen.getByTestId("browser-close-path")).toHaveTextContent("/docs/b.html"));
    expect(screen.getByTestId("browser-close-progress")).toHaveTextContent("2 / 2");
    expect(screen.getByTestId("browser-close-meta")).toHaveAttribute("data-index", "1");
    expect(screen.getByTestId("browser-close-cancel")).toHaveFocus();
    fireEvent.click(screen.getByTestId("browser-close-discard"));
    await waitFor(() => expect(screen.queryByTestId("browser-close-dialog")).toBeNull());
    await expect(run).resolves.toMatchObject({ closed: true });
    expect(saveMock).toHaveBeenCalledWith("/docs/a.html");
    expect(discardMock).toHaveBeenCalledWith("/docs/b.html");
    const commit = harness.applyCalls.find((call) => call.action.type === "close.commit");
    expect(commit?.action).toMatchObject({
      type: "close.commit",
      decisions: [
        { tabId: "tab-0", editVersion: 3, decision: "saved" },
        { tabId: "tab-1", editVersion: 3, decision: "discarded" },
      ],
    });
  });

  it("labels transfer and exit prompts with their intent", async () => {
    seedReady(["/docs/report.html"]);
    const { prepareBrowserTransfer, guardBrowserCloseBeforeExit } = await import("../../lib/browser/closeCoordinator");
    const view = render(<BrowserCloseDialog />);
    const transfer = prepareBrowserTransfer(["tab-0"], "detached");
    await waitFor(() => expect(screen.getByTestId("browser-close-dialog")).toHaveTextContent("Save changes before moving tabs?"));
    expect(screen.getByTestId("browser-close-meta")).toHaveAttribute("data-intent", "transfer");
    fireEvent.click(screen.getByTestId("browser-close-discard"));
    await expect(transfer).resolves.toMatchObject({ ok: true, reason: "ready" });
    await waitFor(() => expect(screen.queryByTestId("browser-close-dialog")).toBeNull());

    seedReady(["/docs/report.html"]);
    harness.windowClose = true;
    const exit = guardBrowserCloseBeforeExit();
    await waitFor(() => expect(screen.getByTestId("browser-close-dialog")).toHaveTextContent("Save changes before exiting?"));
    expect(screen.getByTestId("browser-close-meta")).toHaveAttribute("data-intent", "exit");
    fireEvent.keyDown(screen.getByTestId("browser-close-cancel"), { key: "Escape" });
    await expect(exit).resolves.toBe(false);
    view.unmount();
  });
});
