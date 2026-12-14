import { describe, expect, it } from "vitest";
import { createDefaultWorkspace, type WorkspaceIsolatedTab } from "./workspacePlatformStore";
import { migrateLocalViewerTabs } from "./legacyWorkspaceViewers";
import { workspaceFileTabId } from "../lib/workspaceFileTarget";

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
});
