import { cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useEffect } from "react";
import { useAppStore } from "../../stores/appStore";
import { useDocumentStore } from "../../stores/documentStore";
import { PENDING_LOCAL_HTML_KEY, PENDING_LOCAL_HTML_EVENT, readPendingLocalHtml } from "./localHtmlRecovery";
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

it("keeps the viewer recovery source until the pending list is readable and preserves an imported snapshot", async () => {
  vi.doMock("../../stores/appStore", () => ({ useAppStore }));
  vi.doMock("../../stores/documentStore", () => ({ useDocumentStore }));
  const { useViewerRecovery, VIEWER_TABS_KEY } = await import("./useViewerRecovery");
  const original = JSON.stringify({ tabs: [
    { id: "old", type: "file-viewer", title: "report.html", fileViewer: { path: "/docs/report.html", kind: "html" } },
  ] });
  const earlier = JSON.stringify([{ docKey: "/docs/a.html", path: "/docs/a.html", source: "local", origin: "viewer-tabs" }]);
  localStorage.setItem(VIEWER_TABS_KEY, original);
  localStorage.setItem(PENDING_LOCAL_HTML_KEY, earlier);
  const get = Storage.prototype.getItem;
  const storage = vi.spyOn(Storage.prototype, "getItem").mockImplementation(function (this: Storage, key) {
    if (key === PENDING_LOCAL_HTML_KEY) throw Error("unavailable");
    return get.call(this, key);
  });
  try {
    renderHook(() => useViewerRecovery());
    window.dispatchEvent(new Event("pagehide"));
    expect(localStorage.getItem(VIEWER_TABS_KEY)).toBe(original);
    expect(useAppStore.getState().tabs.some((tab) => tab.id === "old")).toBe(false);
  } finally { storage.mockRestore(); }
  expect(localStorage.getItem(PENDING_LOCAL_HTML_KEY)).toBe(earlier);

  const imported = JSON.stringify({ tabs: [], activeTabId: null, generation: 2 });
  window.addEventListener(PENDING_LOCAL_HTML_EVENT, () => localStorage.setItem(VIEWER_TABS_KEY, imported), { once: true });
  window.dispatchEvent(new Event("pagehide"));
  window.dispatchEvent(new Event("pagehide"));
  expect(readPendingLocalHtml().map((ref) => ref.path)).toEqual(["/docs/a.html", "/docs/report.html"]);
  expect(localStorage.getItem(VIEWER_TABS_KEY)).toBe(imported);
});
