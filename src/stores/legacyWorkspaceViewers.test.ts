import { describe, expect, it, vi } from "vitest";
import { createDefaultWorkspace, type WorkspaceIsolatedTab } from "./workspacePlatformStore";
import { migrateLocalViewerTabs } from "./legacyWorkspaceViewers";
import { workspaceFileTabId } from "../lib/workspaceFileTarget";
import { readPendingLocalHtml } from "../lib/openFile/localHtmlRecovery";
import { looseIdForPath } from "../components/editor/workspace/model/paths";

describe("legacy workspace viewers", () => {
  const workspace = createDefaultWorkspace();
  const root = { id: "atlas", name: "Atlas", path: "/atlas", addedAt: 1 };
  const tab: WorkspaceIsolatedTab = {
    id: "viewer", workspaceId: workspace.id, kind: "viewer", title: "package.json", closable: true, createdAt: 1,
    fileViewer: { path: "/atlas/package.json", kind: "text", mode: "notepad", source: "local" },
  };

  it("merges a legacy viewer with the same file tab and retains its active selection", () => {
    const ref = { kind: "root", rootId: root.id, path: "package.json" } as const;
    const id = workspaceFileTabId(workspace.id, ref);
    const old = { ...workspace, rootFolders: [root], activeTabId: tab.id, openTabs: [
      { ...tab, id, kind: "file" as const, editorFile: ref, fileViewer: undefined }, tab,
    ] };
    const upgraded = migrateLocalViewerTabs(old);
    expect(upgraded.openTabs).toHaveLength(1);
    expect(upgraded.openTabs[0]).toMatchObject({ id, editorFile: ref, preferredEditor: "notepad" });
    expect(upgraded.activeTabId).toBe(id);
    expect(old.openTabs).toHaveLength(2);
    expect(migrateLocalViewerTabs(upgraded)).toBe(upgraded);
  });

  it("keeps attachment restrictions and does not invent a root for an external file", () => {
    const attachment = { ...tab, id: "mail", fileViewer: { ...tab.fileViewer!, source: "mail-attachment" as const } };
    const upgraded = migrateLocalViewerTabs({ ...workspace, openTabs: [attachment, tab] });
    expect(upgraded.openTabs[0]).toBe(attachment);
    expect(upgraded.openTabs[1].editorFile).toMatchObject({ kind: "loose", path: "/atlas/package.json" });
  });

  it("repairs only the exact loose Notepad references made from untitled viewers", () => {
    const path = "untitled:draft";
    const ref = { kind: "loose", id: looseIdForPath(path), path } as const;
    const converted: WorkspaceIsolatedTab = {
      ...tab, kind: "file", filePath: path, fileViewer: undefined, editorFile: ref,
      id: workspaceFileTabId(workspace.id, ref), preferredEditor: "notepad",
    };
    const old = { ...workspace, openTabs: [converted], activeTabId: converted.id };
    const repaired = migrateLocalViewerTabs(old);
    expect(repaired.activeTabId).toBe(converted.id);
    expect(repaired.openTabs).toMatchObject([{
      kind: "viewer", id: converted.id, editorFile: undefined,
      fileViewer: { path, mode: "notepad", source: "local", untitled: true },
    }]);
    expect(migrateLocalViewerTabs(repaired)).toEqual(repaired);
    for (const other of [
      { ...converted, id: "other" }, { ...converted, transient: true },
      { ...converted, preferredEditor: undefined }, { ...converted, filePath: "/other" },
      { ...converted, editorFile: { ...ref, id: "provider" } },
    ]) {
      const input = { ...old, openTabs: [other] };
      expect(migrateLocalViewerTabs(input)).toBe(input);
    }
  });

  it("converts legacy HTML preview viewers into pending local references instead of workspace tabs", () => {
    localStorage.clear();
    const htmlPreview: WorkspaceIsolatedTab = {
      ...tab, id: "html-preview", title: "report.html",
      fileViewer: { path: "/atlas/report.html", kind: "html", mode: "taomni", source: "local" },
    };
    const htmlSource: WorkspaceIsolatedTab = {
      ...tab, id: "html-source", title: "draft.html",
      fileViewer: { path: "/atlas/draft.html", kind: "html", mode: "source", source: "local" },
    };
    const htmlTemp: WorkspaceIsolatedTab = {
      ...tab, id: "html-temp", title: "attachment.html",
      fileViewer: { path: "/tmp/attachment.html", kind: "html", mode: "taomni", source: "remote-temp", readOnlyReason: "Read-only" },
    };
    const upgraded = migrateLocalViewerTabs({
      ...workspace, rootFolders: [root], activeTabId: htmlPreview.id, openTabs: [htmlPreview, htmlSource, htmlTemp],
    });
    expect(upgraded.openTabs).toHaveLength(1);
    expect(upgraded.openTabs[0]).toMatchObject({ kind: "file", preferredEditor: "notepad", editorFile: { kind: "root", path: "draft.html" } });
    expect(upgraded.activeTabId).toBe(upgraded.openTabs[0].id);
    expect(readPendingLocalHtml()).toEqual([expect.objectContaining({
      path: "/atlas/report.html", source: "local", origin: "workspace-tabs", docKey: "/atlas/report.html",
    })]);
    // Temporary HTML copies are skipped entirely and never become pending refs.
    expect(readPendingLocalHtml().some((ref) => ref.path === "/tmp/attachment.html")).toBe(false);
  });

  it("keeps the old workspace record when pending references cannot be stored", () => {
    localStorage.clear();
    const htmlPreview: WorkspaceIsolatedTab = {
      ...tab, id: "html-preview", title: "report.html",
      fileViewer: { path: "/atlas/report.html", kind: "html", mode: "taomni", source: "local" },
    };
    const input = { ...workspace, rootFolders: [root], openTabs: [htmlPreview] };
    const spy = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new Error("quota"); });
    try {
      const upgraded = migrateLocalViewerTabs(input);
      expect(upgraded).toBe(input);
      expect(readPendingLocalHtml()).toEqual([]);
    } finally { spy.mockRestore(); }
    expect(migrateLocalViewerTabs(input).openTabs).toEqual([]);
    expect(readPendingLocalHtml()).toHaveLength(1);
  });
});
