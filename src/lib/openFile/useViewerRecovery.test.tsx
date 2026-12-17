import { cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useEffect } from "react";
import { useAppStore } from "../../stores/appStore";
import { useDocumentStore } from "../../stores/documentStore";
import { readPendingLocalHtml } from "../browser/localHtmlRecovery";
const originalDocument = globalThis.document;
beforeEach(() => {
  localStorage.clear(); useDocumentStore.setState({ documents: {} });
  useAppStore.setState({ tabs: [{ id: "welcome", type: "welcome", title: "Welcome", closable: false }], activeTabId: "welcome", activeSideTab: "home" });
  vi.resetModules();
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

it("restores a foreground viewer after sibling Explorer recovery activated its fallback", async () => {
  // Mock the hook's stores to the same live instances after resetModules.
  vi.doMock("../../stores/appStore", () => ({ useAppStore }));
  vi.doMock("../../stores/documentStore", () => ({ useDocumentStore }));
  const { useViewerRecovery, VIEWER_TABS_KEY } = await import("./useViewerRecovery");
  localStorage.setItem(VIEWER_TABS_KEY, JSON.stringify({ tabs: [{ id: "restored-viewer", type: "file-viewer", title: "note.txt", closable: true, fileViewer: { path: "/note.txt", kind: "text", source: "local" } }], activeTabId: "restored-viewer" }));
  renderHook(() => {
    useEffect(() => useAppStore.setState((state) => ({ tabs: [...state.tabs, { id: "explorer", type: "file-browser", title: "docs", closable: true, fileBrowser: { initialPath: "/docs" } }], activeTabId: "explorer", activeSideTab: "sessions" })), []);
    useViewerRecovery();
  });
  expect(useAppStore.getState().activeTabId).toBe("restored-viewer");
  expect(useAppStore.getState().tabs.some((tab) => tab.id === "explorer")).toBe(true);
  expect(globalThis.document).toBe(originalDocument);
});

it("skips redundant localStorage writes when viewer tabs and workspaces are unchanged", async () => {
  vi.useFakeTimers();
  try {
    const { useWorkspacePlatformStore } = await import("../../stores/workspacePlatformStore");
    vi.doMock("../../stores/appStore", () => ({ useAppStore }));
    vi.doMock("../../stores/documentStore", () => ({ useDocumentStore }));
    vi.doMock("../../stores/workspacePlatformStore", () => ({ useWorkspacePlatformStore }));
    const { useViewerRecovery, VIEWER_TABS_KEY } = await import("./useViewerRecovery");

    const initialPayload = JSON.stringify({ tabs: [], activeTabId: null });
    localStorage.setItem(VIEWER_TABS_KEY, initialPayload);
    const setItemSpy = vi.spyOn(Storage.prototype, "setItem");

    renderHook(() => useViewerRecovery());
    expect(setItemSpy).not.toHaveBeenCalledWith(VIEWER_TABS_KEY, expect.anything());

    // Unrelated workspacePlatformStore state updates (e.g. non-workspaces fields) must not trigger writes.
    useWorkspacePlatformStore.setState({ activeWorkspaceId: "other-ws" });
    vi.advanceTimersByTime(300);
    expect(setItemSpy).not.toHaveBeenCalledWith(VIEWER_TABS_KEY, expect.anything());

    // Switching between non-viewer tabs with identical viewer tab list must not rewrite VIEWER_TABS_KEY.
    useAppStore.setState((state) => ({
      tabs: [...state.tabs, { id: "term-1", type: "terminal", title: "prod", closable: true }],
      activeTabId: "term-1",
    }));
    vi.advanceTimersByTime(300);
    expect(setItemSpy).not.toHaveBeenCalledWith(VIEWER_TABS_KEY, expect.anything());
  } finally {
    vi.restoreAllMocks();
    vi.useRealTimers();
  }
});

it("converts legacy HTML preview tabs into pending references and restores no HTML viewer tab", async () => {
  vi.doMock("../../stores/appStore", () => ({ useAppStore }));
  vi.doMock("../../stores/documentStore", () => ({ useDocumentStore }));
  const { useViewerRecovery, VIEWER_TABS_KEY } = await import("./useViewerRecovery");
  localStorage.setItem(VIEWER_TABS_KEY, JSON.stringify({
    tabs: [
      { id: "html-preview", type: "file-viewer", title: "report.html", closable: true, fileViewer: { path: "/docs/report.html", kind: "html", mode: "taomni", source: "local" } },
      { id: "html-source", type: "file-viewer", title: "draft.html", closable: true, fileViewer: { path: "/docs/draft.html", kind: "html", mode: "source", source: "local" } },
      { id: "note", type: "file-viewer", title: "note.txt", closable: true, fileViewer: { path: "/note.txt", kind: "text", source: "local" } },
    ],
    activeTabId: "html-preview",
  }));
  renderHook(() => useViewerRecovery());
  expect(useAppStore.getState().tabs.some((tab) => tab.id === "html-preview")).toBe(false);
  expect(useAppStore.getState().tabs.some((tab) => tab.id === "html-source")).toBe(true);
  expect(useAppStore.getState().activeTabId).toBe("html-source");
  expect(readPendingLocalHtml()).toEqual([expect.objectContaining({ path: "/docs/report.html", origin: "viewer-tabs" })]);
  await vi.waitFor(() => {
    const stored = JSON.parse(localStorage.getItem(VIEWER_TABS_KEY) ?? "{}");
    expect(stored.tabs.map((tab: { id: string }) => tab.id)).toEqual(["html-source", "note"]);
  });
});
