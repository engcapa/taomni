import { makeLooseFile } from "../../components/editor/workspace/model/files";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { consumeMarkdownJump, useMarkdownJump } from "../markdownLinks";
import { openFile } from "./index";
import { openPlatformCodeWorkspace } from "../openPlatformCodeWorkspace";
import { useAppStore } from "../../stores/appStore";
import { useExplorerStore } from "../../stores/explorerStore";
import { useWorkspacePlatformStore, DEFAULT_WORKSPACE_ID } from "../../stores/workspacePlatformStore";
import { useDocumentStore } from "../../stores/documentStore";
import { explorerCanonicalPath } from "../explorer";
import { sftpOpenPath } from "../sftp";
import { resetFileOpenPreferences, setFileOpenPreferences } from "./preferences";
import { useRecentFilesStore } from "../../stores/app/recentFiles";
import { registerWorkspaceDocumentOpener } from "./editorRouting";
const htmlMock = vi.hoisted(() => ({ openLocalHtml: vi.fn(), openOfflineHtml: vi.fn() }));
vi.mock("../browser/openLocalHtml", () => ({ openLocalHtml: htmlMock.openLocalHtml }));
vi.mock("./offlineHtml", async original => ({
  ...await original<typeof import("./offlineHtml")>(), openOfflineHtml: htmlMock.openOfflineHtml,
}));
vi.mock("../explorer", () => ({ explorerCanonicalPath: vi.fn(async (path: string) => path) }));
vi.mock("../sftp", async (original) => ({ ...await original<typeof import("../sftp")>(), sftpOpenPath: vi.fn(async () => {}) }));
vi.mock("../openPlatformCodeWorkspace", () => ({ openPlatformCodeWorkspace: vi.fn(() => "code") }));
beforeEach(() => {
  localStorage.clear(); vi.clearAllMocks(); resetFileOpenPreferences();
  htmlMock.openOfflineHtml.mockReset();
  useAppStore.setState({ tabs: [], activeTabId: null, activeSideTab: "home", codeWorkspaceByTab: {} });
  useExplorerStore.setState({ tabs: [], activeTabId: null, activeDocumentTabs: {} });
  useWorkspacePlatformStore.getState().reloadFromStorage();
  useDocumentStore.setState({ documents: {}, closeRequest: undefined });
  vi.mocked(explorerCanonicalPath).mockImplementation(async (path) => path);
  useRecentFilesStore.setState({ recentFiles: [], closedStack: [] });
  htmlMock.openOfflineHtml.mockImplementation(async (request: { path: string; source: string; documentKey: string }) => ({
    kind: "opened", ownerId: "doc-html", previewRef: "preview:doc-html", disposition: "opened",
    path: request.path, source: request.source,
  }));
});
afterEach(() => vi.useRealTimers());
describe("global open file routing", () => {
  it("publishes a canonical heading before Explorer deactivates the link source", async () => {
    useAppStore.setState({ activeSideTab: "explorer" });
    vi.mocked(explorerCanonicalPath).mockResolvedValue("/docs/actual.md");
    let current = true;
    const stop = useExplorerStore.subscribe((state) => {
      if (state.activeTabId) current = false;
    });
    try {
      await openFile("/docs/target.md", {
        context: "markdown-link", mode: "taomni", stillCurrent: () => current,
        location: { kind: "heading", fragment: "second" },
      });
      expect(current).toBe(false);
      const jump = useMarkdownJump.getState().pending;
      expect(jump).toMatchObject({ key: "/docs/actual.md", fragment: "second" });
      expect(consumeMarkdownJump(jump!)).toBe(true);
      await openFile("/docs/late.md", {
        context: "markdown-link", mode: "taomni", stillCurrent: () => current,
        location: { kind: "heading", fragment: "first" },
      });
      expect(useMarkdownJump.getState().pending).toBeUndefined();
    } finally {
      stop();
    }
  });

  it("deduplicates racing alias paths and activates the main viewer", async () => {
    vi.mocked(explorerCanonicalPath).mockResolvedValue("/real/document.md");
    const ids = await Promise.all([openFile({ path: "/alias/a.md" }, { context: "global" }), openFile({ path: "/real/document.md" }, { context: "mail" })]);
    expect(ids[0]).toBe(ids[1]); expect(useAppStore.getState().tabs).toHaveLength(1);
    expect(useAppStore.getState().activeSideTab).toBe("sessions");
  });
  it("deduplicates repeated terminal links without overriding later tab navigation", async () => {
    vi.useFakeTimers();
    useAppStore.setState({ tabs: [{ id: "terminal", type: "terminal", title: "Shell", closable: true }], activeTabId: "terminal" });
    const first = await openFile("/docs/a.txt", { context: "terminal-link" });
    useAppStore.getState().setActiveTab("terminal");
    const second = await openFile("/docs/a.txt", { context: "terminal-link" });
    expect(second).toBe(first);
    expect(useExplorerStore.getState().activeDocumentTabs.notepad).toBe(first);
    expect(useAppStore.getState().activeSideTab).toBe("notepad");
    expect(useAppStore.getState().tabs).toHaveLength(1);
    useAppStore.getState().setActiveTab("terminal");
    await vi.runAllTimersAsync();
    expect(useAppStore.getState().activeTabId).toBe("terminal");
  });
  it("keeps workspace scope distinct without creating two document keys", async () => {
    const main = await openFile({ path: "/docs/a.txt" }, { context: "explorer" });
    const workspace = await openFile({ path: "/docs/a.txt" }, { context: "workspace", workspaceId: DEFAULT_WORKSPACE_ID });
    expect(workspace).not.toBe(main);
    const tab = useWorkspacePlatformStore.getState().getWorkspace(DEFAULT_WORKSPACE_ID)!.openTabs[0];
    expect(tab.kind).toBe("viewer"); expect(tab.fileViewer?.path).toBe("/docs/a.txt");
    expect(useAppStore.getState().activeSideTab).toBe("workspaces");
  });
  it("uses persisted extension preference and alternate override", async () => {
    setFileOpenPreferences({ associations: { txt: "system" } });
    await openFile({ path: "/docs/a.txt" }, { context: "explorer" });
    expect(sftpOpenPath).toHaveBeenCalledWith("/docs/a.txt");
    await openFile({ path: "/docs/a.txt" }, { context: "explorer", alternate: true });
    expect(useExplorerStore.getState().tabs[0].fileWorkspace).toBeUndefined();
    expect(useAppStore.getState().activeSideTab).toBe("explorer");
  });
  it("keeps unclaimed binaries external and opens PDF in a document tab", async () => {
    await openFile({ path: "/docs/a.pdf" }, { context: "explorer", mode: "taomni" });
    await openFile({ path: "/docs/a.bin" }, { context: "explorer", mode: "taomni" });
    expect(sftpOpenPath).toHaveBeenCalledTimes(1);
    expect(useExplorerStore.getState().tabs[0]).toMatchObject({ fileViewer: { path: "/docs/a.pdf", kind: "pdf" } });
    expect(useAppStore.getState().activeSideTab).toBe("explorer");
  });
  it("treats remote text/source copies as read-only, never writable IDE documents", async () => {
    await openFile({ path: "/tmp/example.rs", source: "remote-temp" }, { context: "sftp", mode: "workspace" });
    expect(useAppStore.getState().tabs[0].fileViewer).toMatchObject({ kind: "text", source: "remote-temp", readOnlyReason: expect.stringContaining("Read-only") });
  });
  it("activates a root file owner before its editor context is published", async () => {
    const platform = useWorkspacePlatformStore.getState();
    const root = platform.addRootFolder(DEFAULT_WORKSPACE_ID, { path: "/project" })!;
    const tab = platform.openFileInWorkspace(DEFAULT_WORKSPACE_ID, { rootId: root.id, path: "docs/a.txt" });
    await openFile({ path: "/project/docs/a.txt" }, { context: "explorer" });
    expect(platform.getWorkspace(DEFAULT_WORKSPACE_ID)?.activeTabId).toBe(tab.id);
    expect(useAppStore.getState().tabs).toHaveLength(0);
  });
  it("still opens missing paths as a recoverable error pane", async () => {
    vi.mocked(explorerCanonicalPath).mockRejectedValue(new Error("not_found"));
    await openFile({ path: "/missing.txt" }, { context: "explorer" });
    expect(useExplorerStore.getState().tabs[0].fileViewer?.path).toBe("/missing.txt");
  });
  it("routes ordinary text and explicitly requested source to Tao Notepad", async () => {
    useAppStore.setState({ activeSideTab: "explorer" });
    const source = await openFile("/docs/example.rs", { context: "explorer", host: "explorer", mode: "source" });
    const text = await openFile("/docs/notes.txt", { context: "explorer-command" });
    expect(source).not.toBe(text);
    expect(useExplorerStore.getState().tabs.map((tab) => tab.fileWorkspace)).toEqual([undefined, undefined]);
    expect(useExplorerStore.getState().tabs[0].fileViewer).toMatchObject({ path: "/docs/example.rs", kind: "text", mode: "source" });
    expect(useExplorerStore.getState().activeTabId).toBe(text);
    expect(useAppStore.getState()).toMatchObject({ activeSideTab: "explorer", tabs: [] });
    expect(await openFile("/docs/example.rs", { context: "explorer", mode: "notepad" })).toBe(source);
    expect(useExplorerStore.getState().tabs).toHaveLength(2);
  });
  it("keeps independent active tabs for different TaOffice modules", async () => {
    const excel = await openFile("/docs/budget.xlsx", { context: "global", mode: "taoffice" });
    const visio = await openFile("/docs/diagram.drawio", { context: "recent" });
    expect(useExplorerStore.getState().activeDocumentTabs).toEqual({ "taoffice-excel": excel, "taoffice-visio": visio });
    expect(useAppStore.getState().activeSideTab).toBe("taoffice-visio");
    expect(await openFile("/docs/budget.xlsx", { context: "global" })).toBe(excel);
    expect(useAppStore.getState().activeSideTab).toBe("taoffice-excel");
    expect(useExplorerStore.getState().tabs).toHaveLength(2);
  });
  it("keeps the Core image preview when the same file is explicitly opened in TaOffice Image", async () => {
    const path = "/docs/Photo.JPEG";
    useAppStore.setState({ activeSideTab: "explorer" });
    const preview = await openFile(path, { context: "explorer" });
    const editor = await openFile(path, { context: "viewer", mode: "taoffice" });
    const state = useExplorerStore.getState();
    expect(state.tabs).toMatchObject([
      { id: preview, fileViewer: { path, kind: "image" } },
      { id: editor, fileWorkspace: "taoffice-image", fileViewer: { path, kind: "document" } },
    ]);
    expect(state.tabs[0].fileWorkspace).toBeUndefined();
    expect(state.activeDocumentTabs["taoffice-image"]).toBe(editor);
    expect(useAppStore.getState()).toMatchObject({ activeSideTab: "tools", activeTabId: "taoffice-image" });
  });
  it.each(["CSV", "tsv"])("keeps the %s table preview in Explorer and supports explicit Notepad", async (extension) => {
    const path = `/docs/table.${extension}`;
    useAppStore.setState({ activeSideTab: "explorer" });
    const preview = await openFile(path, { context: "explorer" });
    expect(useExplorerStore.getState().activeTabId).toBe(preview);
    expect(useAppStore.getState().activeSideTab).toBe("explorer");

    const notepad = await openFile(path, { context: "explorer", mode: "notepad" });
    expect(notepad).toBe(preview);
    expect(useExplorerStore.getState().activeTabId).toBe(notepad);
    expect(useAppStore.getState().activeSideTab).toBe("explorer");
  });
  it("does not reroute Explorer double-clicks through a saved workspace association", async () => {
    useAppStore.setState({ activeSideTab: "explorer" });
    setFileOpenPreferences({ associations: { rs: "workspace", md: "workspace", html: "workspace" } });
    for (const path of ["/docs/example.rs", "/docs/readme.md", "/docs/page.html", "/docs/image.png"]) {
      await openFile({ path }, { context: "explorer" });
    }
    // Non-HTML Explorer viewers still ignore the workspace association, while
    // an explicit HTML workspace association opens the code editor (source edit).
    expect(useExplorerStore.getState().tabs.map((tab) => tab.fileViewer?.kind)).toEqual(["source", "markdown", "image"]);
    expect(useExplorerStore.getState().tabs).toHaveLength(3);
    expect(openPlatformCodeWorkspace).toHaveBeenCalledTimes(1);
    expect(openPlatformCodeWorkspace).toHaveBeenCalledWith(expect.objectContaining({ looseFiles: [makeLooseFile("/docs/page.html")] }));
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(useAppStore.getState()).toMatchObject({ activeSideTab: "explorer", tabs: [] });
  });
  it("honors only an explicit Code Workspace choice from the Explorer open-with menu", async () => {
    useAppStore.setState({ activeSideTab: "explorer" });
    await openFile({ path: "/project/example.rs" }, { context: "explorer", mode: "workspace" });
    expect(useExplorerStore.getState().tabs).toHaveLength(0);
    const file = makeLooseFile("/project/example.rs");
    expect(openPlatformCodeWorkspace).toHaveBeenCalledWith(expect.objectContaining({
      looseFiles: [file],
      initialFile: { kind: "loose", id: file.id, path: file.path },
    }));
  });
  it("honors global system default for Explorer when no extension association overrides it, while preserving explicit and alternate opens", async () => {
    useAppStore.setState({ activeSideTab: "explorer" });
    setFileOpenPreferences({ defaultHandler: "system", associations: { md: "taomni" } });

    // No association for .txt -> follows global system default (external open once, zero internal tabs).
    await openFile({ path: "/docs/plain.txt" }, { context: "explorer" });
    expect(sftpOpenPath).toHaveBeenCalledTimes(1);
    expect(sftpOpenPath).toHaveBeenLastCalledWith("/docs/plain.txt");
    expect(useExplorerStore.getState().tabs).toHaveLength(0);

    // Explicit extension association for .md -> overrides global system default and opens internally.
    await openFile({ path: "/docs/guide.md" }, { context: "explorer" });
    expect(sftpOpenPath).toHaveBeenCalledTimes(1);
    expect(useExplorerStore.getState().tabs).toHaveLength(1);

    // Inverse modifier (alternate) on .txt -> flips system default to internal taomni preview.
    await openFile({ path: "/docs/plain.txt" }, { context: "explorer", alternate: true });
    expect(sftpOpenPath).toHaveBeenCalledTimes(1);
    expect(useExplorerStore.getState().tabs).toHaveLength(2);

    // Explicit mode="taomni" on .log -> opens internally despite global system default.
    await openFile({ path: "/docs/app.log" }, { context: "explorer", mode: "taomni" });
    expect(sftpOpenPath).toHaveBeenCalledTimes(1);
    expect(useExplorerStore.getState().tabs).toHaveLength(3);
  });
});

