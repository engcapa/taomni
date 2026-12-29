import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setLocale } from "../../../lib/i18n";
import { enqueuePendingLocalHtml, PENDING_LOCAL_HTML_KEY, readPendingLocalHtml } from "../../../lib/openFile/localHtmlRecovery";

const mocks = vi.hoisted(() => ({
  openLocalHtml: vi.fn(),
  selectFilePath: vi.fn(),
}));
vi.mock("../../../lib/openFile/offlineHtml", () => ({ openOfflineHtml: mocks.openLocalHtml }));
vi.mock("../../../lib/ipc/files", () => ({ selectFilePath: mocks.selectFilePath }));
import { LocalHtmlPendingPanel } from "./LocalHtmlPendingPanel";

function enqueue(path: string, extra: Record<string, unknown> = {}) {
  enqueuePendingLocalHtml([{ docKey: path, path, name: path.split("/").pop()!, source: "local", origin: "viewer-tabs", addedAt: 1, ...extra }]);
}

beforeEach(() => {
  vi.clearAllMocks();
  setLocale("en");
  localStorage.clear();
  mocks.openLocalHtml.mockResolvedValue({ kind: "opened", ownerId: "tab-1", previewRef: "preview:tab-1", path: "/docs/a.html", source: "local" });
  mocks.selectFilePath.mockResolvedValue(null);
});
afterEach(cleanup);

