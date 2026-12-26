import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { BrowserPanels } from "./BrowserPanels";
import { BrowserDialogs, resetBrowserOfferPromptsForTests } from "./BrowserDialogs";
import { resetBrowserStoreForTests, useBrowserStore } from "../../stores/browserStore";
import { defaultBrowserPreferences, type BrowserAction, type BrowserDownloadTask, type BrowserTab } from "../../lib/ipc/browser";

const mocks = vi.hoisted(() => ({
  apply: vi.fn(),
  selectSaveFilePath: vi.fn(),
  bookmarks: [] as { id: string; title: string; url: string; createdAt: number }[],
  history: [] as { id: string; title: string; url: string; visitedAt: number }[],
  failLibrary: false,
}));

vi.mock("../../lib/ipc/files", () => ({ selectSaveFilePath: mocks.selectSaveFilePath }));

vi.mock("../../lib/ipc/browser", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc/browser")>();
  return {
    ...actual,
    browserApply: mocks.apply,
    browserOpen: vi.fn(),
    browserRelease: vi.fn(),
    browserSnapshot: vi.fn(),
    listenBrowserChanges: vi.fn(async () => () => undefined),
    listenBrowserOpenRequests: vi.fn(async () => () => undefined),
    listenBrowserPreferences: vi.fn(async () => () => undefined),
  };
});

const PREF = defaultBrowserPreferences();
const NOW = Date.now();

function task(overrides: Partial<BrowserDownloadTask> = {}): BrowserDownloadTask {
  return {
    id: "task-1",
    fileName: "guide.zip",
    targetPath: "/tmp/guide.zip",
    displayHost: "docs.example.org",
    state: "downloading",
    receivedBytes: 12_000_000,
    totalBytes: 30_000_000,
    percent: 40,
    bytesPerSecond: 1_500_000,
    etaSeconds: 12,
    verifier: { kind: "etag", value: "v1" },
    canPause: true,
    canResume: false,
    canCancel: true,
    canRetry: false,
    canCleanup: false,
    route: "app",
    routeChanged: false,
    restarted: false,
    createdAt: NOW,
    updatedAt: NOW,
    version: 3,
    ...overrides,
  };
}

function tab(overrides: Partial<BrowserTab> = {}): BrowserTab {
  return {
    id: "tab-1",
    kind: "web",
    order: 0,
    pinned: false,
    title: "Page A",
    committedUrl: "https://example.org/a",
    pendingUrl: null,
    navId: 2,
    phase: "ready",
    canGoBack: false,
    canGoForward: false,
    zoom: 1,
    ...overrides,
  };
}

function setStore(overrides: {
  downloads?: BrowserDownloadTask[];
  offers?: unknown[];
  decisions?: unknown[];
  tabs?: BrowserTab[];
  bookmarkDialog?: unknown;
  clearDialogOpen?: boolean;
} = {}): void {
  resetBrowserStoreForTests();
  useBrowserStore.setState({
    status: "ready",
    leaseId: "lease-1",
    epoch: 1,
    groupId: "group-main",
    windowLabel: "main",
    revision: 5,
    snapshot: {
      revision: 5,
      group: { id: "group-main", windowLabel: "main", activeTabId: "tab-1", tabs: overrides.tabs ?? [tab()] },
      pendingRestore: null,
      downloads: overrides.downloads ?? [],
      offers: (overrides.offers ?? []) as never[],
      decisions: (overrides.decisions ?? []) as never[],
    },
    addressDrafts: {},
    notices: [],
    panel: null,
    bookmarkDialog: (overrides.bookmarkDialog ?? null) as never,
    clearDialogOpen: overrides.clearDialogOpen ?? false,
  });
}

function actionsOf(type: string): BrowserAction[] {
  return mocks.apply.mock.calls
    .map((call) => (call[0] as { action: BrowserAction }).action)
    .filter((action) => action.type === type);
}

function downloadRow(fileName: string): HTMLElement {
  const row = screen
    .getAllByTestId("browser-download-task")
    .find((item) => item.getAttribute("data-file-name") === fileName);
  if (!row) throw new Error(`missing download row for ${fileName}`);
  return row;
}