describe("HTML document routing", () => {
  it.each(["explorer", "explorer-preview", "explorer-command"])("keeps %s on the original offline owner", async context => {
    vi.mocked(explorerCanonicalPath).mockResolvedValueOnce("/docs/page.html");
    htmlMock.openOfflineHtml.mockResolvedValueOnce({
      kind: "reused", path: "/docs/page.html", source: "local", previewRef: "preview:original", elsewhere: true,
    });
    const reference = await openFile("/alias/page.html", { context, workspaceId: "unused" });
    expect(reference).toBe("preview:original");
    expect(htmlMock.openOfflineHtml).toHaveBeenCalledWith(expect.objectContaining({
      path: "/docs/page.html", documentKey: "/docs/page.html", originalPath: "/alias/page.html",
      source: "local", workspaceId: undefined,
    }));
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(useRecentFilesStore.getState().recentFiles.map(item => item.path)).toEqual(["/docs/page.html"]);
    expect(useExplorerStore.getState().tabs).toHaveLength(0);
  });

  it("routes the explicit Explorer Open with HTML selection directly to Core", async () => {
    setFileOpenPreferences({ associations: { htm: "system" } });
    htmlMock.openOfflineHtml.mockResolvedValueOnce({
      kind: "opened", path: "/docs/new.htm", source: "local", previewRef: "preview:new",
    });
    expect(await openFile("/docs/new.htm", { context: "explorer", mode: "taomni" })).toBe("preview:new");
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(sftpOpenPath).not.toHaveBeenCalled();
  });

  it("never switches providers on a failed or withdrawn Explorer activation", async () => {
    const path = "/docs/conflict.html";
    htmlMock.openOfflineHtml.mockResolvedValueOnce({ kind: "failed", detail: "source changed" });
    await expect(openFile(path, { context: "explorer" })).rejects.toThrow("source changed");
    for (const kind of ["cancelled", "stale"]) {
      htmlMock.openOfflineHtml.mockResolvedValueOnce({ kind });
      await expect(openFile(path, { context: "explorer" })).resolves.toBeUndefined();
    }
    let active = true;
    htmlMock.openOfflineHtml.mockImplementationOnce(async () => {
      active = false;
      return { kind: "opened", path, source: "local", previewRef: "preview:late" };
    });
    await expect(openFile(path, { context: "explorer", stillCurrent: () => active })).resolves.toBeUndefined();
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(sftpOpenPath).not.toHaveBeenCalled();
    expect(useRecentFilesStore.getState().recentFiles).toEqual([]);
  });

  it.each(["explorer", "explorer-command", "explorer-preview"])("opens a fresh %s HTML document in Core once", async context => {
    useAppStore.setState({ activeSideTab: "explorer" });
    const reference = await openFile({ path: "/docs/page.html" }, { context });
    expect(reference).toBe("preview:doc-html");
    expect(htmlMock.openOfflineHtml).toHaveBeenCalledTimes(1);
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(htmlMock.openOfflineHtml).toHaveBeenCalledWith(expect.objectContaining({
      documentKey: "/docs/page.html", path: "/docs/page.html", originalPath: "/docs/page.html",
      source: "local", readOnlyReason: undefined,
    }));
    expect(useExplorerStore.getState().tabs).toHaveLength(0);
    expect(useAppStore.getState().tabs).toHaveLength(0);
    expect(useAppStore.getState().activeSideTab).toBe("explorer");
    expect(useRecentFilesStore.getState().recentFiles.map((entry) => entry.path)).toEqual(["/docs/page.html"]);
  });

  it("routes ordinary, recent, File session, Markdown export and terminal HTML to one Core receipt", async () => {
    const path = "/docs/report.htm";
    for (const [i, context] of ["global", "recent", "file-session", "markdown-export", "terminal-link"].entries()) {
      htmlMock.openOfflineHtml.mockResolvedValueOnce({
        kind: i ? "reused" : "opened", ownerId: "doc", previewRef: "preview:doc", path, source: "local",
      });
      expect(await openFile(path, { context, mode: "taomni" })).toBe("preview:doc");
    }
    expect(htmlMock.openOfflineHtml).toHaveBeenCalledTimes(5);
    expect(htmlMock.openOfflineHtml.mock.calls.every(([r]) =>
      r.source === "local" && r.documentKey === path && r.originalPath === path)).toBe(true);
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(useRecentFilesStore.getState().recentFiles.map(item => item.path)).toEqual([path]);
    expect(useAppStore.getState().tabs).toHaveLength(0);
  });

  it("never reopens a restored page or falls back from a failed exported document", async () => {
    const path = "/out/report.html";
    await expect(openFile(path, { context: "restore" })).resolves.toBeUndefined();
    expect(htmlMock.openOfflineHtml).not.toHaveBeenCalled();
    htmlMock.openOfflineHtml.mockResolvedValueOnce({ kind: "failed", detail: "entry changed" });
    await expect(openFile(path, { context: "markdown-export", mode: "taomni" })).rejects.toThrow("entry changed");
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(useRecentFilesStore.getState().recentFiles).toHaveLength(0);
    expect(sftpOpenPath).not.toHaveBeenCalled();
  });

  it("honors source and explicit system intent on a File session without creating a preview", async () => {
    setFileOpenPreferences({ associations: { html: "notepad", htm: "system" } });
    await openFile("/project/report.html", { context: "file-session" });
    await openFile("/project/report.htm", { context: "file-session" });
    expect(htmlMock.openOfflineHtml).not.toHaveBeenCalled();
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(sftpOpenPath).toHaveBeenCalledExactlyOnceWith("/project/report.htm");
    expect(useAppStore.getState().activeSideTab).toBe("notepad");
  });

  it("keeps source, Notepad and system intents on their original chains", async () => {
    useAppStore.setState({ activeSideTab: "explorer" });
    await openFile({ path: "/docs/source.html" }, { context: "explorer", mode: "source" });
    await openFile({ path: "/docs/notepad.html" }, { context: "explorer", mode: "notepad" });
    await openFile({ path: "/docs/page.html" }, { context: "explorer", mode: "system" });
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(useExplorerStore.getState().tabs.map((tab) => tab.fileViewer)).toMatchObject([
      { path: "/docs/source.html", kind: "text", mode: "source" },
      { path: "/docs/notepad.html", kind: "text", mode: "notepad" },
    ]);
    expect(sftpOpenPath).toHaveBeenCalledWith("/docs/page.html");
  });

  it("honors saved HTML associations: taomni to Core preview, notepad to Notepad, workspace to code, system to OS", async () => {
    useAppStore.setState({ activeSideTab: "explorer" });
    setFileOpenPreferences({ associations: { html: "notepad" } });
    await openFile({ path: "/docs/a.html" }, { context: "explorer" });
    expect(useExplorerStore.getState().tabs[0].fileViewer).toMatchObject({ kind: "text", mode: "notepad" });
    setFileOpenPreferences({ associations: { html: "taomni" } });
    await openFile({ path: "/docs/b.html" }, { context: "explorer" });
    expect(htmlMock.openOfflineHtml).toHaveBeenCalledTimes(1);
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    setFileOpenPreferences({ associations: { html: "workspace" } });
    await openFile({ path: "/docs/c.html" }, { context: "explorer" });
    expect(openPlatformCodeWorkspace).toHaveBeenCalledWith(expect.objectContaining({ looseFiles: [makeLooseFile("/docs/c.html")] }));
    setFileOpenPreferences({ associations: { html: "system" } });
    await openFile({ path: "/docs/d.html" }, { context: "explorer" });
    expect(sftpOpenPath).toHaveBeenCalledWith("/docs/d.html");
    expect(htmlMock.openOfflineHtml).toHaveBeenCalledTimes(1);
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
  });

  it("opens explicit HTML Code Workspace mode in the code editor without touching the browser", async () => {
    await openFile({ path: "/project/page.html" }, { context: "viewer", mode: "workspace" });
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(openPlatformCodeWorkspace).toHaveBeenCalledWith(expect.objectContaining({ looseFiles: [makeLooseFile("/project/page.html")] }));
  });

  it("keeps an unsaved HTML source draft in Notepad instead of discarding it for workspace mode", async () => {
    useAppStore.setState({ activeSideTab: "explorer" });
    useDocumentStore.setState({ documents: { "/docs/draft.html": { dirty: true } as never } });
    const id = await openFile({ path: "/docs/draft.html" }, { context: "viewer", mode: "workspace" });
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(openPlatformCodeWorkspace).not.toHaveBeenCalled();
    expect(useExplorerStore.getState().tabs.find((tab) => tab.id === id)?.fileViewer).toMatchObject({ kind: "text", mode: "source" });
  });

  it("opens registered remote HTML in the offline owner without recent entries and passes the read-only reason", async () => {
    htmlMock.openOfflineHtml.mockResolvedValueOnce({
      kind: "opened", path: "/tmp/attachment.html", source: "remote-temp", ownerId: "one", previewRef: "preview:one",
    });
    const result = await openFile({ path: "/tmp/attachment.html", source: "remote-temp" }, { context: "sftp" });
    expect(result).toBe("preview:one");
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(htmlMock.openOfflineHtml).toHaveBeenCalledWith(expect.objectContaining({
      path: "/tmp/attachment.html", source: "remote-temp", readOnlyReason: expect.stringContaining("Read-only"),
    }));
    expect(useRecentFilesStore.getState().recentFiles).toHaveLength(0);
  });

  it.each(["opened", "reused"])("acknowledges an %s archive preview when activating it deactivates the ZIP", async kind => {
    const path = "/tmp/copy/static.htm";
    let active = true;
    htmlMock.openOfflineHtml.mockImplementationOnce(async (request: { stillCurrent(): boolean }) => {
      expect(request.stillCurrent()).toBe(true);
      // Showing the accepted document hides the archive. Its unclaimed
      // copy cleanup runs unless this transaction returns the reference.
      active = false;
      return { kind, source: "remote-temp", path, previewRef: "preview:zip" };
    });
    const opened = await openFile({ path, source: "remote-temp", readOnlyReason: "Read-only archive entry" }, {
      context: "archive-preview", mode: "taomni", editor: "html", stillCurrent: () => active,
    });
    expect(opened).toBe("preview:zip");
    expect(useRecentFilesStore.getState().recentFiles).toHaveLength(0);
    expect(sftpOpenPath).not.toHaveBeenCalled();
  });

  it("leaves an unclaimed archive copy with the caller when the request is withdrawn before acceptance", async () => {
    const path = "/tmp/copy/static.htm";
    let active = true;
    htmlMock.openOfflineHtml.mockImplementationOnce(async () => {
      active = false;
      return { kind: "stale" };
    });
    expect(await openFile({ path, source: "remote-temp" }, {
      context: "archive-preview", editor: "html", stillCurrent: () => active,
    })).toBeUndefined();
    expect(useRecentFilesStore.getState().recentFiles).toHaveLength(0);
    expect(sftpOpenPath).not.toHaveBeenCalled();
  });

  it("never falls through to the legacy provider when the offline copy is unregistered", async () => {
    htmlMock.openOfflineHtml.mockResolvedValueOnce({ kind: "failed", code: "POLICY_DENIED", detail: "Unregistered" });
    await expect(openFile({ path: "/tmp/late.htm", source: "remote-temp" }, { context: "archive-preview" }))
      .rejects.toThrow("Unregistered");
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(sftpOpenPath).not.toHaveBeenCalled();
    expect(useRecentFilesStore.getState().recentFiles).toEqual([]);
  });

  it.each(["htm", "html"])("uses Core's signed Mail handoff for .%s without recents or legacy routing", async extension => {
    const path = "/tmp/mail." + extension;
    htmlMock.openOfflineHtml.mockResolvedValueOnce({
      kind: "opened", source: "mail-attachment", path, previewRef: "preview:mail",
    });
    await expect(openFile({ path, source: "mail-attachment" }, { context: "mail-attachment" }))
      .resolves.toBe("preview:mail");
    expect(htmlMock.openOfflineHtml).toHaveBeenCalledWith(expect.objectContaining({
      path, source: "mail-attachment", readOnlyReason: expect.stringContaining("Read-only"),
    }));
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(sftpOpenPath).not.toHaveBeenCalled();
    expect(useRecentFilesStore.getState().recentFiles).toEqual([]);
  });

  it.each(["cancelled", "stale"])("a %s Mail review does not report a successful attachment open", async kind => {
    htmlMock.openOfflineHtml.mockResolvedValueOnce({ kind });
    await expect(openFile({ path: "/tmp/mail.htm", source: "mail-attachment" },
      { context: "mail-attachment", mode: "taomni" })).rejects.toThrow();
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(sftpOpenPath).not.toHaveBeenCalled();
    expect(useRecentFilesStore.getState().recentFiles).toEqual([]);
  });

  it.each([
    ["mail-registration", "签名"],
    ["mail-review-expired", "审批已过期"],
    ["attachment-delivery-required", "重新下载"],
    ["mail-approval-pending", "待处理"],
    ["mail-permission-storage", "当前应用配置"],
  ])("explains a native %s in the current language without exposing a path", async (detailId, message) => {
    const { getLocale, setLocale } = await import("../i18n");
    const previous = getLocale();
    setLocale("zh-CN");
    try {
      htmlMock.openOfflineHtml.mockResolvedValueOnce({
        kind: "failed", code: "POLICY_DENIED", detailId, detail: "/private/mail.htm",
      });
      await expect(openFile({ path: "/tmp/mail.htm", source: "mail-attachment" },
        { context: "mail-attachment", mode: "taomni" })).rejects.toThrow(message);
      expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
      expect(sftpOpenPath).not.toHaveBeenCalled();
    } finally {
      setLocale(previous);
    }
  });

  it("a refused Mail preview cannot fall through to a previous browser decision or system handler", async () => {
    const selection = { path: "/tmp/mail.htm", source: "mail-attachment" as const, readOnlyReason: "Read-only copy" };
    htmlMock.openOfflineHtml.mockResolvedValueOnce({ kind: "failed", code: "POLICY_DENIED", detail: "Denied by Core" });
    await expect(openFile(selection, { context: "mail-attachment", mode: "taomni" })).rejects.toThrow("Denied by Core");
    await expect(openFile(selection, { context: "restore" })).resolves.toBeUndefined();
    expect(htmlMock.openOfflineHtml).toHaveBeenCalledTimes(1);
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(sftpOpenPath).not.toHaveBeenCalled();
    expect(useRecentFilesStore.getState().recentFiles).toEqual([]);
  });

  it("does not call the browser service or record recent when the request became stale", async () => {
    const reference = await openFile({ path: "/docs/late.html" }, { context: "explorer", stillCurrent: () => false });
    expect(reference).toBeUndefined();
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(useRecentFilesStore.getState().recentFiles).toHaveLength(0);
  });

  it("surfaces Core failures without a fallback or a recent entry", async () => {
    htmlMock.openOfflineHtml.mockResolvedValueOnce({ kind: "failed", code: "POLICY_DENIED", detail: "Access denied", retryable: false });
    await expect(openFile({ path: "/docs/denied.html" }, { context: "explorer" })).rejects.toThrow("Access denied");
    expect(useRecentFilesStore.getState().recentFiles).toHaveLength(0);
    expect(useExplorerStore.getState().tabs).toHaveLength(0);
  });

  it("returns the stable Core reference for reused documents and records recent", async () => {
    htmlMock.openOfflineHtml.mockResolvedValueOnce({ kind: "reused", ownerId: "doc-html", previewRef: "preview:doc-html", disposition: "opened", path: "/docs/page.html", source: "local" });
    const reference = await openFile("/docs/page.html", { context: "explorer" });
    expect(reference).toBe("preview:doc-html");
    expect(useRecentFilesStore.getState().recentFiles[0].path).toBe("/docs/page.html");
    expect(htmlMock.openOfflineHtml).toHaveBeenCalledTimes(1);
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
  });

  it("uses the same offline owner before the workspace mounts and never spends a restore", async () => {
    const path = "/project/page.htm";
    const opts = { workspaceId: DEFAULT_WORKSPACE_ID, context: "workspace-tree" };
    htmlMock.openOfflineHtml.mockResolvedValueOnce({
      kind: "reused", ownerId: "owner", previewRef: "preview:owner", source: "local", path,
    });
    expect(await openFile(path, { ...opts, context: "restore" })).toBeUndefined();
    expect(htmlMock.openOfflineHtml).not.toHaveBeenCalled();
    expect(await openFile(path, opts)).toBe("preview:owner");
    expect(htmlMock.openOfflineHtml).toHaveBeenCalledWith(expect.objectContaining({
      documentKey: path, path, workspaceId: DEFAULT_WORKSPACE_ID, source: "local", stillCurrent: expect.any(Function),
    }));
    expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
    expect(useRecentFilesStore.getState().recentFiles.map(item => item.path)).toEqual([path]);
  });

  it("does not add an inherited read-only workspace preview or a late selection to recent files", async () => {
    const opener = vi.fn()
      .mockResolvedValueOnce({ kind: "html-preview", docKey: "/project/a.html", ownerId: "a", previewRef: "preview:a" })
      .mockResolvedValueOnce({ kind: "stale" });
    const unregister = registerWorkspaceDocumentOpener(DEFAULT_WORKSPACE_ID, opener);
    try {
      const opts = { workspaceId: DEFAULT_WORKSPACE_ID, context: "workspace-tree" };
      expect(await openFile("/project/a.html", opts)).toBe("preview:a");
      expect(await openFile("/project/b.html", opts)).toBeUndefined();
      expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
      expect(useRecentFilesStore.getState().recentFiles).toHaveLength(0);
    } finally { unregister(); }
  });

  it("returns the Core preview reference and records the canonical workspace file", async () => {
    const unregister = registerWorkspaceDocumentOpener(DEFAULT_WORKSPACE_ID, async () => ({
      kind: "html-preview", docKey: "/project/page.html", ownerId: "tab-w", previewRef: "preview:tab-w",
      disposition: "opened", recentPath: "/project/page.html",
    }));
    try {
      const reference = await openFile({ path: "/project/page.html" }, { context: "workspace-tree", workspaceId: DEFAULT_WORKSPACE_ID });
      expect(reference).toBe("preview:tab-w");
      expect(htmlMock.openLocalHtml).not.toHaveBeenCalled();
      expect(useWorkspacePlatformStore.getState().getWorkspace(DEFAULT_WORKSPACE_ID)?.openTabs).toEqual([]);
      expect(useRecentFilesStore.getState().recentFiles[0].path).toBe("/project/page.html");
    } finally { unregister(); }
  });

  it("propagates a workspace preview failure without recording recent", async () => {
    const unregister = registerWorkspaceDocumentOpener(DEFAULT_WORKSPACE_ID, async () => ({
      kind: "failed", code: "POLICY_DENIED", detail: "Access denied", retryable: false,
    }));
    try {
      await expect(openFile({ path: "/project/secret.html" }, { context: "workspace-tree", workspaceId: DEFAULT_WORKSPACE_ID }))
        .rejects.toThrow("Access denied");
      expect(useRecentFilesStore.getState().recentFiles).toHaveLength(0);
    } finally { unregister(); }
  });
});