describe("LocalHtmlPendingPanel", () => {
  it("keeps an unfinished picker exclusive when the recovery list is collapsed and expanded", async () => {
    enqueue("/docs/report.html");
    let finish!: (path: string) => void;
    mocks.selectFilePath.mockReturnValueOnce(new Promise<string>(resolve => { finish = resolve; }));
    const view = render(<LocalHtmlPendingPanel />);
    fireEvent.click(screen.getByTestId("html-pending-relocate"));
    view.rerender(<LocalHtmlPendingPanel expanded={false} />);
    expect(screen.queryByTestId("html-pending-path")).toBeNull();
    view.rerender(<LocalHtmlPendingPanel />);
    expect(screen.getByTestId("html-pending-open")).toBeDisabled();
    fireEvent.click(screen.getByTestId("html-pending-relocate"));
    expect(mocks.selectFilePath).toHaveBeenCalledTimes(1);
    finish("/docs/relocated.html");
    await waitFor(() => expect(screen.queryByTestId("html-pending-card")).toBeNull());
    expect(mocks.openLocalHtml).toHaveBeenCalledTimes(1);
  });

  it("never spends a delayed relocation after leaving the offline surface", async () => {
    enqueue("/docs/report.html");
    const controller = new AbortController();
    let finish!: (path: string) => void;
    mocks.selectFilePath.mockReturnValueOnce(new Promise<string>(resolve => { finish = resolve; }));
    render(<LocalHtmlPendingPanel beginSelection={() => controller.signal} />);
    fireEvent.click(screen.getByTestId("html-pending-relocate"));
    expect(screen.getByTestId("html-pending-relocate")).toHaveAttribute("aria-busy", "true");
    expect(screen.getByTestId("html-pending-open")).toBeDisabled();
    fireEvent.click(screen.getByTestId("html-pending-relocate"));
    expect(mocks.selectFilePath).toHaveBeenCalledTimes(1);
    controller.abort();
    finish("/other/copy.html");
    await waitFor(() => expect(screen.getByTestId("html-pending-open")).toBeEnabled());
    expect(mocks.openLocalHtml).not.toHaveBeenCalled();
    expect(readPendingLocalHtml()[0].path).toBe("/docs/report.html");
  });

  it("renders nothing without pending references and never opens anything automatically", () => {
    const { container, unmount } = render(<LocalHtmlPendingPanel />);
    expect(container).toBeEmptyDOMElement();
    unmount();
    enqueue("/docs/report.html");
    render(<LocalHtmlPendingPanel />);
    expect(screen.getByTestId("html-pending-list")).toBeInTheDocument();
    expect(screen.getByTestId("html-pending-card")).toHaveAttribute("data-doc-key", "/docs/report.html");
    expect(mocks.openLocalHtml).not.toHaveBeenCalled();
  });

  it("grants and opens only when the card's open button is clicked, then removes the pending reference", async () => {
    enqueue("/docs/report.html", { readOnlyReason: "Read-only copy" });
    const opened = vi.fn();
    render(<LocalHtmlPendingPanel onOpened={opened} />);
    fireEvent.click(screen.getByTestId("html-pending-open"));
    await waitFor(() => expect(mocks.openLocalHtml).toHaveBeenCalledWith(expect.objectContaining({
      documentKey: "/docs/report.html", path: "/docs/report.html", source: "local", readOnlyReason: "Read-only copy",
      requestId: expect.stringMatching(/^pending-[a-f0-9-]{36}$/),
    })));
    await waitFor(() => expect(screen.queryByTestId("html-pending-card")).toBeNull());
    expect(opened).toHaveBeenCalledWith("tab-1");
    expect(readPendingLocalHtml()).toEqual([]);
  });

  it("uses distinct bounded operation IDs for retries even with long Unicode file paths", async () => {
    const path = "D:/workspace/" + "预览文件/".repeat(20) + "report.html";
    enqueue(path);
    mocks.openLocalHtml.mockResolvedValueOnce({ kind: "failed", detail: "Try again" });
    render(<LocalHtmlPendingPanel />);
    fireEvent.click(screen.getByTestId("html-pending-open"));
    await screen.findByTestId("html-pending-error");
    fireEvent.click(screen.getByTestId("html-pending-open"));
    await waitFor(() => expect(screen.queryByTestId("html-pending-card")).toBeNull());
    const calls = mocks.openLocalHtml.mock.calls;
    expect(calls).toHaveLength(2);
    for (const [request] of calls) {
      expect(request.path).toBe(path);
      expect(request.requestId).toMatch(/^pending-[a-f0-9-]{36}$/);
      expect(new TextEncoder().encode(request.requestId).length).toBeLessThanOrEqual(128);
    }
    expect(calls[0][0].requestId).not.toBe(calls[1][0].requestId);
  });

  it("keeps the card and shows a reason when opening fails", async () => {
    enqueue("/docs/missing.html");
    mocks.openLocalHtml.mockResolvedValueOnce({ kind: "failed", code: "NOT_FOUND", detail: "The local file could not be found.", retryable: false });
    render(<LocalHtmlPendingPanel />);
    fireEvent.click(screen.getByTestId("html-pending-open"));
    expect(await screen.findByTestId("html-pending-error")).toHaveTextContent("could not be found");
    expect(screen.getByTestId("html-pending-card")).toBeInTheDocument();
    expect(readPendingLocalHtml()).toHaveLength(1);
  });

  it("removes a card explicitly and supports relocating a missing file", async () => {
    enqueue("/docs/old.html", { readOnlyReason: undefined });
    enqueue("/docs/keep.html");
    render(<LocalHtmlPendingPanel />);
    const removeButtons = screen.getAllByTestId("html-pending-remove");
    fireEvent.click(removeButtons[1]);
    expect(readPendingLocalHtml().map((ref) => ref.path)).toEqual(["/docs/old.html"]);
    expect(screen.getAllByTestId("html-pending-card")).toHaveLength(1);
    mocks.selectFilePath.mockResolvedValueOnce("/moved/new.html");
    fireEvent.click(screen.getByTestId("html-pending-relocate"));
    await waitFor(() => expect(mocks.openLocalHtml).toHaveBeenCalledWith(expect.objectContaining({
      path: "/moved/new.html", documentKey: "/moved/new.html", originalPath: "/docs/old.html", source: "local",
    })));
    await waitFor(() => expect(readPendingLocalHtml()).toEqual([]));
  });

  it("reads pending references from storage written by legacy conversion", () => {
    localStorage.setItem(PENDING_LOCAL_HTML_KEY, JSON.stringify([
      { docKey: "/docs/a.html", path: "/docs/a.html", name: "a.html", source: "local", origin: "explorer-tabs", addedAt: 2 },
    ]));
    render(<LocalHtmlPendingPanel />);
    expect(screen.getByTestId("html-pending-path")).toHaveTextContent("/docs/a.html");
  });
});