describe("browser panels and dialogs", () => {
  beforeEach(() => {
    mocks.apply.mockReset();
    mocks.selectSaveFilePath.mockReset();
    mocks.bookmarks = [
      { id: "bm-1", title: "Docs guide", url: "https://docs.example.org/guide", createdAt: 1 },
    ];
    const today = new Date();
    const yesterday = new Date(today);
    yesterday.setDate(today.getDate() - 1);
    yesterday.setHours(12, 0, 0, 0);
    mocks.history = [
      { id: "h-today", title: "Page A", url: "https://example.org/a", visitedAt: today.getTime() },
      { id: "h-yesterday", title: "Yesterday page", url: "https://example.org/y", visitedAt: yesterday.getTime() },
      { id: "h-old", title: "Old page", url: "https://other.example.org/old", visitedAt: NOW - 5 * 24 * 3600_000 },
    ];
    mocks.failLibrary = false;
    mocks.apply.mockImplementation(async (args: { action: BrowserAction }) => {
      const action = args.action;
      if (action.type === "library.read") {
        if (mocks.failLibrary) throw { code: "STORAGE_FAILED", retryable: true };
        return { accepted: true, revision: 5, result: { bookmarks: mocks.bookmarks } };
      }
      if (action.type === "history.read") {
        const query = (action.query ?? "").toLowerCase();
        const site = action.site ?? "";
        const entries = mocks.history.filter((entry) =>
          (!query || entry.title.toLowerCase().includes(query) || entry.url.toLowerCase().includes(query))
          && (!site || new URL(entry.url).hostname === site));
        return { accepted: true, revision: 5, result: { entries, total: entries.length } };
      }
      if (action.type === "preferences.read") return { accepted: true, revision: 5, result: PREF };
      if (action.type === "library.apply") {
        const operation = action.operation;
        if (operation.kind === "remove") {
          const removeId = operation.id;
          mocks.bookmarks = mocks.bookmarks.filter((item) => item.id !== removeId);
        }
        if (operation.kind === "add") {
          mocks.bookmarks = [{ id: `bm-new-${mocks.bookmarks.length}`, title: operation.title, url: operation.url, createdAt: Date.now() }, ...mocks.bookmarks];
        }
      }
      return { accepted: true, revision: 5 };
    });
    setStore();
  });

  afterEach(() => {
    cleanup();
    resetBrowserStoreForTests();
    resetBrowserOfferPromptsForTests();
  });

  it("explains an unmarked file is unpublished and offers a local retry", async () => {
    setStore({ downloads: [task({ id: "mark-failed", fileName: "safe.bin", state: "failed", canRetry: true,
      error: { code: "STORAGE_FAILED", retryable: true, detailId: "download-origin-mark-failed" } })] });
    render(<BrowserPanels panel="downloads" narrow={false} onClose={vi.fn()} />);
    const row = downloadRow("safe.bin");
    expect(within(row).getByRole("alert")).toHaveTextContent("has not been published");
    fireEvent.click(within(row).getByTestId("browser-download-retry"));
    await waitFor(() => expect(actionsOf("download.retry")[0]).toMatchObject({ taskId: "mark-failed" }));
  });

  it("downloads: shows progress/bytes/rate/ETA and drives pause, cancel-with-cleanup, retry, reveal and remove", async () => {
    setStore({
      downloads: [
        task(),
        task({ id: "task-2", fileName: "failed.bin", state: "failed", receivedBytes: 10, totalBytes: 100, percent: 10, canPause: false, canCancel: false, canRetry: true, canCleanup: true, canResume: false, error: { code: "PROXY_FAILED", retryable: true }, targetPath: "/tmp/failed.bin" }),
        task({ id: "task-3", fileName: "done.bin", state: "completed", receivedBytes: 100, totalBytes: 100, percent: 100, canPause: false, canCancel: false, canResume: false, canRetry: false, canCleanup: false, targetPath: "/tmp/done.bin" }),
        task({ id: "task-4", fileName: "unknown.bin", state: "connecting", receivedBytes: 2048, totalBytes: null, percent: null, canPause: false, canCancel: true, canResume: false }),
      ],
    });
    render(<BrowserPanels panel="downloads" narrow={false} onClose={vi.fn()} />);
    expect(screen.getByTestId("browser-panel-downloads")).toBeInTheDocument();
    const rows = screen.getAllByTestId("browser-download-task");
    expect(rows).toHaveLength(4);
    const downloading = rows.find((row) => row.getAttribute("data-task-id") === "task-1")!;
    expect(within(downloading).getByTestId("browser-download-bytes")).toHaveTextContent("MB");
    expect(within(downloading).getByTestId("browser-download-bytes")).toHaveTextContent("of");
    expect(within(downloading).getByTestId("browser-download-percent")).toHaveTextContent("40%");
    expect(within(downloading).getByTestId("browser-download-rate")).toHaveTextContent("MB/s");
    expect(within(downloading).getByTestId("browser-download-eta")).toBeInTheDocument();
    expect(within(downloading).getByTestId("browser-download-progress")).toHaveAttribute("aria-valuenow", "40");
    const unknown = rows.find((row) => row.getAttribute("data-task-id") === "task-4")!;
    expect(within(unknown).getByTestId("browser-download-progress")).toHaveAttribute("data-indeterminate", "true");
    expect(within(unknown).getByTestId("browser-download-progress")).not.toHaveAttribute("aria-valuenow");

    // Pause sends the task action.
    fireEvent.click(within(downloading).getByTestId("browser-download-pause"));
    await waitFor(() => expect(actionsOf("download.pause")[0]).toMatchObject({ taskId: "task-1" }));

    // Cancel opens a confirmation whose default focus is "keep downloading"; delete also cleans partials.
    fireEvent.click(within(downloading).getByTestId("browser-download-cancel"));
    await waitFor(() => expect(screen.getByTestId("browser-download-cancel-dialog")).toBeInTheDocument());
    expect(screen.getByTestId("browser-download-cancel-stay")).toHaveFocus();
    fireEvent.click(screen.getByTestId("browser-download-cancel-delete"));
    await waitFor(() => expect(actionsOf("download.cancel")[0]).toMatchObject({ taskId: "task-1" }));
    await waitFor(() => expect(actionsOf("download.cleanup")[0]).toMatchObject({ taskId: "task-1" }));

    // Failed task: error text, retry and cleanup-entry (cleanup opens its own confirm).
    const failed = rows.find((row) => row.getAttribute("data-task-id") === "task-2")!;
    expect(within(failed).getByTestId("browser-download-error")).toHaveTextContent("Proxy connection failed");
    fireEvent.click(within(failed).getByTestId("browser-download-retry"));
    await waitFor(() => expect(actionsOf("download.retry")[0]).toMatchObject({ taskId: "task-2" }));
    fireEvent.click(within(failed).getByTestId("browser-download-cleanup"));
    await waitFor(() => expect(screen.getByTestId("browser-download-cleanup-dialog")).toBeInTheDocument());
    fireEvent.click(screen.getByTestId("browser-download-cleanup-confirm"));
    await waitFor(() => expect(actionsOf("download.cleanup")[1]).toMatchObject({ taskId: "task-2" }));

    // Completed task: reveal in folder then remove record.
    const done = rows.find((row) => row.getAttribute("data-task-id") === "task-3")!;
    fireEvent.click(within(done).getByTestId("browser-download-reveal"));
    await waitFor(() => expect(actionsOf("download.reveal")[0]).toMatchObject({ taskId: "task-3" }));
    fireEvent.click(within(done).getByTestId("browser-download-remove"));
    await waitFor(() => expect(actionsOf("download.removeRecord")[0]).toMatchObject({ taskId: "task-3" }));
  });

  it("downloads: surfaces restart/route/needsSource hints and the empty state", async () => {
    setStore({ downloads: [task({ id: "task-1", state: "restartRequired", restarted: true, routeChanged: true, canPause: false, canCancel: false, canRetry: true, error: { code: "INTEGRITY_FAILED", retryable: true } })] });
    const view = render(<BrowserPanels panel="downloads" narrow={false} onClose={vi.fn()} />);
    expect(screen.getByTestId("browser-download-restarted")).toBeInTheDocument();
    expect(screen.getByTestId("browser-download-route-changed")).toBeInTheDocument();
    expect(screen.getByTestId("browser-download-restart-required")).toBeInTheDocument();
    view.unmount();
    setStore({ downloads: [] });
    render(<BrowserPanels panel="downloads" narrow={false} onClose={vi.fn()} />);
    expect(screen.getByTestId("browser-downloads-empty")).toBeInTheDocument();
  });

  it("downloads: native response explains the unavailable pause and resume without an extra dialog", () => {
    setStore({ downloads: [
      task({ id: "native", fileName: "native.bin", transport: "engine-managed", canPause: false, canResume: false }),
      task({ id: "public", fileName: "public.bin", transport: "managed-get" }),
    ] });
    render(<BrowserPanels panel="downloads" narrow={false} onClose={vi.fn()} />);
    expect(downloadRow("native.bin")).toHaveAttribute("data-transport", "engine-managed");
    expect(downloadRow("public.bin")).toHaveAttribute("data-transport", "managed-get");
    expect(within(downloadRow("native.bin")).getByText(/Pause and resume are unavailable/)).toBeInTheDocument();
    expect(within(downloadRow("native.bin")).queryByTestId("browser-download-pause")).not.toBeInTheDocument();
    expect(within(downloadRow("public.bin")).queryByText(/Pause and resume are unavailable/)).not.toBeInTheDocument();
    expect(within(downloadRow("public.bin")).getByTestId("browser-download-pause")).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("downloads: explicit whole-file Retry marks only the chosen task row and keeps the hint after completion and panel reopen", async () => {
    const slow = task({
      id: "task-slow",
      fileName: "slow.bin",
      targetPath: "/tmp/slow.bin",
      state: "completed",
      receivedBytes: 8000,
      totalBytes: 8000,
      percent: 100,
      canPause: false,
      canCancel: false,
      canResume: false,
      canRetry: false,
      canCleanup: false,
    });
    const other = task({
      id: "task-other",
      fileName: "other.bin",
      targetPath: "/tmp/other.bin",
      state: "restartRequired",
      restarted: false,
      receivedBytes: 0,
      totalBytes: null,
      percent: null,
      canPause: false,
      canCancel: false,
      canResume: false,
      canRetry: true,
      canCleanup: false,
      error: { code: "SOURCE_CHANGED", retryable: true },
    });
    const changedRestart = task({
      id: "task-changed",
      fileName: "changed.bin",
      targetPath: "/tmp/changed.bin",
      state: "restartRequired",
      restarted: false,
      receivedBytes: 0,
      totalBytes: null,
      percent: null,
      canPause: false,
      canCancel: false,
      canResume: false,
      canRetry: true,
      canCleanup: false,
      error: { code: "SOURCE_CHANGED", retryable: true },
    });
    setStore({ downloads: [changedRestart, other, slow] });
    let view = render(<BrowserPanels panel="downloads" narrow={false} onClose={vi.fn()} />);
    expect(downloadRow("changed.bin")).toHaveAttribute("data-task-id", "task-changed");
    expect(within(downloadRow("changed.bin")).queryByTestId("browser-download-restarted")).not.toBeInTheDocument();
    expect(within(downloadRow("other.bin")).queryByTestId("browser-download-restarted")).not.toBeInTheDocument();

    // Retry is scoped to the clicked task row, not any restartRequired row.
    fireEvent.click(within(downloadRow("changed.bin")).getByTestId("browser-download-retry"));
    await waitFor(() => expect(actionsOf("download.retry")[0]).toMatchObject({ taskId: "task-changed" }));

    // The backend snapshot now carries restarted=true while downloading; a
    // closed and reopened panel (unmount/remount) must show the hint on that row.
    const changedDownloading = task({
      id: "task-changed",
      fileName: "changed.bin",
      targetPath: "/tmp/changed.bin",
      state: "downloading",
      restarted: true,
      receivedBytes: 1024,
      totalBytes: 12000,
      percent: 8.5,
      canPause: true,
      canCancel: true,
      canResume: false,
      canRetry: false,
      canCleanup: false,
    });
    view.unmount();
    setStore({ downloads: [changedDownloading, other, slow] });
    view = render(<BrowserPanels panel="downloads" narrow={false} onClose={vi.fn()} />);
    expect(within(downloadRow("changed.bin")).getByTestId("browser-download-restarted")).toBeInTheDocument();
    expect(within(downloadRow("other.bin")).queryByTestId("browser-download-restarted")).not.toBeInTheDocument();
    expect(within(downloadRow("slow.bin")).queryByTestId("browser-download-restarted")).not.toBeInTheDocument();

    // Completion and another reopen keep the per-task hint and never leak it
    // to the untouched restartRequired row.
    const changedDone = task({
      id: "task-changed",
      fileName: "changed.bin",
      targetPath: "/tmp/changed.bin",
      state: "completed",
      restarted: true,
      receivedBytes: 12000,
      totalBytes: 12000,
      percent: 100,
      canPause: false,
      canCancel: false,
      canResume: false,
      canRetry: false,
      canCleanup: false,
    });
    view.unmount();
    setStore({ downloads: [changedDone, other, slow] });
    view = render(<BrowserPanels panel="downloads" narrow={false} onClose={vi.fn()} />);
    const doneRow = downloadRow("changed.bin");
    expect(doneRow).toHaveAttribute("data-state", "completed");
    expect(within(doneRow).getByTestId("browser-download-restarted")).toBeInTheDocument();
    expect(within(downloadRow("other.bin")).queryByTestId("browser-download-restarted")).not.toBeInTheDocument();
    expect(within(downloadRow("slow.bin")).queryByTestId("browser-download-restarted")).not.toBeInTheDocument();
    view.unmount();
  });

  it("downloads: Range-ignored 200 full restart hint stays on the slow-changed row across panel reopen", () => {
    const slowNormal = task({
      id: "task-slow",
      fileName: "slow.bin",
      targetPath: "/tmp/slow.bin",
      state: "completed",
      restarted: false,
      receivedBytes: 8000,
      totalBytes: 8000,
      percent: 100,
      canPause: false,
      canCancel: false,
      canResume: false,
      canRetry: false,
      canCleanup: false,
    });
    const slowChangedDownloading = task({
      id: "task-slow-changed",
      fileName: "slow-changed.bin",
      targetPath: "/tmp/slow-changed.bin",
      state: "downloading",
      restarted: true,
      receivedBytes: 2048,
      totalBytes: 9000,
      percent: 22.8,
      canPause: true,
      canCancel: true,
      canResume: false,
      canRetry: false,
      canCleanup: false,
    });
    setStore({ downloads: [slowChangedDownloading, slowNormal] });
    let view = render(<BrowserPanels panel="downloads" narrow={false} onClose={vi.fn()} />);
    expect(within(downloadRow("slow-changed.bin")).getByTestId("browser-download-restarted")).toBeInTheDocument();
    expect(within(downloadRow("slow.bin")).queryByTestId("browser-download-restarted")).not.toBeInTheDocument();

    // Closing and reopening the panel while the restarted transfer runs.
    view.unmount();
    view = render(<BrowserPanels panel="downloads" narrow={false} onClose={vi.fn()} />);
    expect(within(downloadRow("slow-changed.bin")).getByTestId("browser-download-restarted")).toBeInTheDocument();
    expect(within(downloadRow("slow.bin")).queryByTestId("browser-download-restarted")).not.toBeInTheDocument();

    // The full 200 restart completes with the new representation; another
    // reopen still renders the hint on the completed row only.
    view.unmount();
    setStore({
      downloads: [
        task({
          id: "task-slow-changed",
          fileName: "slow-changed.bin",
          targetPath: "/tmp/slow-changed.bin",
          state: "completed",
          restarted: true,
          receivedBytes: 9000,
          totalBytes: 9000,
          percent: 100,
          canPause: false,
          canCancel: false,
          canResume: false,
          canRetry: false,
          canCleanup: false,
        }),
        slowNormal,
      ],
    });
    view = render(<BrowserPanels panel="downloads" narrow={false} onClose={vi.fn()} />);
    expect(downloadRow("slow-changed.bin")).toHaveAttribute("data-state", "completed");
    expect(within(downloadRow("slow-changed.bin")).getByTestId("browser-download-restarted")).toBeInTheDocument();
    expect(within(downloadRow("slow.bin")).queryByTestId("browser-download-restarted")).not.toBeInTheDocument();
    view.unmount();
  });

  it("downloads: normal first download, 206 resume and local publish-only retry never show the restart hint", async () => {
    const normalDownloading = task({
      id: "task-normal",
      fileName: "normal.bin",
      targetPath: "/tmp/normal.bin",
      state: "downloading",
      restarted: false,
    });
    const publishFailed = task({
      id: "task-publish",
      fileName: "publish.bin",
      targetPath: "/tmp/publish.bin",
      state: "failed",
      restarted: false,
      receivedBytes: 12000,
      totalBytes: 12000,
      percent: 100,
      canPause: false,
      canCancel: false,
      canResume: false,
      canRetry: true,
      canCleanup: true,
      error: { code: "OVERWRITE_REQUIRED", retryable: true },
    });
    setStore({ downloads: [normalDownloading, publishFailed] });
    let view = render(<BrowserPanels panel="downloads" narrow={false} onClose={vi.fn()} />);
    expect(screen.queryByTestId("browser-download-restarted")).not.toBeInTheDocument();

    fireEvent.click(within(downloadRow("publish.bin")).getByTestId("browser-download-retry"));
    await waitFor(() => expect(actionsOf("download.retry")[0]).toMatchObject({ taskId: "task-publish" }));

    // Local publish-only retry completes from the verified partial (no network
    // restart), so neither row may show the restart hint.
    view.unmount();
    setStore({
      downloads: [
        task({
          ...normalDownloading,
          state: "completed",
          receivedBytes: 8000,
          totalBytes: 8000,
          percent: 100,
          canPause: false,
          canCancel: false,
        }),
        task({
          ...publishFailed,
          state: "completed",
          restarted: false,
          error: undefined,
          canRetry: false,
          canCleanup: false,
        }),
      ],
    });
    view = render(<BrowserPanels panel="downloads" narrow={false} onClose={vi.fn()} />);
    expect(screen.queryByTestId("browser-download-restarted")).not.toBeInTheDocument();
    view.unmount();
  });

  it("bookmarks: opens, edits, removes with undo and handles empty/error states", async () => {
    const onClose = vi.fn();
    render(<BrowserPanels panel="bookmarks" narrow={false} onClose={onClose} />);
    const row = await waitFor(() => screen.getByTestId("browser-bookmark-row"));
    expect(row).toHaveTextContent("Docs guide");
    expect(row).toHaveTextContent("docs.example.org");

    fireEvent.click(within(row).getByTestId("browser-bookmark-edit"));
    expect(useBrowserStore.getState().bookmarkDialog).toMatchObject({ mode: "edit", bookmarkId: "bm-1", title: "Docs guide" });
    fireEvent.click(within(row).getByTestId("browser-bookmark-open"));
    await waitFor(() => expect(actionsOf("create")[0]).toMatchObject({ url: "https://docs.example.org/guide", active: true }));
    expect(onClose).toHaveBeenCalled();

    fireEvent.click(within(row).getByTestId("browser-bookmark-remove"));
    await waitFor(() => expect(actionsOf("library.apply")[0]).toMatchObject({ operation: { kind: "remove", id: "bm-1" } }));
    await waitFor(() => expect(screen.getByTestId("browser-bookmark-removed")).toBeInTheDocument());
    expect(screen.getByTestId("browser-bookmarks-empty")).toBeInTheDocument();
    fireEvent.click(screen.getByTestId("browser-bookmark-undo"));
    await waitFor(() => expect(actionsOf("library.apply")[1]).toMatchObject({ operation: { kind: "add", title: "Docs guide", url: "https://docs.example.org/guide" } }));
  });

  it("bookmarks: reports load failures with retry", async () => {
    mocks.failLibrary = true;
    render(<BrowserPanels panel="bookmarks" narrow={false} onClose={vi.fn()} />);
    await waitFor(() => expect(screen.getByTestId("browser-bookmarks-error")).toBeInTheDocument());
    mocks.failLibrary = false;
    fireEvent.click(screen.getByTestId("browser-bookmarks-retry"));
    await waitFor(() => expect(screen.getByTestId("browser-bookmark-row")).toBeInTheDocument());
  });

  it("history: groups by day, filters by query/site, opens in new/current tab, removes and opens the clear dialog", async () => {
    render(<BrowserPanels panel="history" narrow={false} onClose={vi.fn()} />);
    await waitFor(() => expect(screen.getAllByTestId("browser-history-row").length).toBe(3));
    const groups = screen.getAllByTestId("browser-history-group");
    expect(groups[0]).toHaveAttribute("data-group", "today");
    expect(groups[1]).toHaveAttribute("data-group", "yesterday");
    expect(within(groups[0]).getByTestId("browser-history-open")).toHaveTextContent("Page A");

    fireEvent.click(within(groups[0]).getByTestId("browser-history-open"));
    await waitFor(() => expect(actionsOf("create")[0]).toMatchObject({ url: "https://example.org/a", active: true }));
    fireEvent.click(within(groups[0]).getByTestId("browser-history-open-current"));
    await waitFor(() => expect(actionsOf("navigate")[0]).toMatchObject({ url: "https://example.org/a" }));

    const search = screen.getByTestId("browser-history-search");
    fireEvent.change(search, { target: { value: "old" } });
    await waitFor(() => expect(screen.getAllByTestId("browser-history-row")).toHaveLength(1));
    expect(screen.getByTestId("browser-history-row")).toHaveTextContent("Old page");
    fireEvent.change(search, { target: { value: "" } });
    await waitFor(() => expect(screen.getAllByTestId("browser-history-row")).toHaveLength(3));

    fireEvent.change(screen.getByTestId("browser-history-site"), { target: { value: "other.example.org" } });
    await waitFor(() => expect(screen.getAllByTestId("browser-history-row")).toHaveLength(1));

    fireEvent.click(within(screen.getByTestId("browser-history-row")).getByTestId("browser-history-remove"));
    await waitFor(() => expect(actionsOf("history.remove")[0]).toMatchObject({ id: "h-old" }));
    await waitFor(() => expect(screen.getByTestId("browser-history-empty")).toBeInTheDocument());

    fireEvent.click(screen.getByTestId("browser-history-clear"));
    expect(useBrowserStore.getState().clearDialogOpen).toBe(true);
  });

  it("bookmark editor validates input, saves add/edit and keeps failures in place", async () => {
    setStore({ bookmarkDialog: { mode: "add", url: "https://docs.example.org/guide", title: "" } });
    render(<BrowserDialogs />);
    await waitFor(() => expect(screen.getByTestId("browser-bookmark-dialog")).toBeInTheDocument());
    expect(screen.getByTestId("browser-bookmark-name")).toHaveFocus();
    fireEvent.click(screen.getByTestId("browser-bookmark-save"));
    expect(screen.getByTestId("browser-bookmark-error")).toHaveTextContent("Enter a bookmark name");
    expect(actionsOf("library.apply")).toHaveLength(0);

    fireEvent.change(screen.getByTestId("browser-bookmark-name"), { target: { value: "Guide" } });
    fireEvent.change(screen.getByTestId("browser-bookmark-url"), { target: { value: "javascript:alert(1)" } });
    fireEvent.click(screen.getByTestId("browser-bookmark-save"));
    expect(screen.getByTestId("browser-bookmark-error")).toHaveTextContent("valid http:// or https://");
    expect(actionsOf("library.apply")).toHaveLength(0);

    fireEvent.change(screen.getByTestId("browser-bookmark-url"), { target: { value: "https://docs.example.org/guide" } });
    fireEvent.click(screen.getByTestId("browser-bookmark-save"));
    await waitFor(() => expect(actionsOf("library.apply")[0]).toMatchObject({ operation: { kind: "add", title: "Guide", url: "https://docs.example.org/guide" } }));
    await waitFor(() => expect(useBrowserStore.getState().bookmarkDialog).toBeNull());

    // Edit mode updates the existing bookmark.
    setStore({ bookmarkDialog: { mode: "edit", bookmarkId: "bm-1", url: "https://docs.example.org/guide", title: "Docs guide" } });
    await waitFor(() => expect(screen.getByTestId("browser-bookmark-name")).toHaveValue("Docs guide"));
    fireEvent.change(screen.getByTestId("browser-bookmark-name"), { target: { value: "Docs 2" } });
    fireEvent.click(screen.getByTestId("browser-bookmark-save"));
    await waitFor(() => expect(actionsOf("library.apply")[1]).toMatchObject({ operation: { kind: "update", id: "bm-1", title: "Docs 2" } }));
  });

  it("clear dialog defaults focus to cancel, sends the selected scopes and retries partial failures", async () => {
    setStore({ clearDialogOpen: true });
    mocks.apply.mockImplementationOnce(async (args: { action: BrowserAction }) => {
      if (args.action.type === "history.clear") {
        return { accepted: true, revision: 6, result: { cleared: ["history"], failed: [{ scope: "siteData", error: { code: "STORAGE_FAILED", retryable: true } }] } };
      }
      return { accepted: true, revision: 5 };
    });
    render(<BrowserDialogs />);
    await waitFor(() => expect(screen.getByTestId("browser-clear-dialog")).toBeInTheDocument());
    expect(screen.getByTestId("browser-clear-cancel")).toHaveFocus();
    expect(screen.getByTestId("browser-clear-history")).toBeChecked();
    expect(screen.getByTestId("browser-clear-history")).toBeDisabled();
    fireEvent.click(screen.getByTestId("browser-clear-restore"));
    fireEvent.click(screen.getByTestId("browser-clear-site-data"));
    mocks.apply.mockImplementation(async (args: { action: BrowserAction }) => {
      if (args.action.type === "history.clear") return { accepted: true, revision: 7, result: { cleared: ["history", "restore", "siteData"], failed: [] } };
      return { accepted: true, revision: 5 };
    });
    fireEvent.click(screen.getByTestId("browser-clear-confirm"));
    await waitFor(() => expect(actionsOf("history.clear")[0]).toMatchObject({ type: "history.clear", clearRestore: true, clearSiteData: true, clearDownloadRecords: false }));
    await waitFor(() => expect(screen.getByTestId("browser-clear-failed")).toBeInTheDocument());
    expect(screen.getByTestId("browser-clear-failed")).toHaveTextContent("Website data");
    fireEvent.click(screen.getByTestId("browser-clear-retry"));
    await waitFor(() => expect(actionsOf("history.clear")).toHaveLength(2));
    await waitFor(() => expect(useBrowserStore.getState().clearDialogOpen).toBe(false));
  });

  it("overwrite decision defaults to cancel and answers Core; keep re-prompts the save location", async () => {
    setStore({
      decisions: [{ decisionId: "dec-1", kind: "overwrite", offerId: "offer-1", fileName: "browser-qa.bin", targetPath: "/tmp/browser-qa.bin" }],
      offers: [{ offerId: "offer-1", suggestedName: "browser-qa.bin", size: 4096, kind: "managed-get", createdAt: NOW, expiresAt: NOW + 1000 }],
    });
    render(<BrowserDialogs />);
    await waitFor(() => expect(screen.getByTestId("browser-overwrite-dialog")).toBeInTheDocument());
    expect(screen.getByTestId("browser-overwrite-cancel")).toHaveFocus();
    fireEvent.click(screen.getByTestId("browser-overwrite-keep"));
    await waitFor(() => expect(actionsOf("download.answer")[0]).toMatchObject({ decisionId: "dec-1", choice: "keep" }));
  });

  it("serializes native pickers and refuses a selection from the old lease", async () => {
    const offer = (id: string) => ({offerId:id, suggestedName:id+".bin", size:8, kind:"native-response", createdAt:NOW, expiresAt:NOW+1000});
    setStore({offers:[offer("one"),offer("two")]});
    let finish!: (path: string) => void;
    mocks.selectSaveFilePath.mockImplementationOnce(() => new Promise<string>((r) => {finish=r;}));
    mocks.selectSaveFilePath.mockResolvedValueOnce(null);
    render(<BrowserDialogs />);
    await waitFor(() => expect(mocks.selectSaveFilePath).toHaveBeenCalledTimes(1));
    act(() => {
      const state=useBrowserStore.getState();
      useBrowserStore.setState({leaseId:"new",epoch:2,snapshot:{...state.snapshot!,offers:[offer("two")]}});
    });
    expect(mocks.selectSaveFilePath).toHaveBeenCalledTimes(1);
    await act(async () => { finish("/tmp/old.bin"); });
    await waitFor(() => expect(actionsOf("download.choose")).toHaveLength(1));
    expect(actionsOf("download.choose")[0]).toMatchObject({offerId:"two",path:null});
  });

  it("requires an explicit one-time risk answer and shows the source and MIME type", async () => {
    setStore({offers:[{offerId:"offer",suggestedName:"notes.txt",mime:"application/pdf",sourceOrigin:"https://files.test",size:9,kind:"native-response",createdAt:NOW,expiresAt:NOW+1000}],
      decisions:[{kind:"risk",decisionId:"issued",offerId:"offer",fileName:"notes.txt",targetPath:"/tmp/notes.txt",messageCode:"download-type-mismatch"}]});
    render(<BrowserDialogs />);
    expect(screen.getByTestId("browser-download-risk-dialog")).toHaveTextContent("https://files.test");
    expect(screen.getByTestId("browser-overwrite-cancel")).toHaveFocus();
    expect(mocks.selectSaveFilePath).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("browser-download-risk-allow"));
    await waitFor(() => expect(actionsOf("download.answer")[0]).toMatchObject({decisionId:"issued",choice:"allow-once"}));
  });
  it("distinguishes local publish consent from an incoming offer and never echoes a chosen path in an answer", async () => {
    setStore({decisions:[{kind:"publish-target",decisionId:"local-quote",taskId:"saved-transfer",fileName:"new.html",targetPath:"/chosen/new.html",messageCode:"publish-new-target",warningCode:"download-active-content"}]});
    render(<BrowserDialogs />);
    expect(screen.getByTestId("browser-overwrite-dialog")).toHaveTextContent("/chosen/new.html");
    expect(screen.getByTestId("browser-overwrite-cancel")).toHaveFocus();
    expect(mocks.selectSaveFilePath).not.toHaveBeenCalled();
    fireEvent.click(screen.getByTestId("browser-overwrite-replace"));
    await waitFor(()=>expect(actionsOf("download.answer")[0]).toEqual({type:"download.answer", decisionId:"local-quote",choice:"save-here"}));
  });

  it("keeps a changed network path paused until its specific confirmation is answered", async () => {
    setStore({decisions:[{kind:"route",decisionId:"route-v2",taskId:"saved-transfer",fileName:"report.pdf",routeLabel:"custom proxy.test:8080"}]});
    render(<BrowserDialogs />);
    expect(screen.getByTestId("browser-download-route-dialog")).toHaveTextContent("custom proxy.test:8080");
    expect(screen.getByTestId("browser-download-route-cancel")).toHaveFocus();
    fireEvent.click(screen.getByTestId("browser-download-route-allow"));
    await waitFor(()=>expect(actionsOf("download.answer")[0]).toMatchObject({decisionId:"route-v2",choice:"use-route"}));
  });

  it("offer picker asks for a save path and sends choose; cancelling the dialog cancels the offer", async () => {
    setStore({ offers: [{ offerId: "offer-1", suggestedName: "browser-qa.bin", size: 4096, kind: "managed-get", createdAt: NOW, expiresAt: NOW + 1000 }] });
    mocks.selectSaveFilePath.mockResolvedValueOnce("/tmp/browser-qa.bin");
    render(<BrowserDialogs />);
    await waitFor(() => expect(actionsOf("download.choose")[0]).toMatchObject({ offerId: "offer-1", path: "/tmp/browser-qa.bin" }));
    cleanup();
    resetBrowserOfferPromptsForTests();
    setStore({ offers: [{ offerId: "offer-2", suggestedName: "second.bin", size: 10, kind: "managed-get", createdAt: NOW, expiresAt: NOW + 1000 }] });
    mocks.selectSaveFilePath.mockResolvedValueOnce(null);
    render(<BrowserDialogs />);
    await waitFor(() => expect(actionsOf("download.choose")[1]).toMatchObject({ offerId: "offer-2", path: null }));
  });
});
