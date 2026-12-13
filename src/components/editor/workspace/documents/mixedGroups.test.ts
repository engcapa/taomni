import { beforeEach, describe, expect, it, vi } from "vitest";
import { explorerCanonicalPath } from "../../../../lib/explorer";
import { useFileOpenPreferences } from "../../../../lib/openFile/preferences";
import { workspaceDocumentSessions } from "../../../../lib/openFile/documentSessions";
import { clearWorkspaceOpenSequences } from "../../../../lib/openFile/editorRouting";
import { workspaceEditorInstanceId } from "../../../../lib/workspaceRuntimeIdentity";
import { useAppStore } from "../../../../stores/appStore";
import { selectCodeWorkspaceUi, useCodeWorkspaceStore } from "../../../../stores/codeWorkspaceStore";
import { useDocumentStore } from "../../../../stores/documentStore";
import { useWorkspacePlatformStore } from "../../../../stores/workspacePlatformStore";
import { getAllLeafNodes, validateTreeGroupConsistency } from "../recursiveLayoutTree";
import { createWorkspaceDocumentOpener } from "./workspaceOpenService";

vi.mock("../../../../lib/explorer", () => ({
  explorerCanonicalPath: vi.fn(async (path: string) => path),
}));

vi.mock("../../../../lib/openFile/projectXml", () => ({
  isProjectXml: vi.fn(async () => false),
}));

describe("Code Workspace mixed groups & unified opening (TASK-02..04)", () => {
  let workspaceId: string;
  let instanceId: string;
  let rootId: string;

  beforeEach(() => {
    localStorage.clear();
    vi.clearAllMocks();
    workspaceDocumentSessions.clear();
    useAppStore.setState({ tabs: [], activeTabId: null, activeSideTab: "workspaces", codeWorkspaceByTab: {} });
    useDocumentStore.setState({ documents: {}, closeRequest: undefined });
    useWorkspacePlatformStore.getState().reloadFromStorage();
    const ws = useWorkspacePlatformStore.getState().createWorkspace({ name: "atlas", rootPath: "/atlas" });
    workspaceId = ws.id;
    instanceId = workspaceEditorInstanceId(ws);
    rootId = ws.rootFolders[0]!.id;
    useCodeWorkspaceStore.getState().disposeInstance(instanceId);
    useCodeWorkspaceStore.getState().ensureInstance(instanceId);
    clearWorkspaceOpenSequences(instanceId);
    vi.mocked(explorerCanonicalPath).mockImplementation(async (p) => p);
  });

  it("preserves explicit workspace file associations without making binary files writable", async () => {
    const previous = useFileOpenPreferences.getState().associations;
    useFileOpenPreferences.setState({ associations: { md: "workspace", txt: "workspace", pdf: "workspace" } });
    try {
      const open = createWorkspaceDocumentOpener();
      for (const [path, editor] of [["README.md", "code"], ["Draft2.txt", "code"], ["guide.pdf", "module"]]) {
        await open({ workspaceId, workspaceInstanceId: instanceId, target: { kind: "root", rootId, path }, origin: "tree" });
        const ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
        expect(ui.workspaceEntries[`root:${rootId}:${path}`]?.editor).toBe(editor);
      }
    } finally {
      useFileOpenPreferences.setState({ associations: previous });
    }
  });

  it("opens non-code documents as the first tab without fabricating empty OpenFileState and builds a 4-pane mixed layout", async () => {
    const opener = createWorkspaceDocumentOpener();

    // First tab ever opened in this workspace is package.json (Notepad) — no pre-opened code tab!
    const pkg = await opener({
      workspaceId,
      workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "package.json" },
      origin: "tree",
    });
    expect(pkg.kind).toBe("opened");
    if (pkg.kind !== "opened") return;
    let ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    const pkgKey = `root:${rootId}:package.json`;
    const mainKey = `root:${rootId}:src/main.ts`;
    const readmeKey = `root:${rootId}:README.md`;
    const pdfKey = `root:${rootId}:docs/guide.pdf`;
    expect(Object.keys(ui.openFiles)).toHaveLength(0);
    expect(ui.workspaceEntries[pkgKey]?.editor).toBe("notepad");
    expect(ui.editorGroups[pkg.groupId]?.activeKey).toBe(pkgKey);

    // Split left for main.ts (Code), split down on left for README.md (Markdown), split down on right for guide.pdf (Module).
    const main = await opener({
      workspaceId,
      workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "src/main.ts" },
      origin: "tree",
      groupId: pkg.groupId,
      split: "left",
    });
    expect(main.kind).toBe("opened");
    if (main.kind !== "opened") return;

    const readme = await opener({
      workspaceId,
      workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "README.md" },
      origin: "tree",
      groupId: main.groupId,
      split: "down",
    });
    expect(readme.kind).toBe("opened");
    if (readme.kind !== "opened") return;

    const pdf = await opener({
      workspaceId,
      workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "docs/guide.pdf" },
      origin: "tree",
      groupId: pkg.groupId,
      split: "down",
    });
    expect(pdf.kind).toBe("opened");
    if (pdf.kind !== "opened") return;

    ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    const leaves = getAllLeafNodes(ui.layoutTreeV2);
    expect(leaves).toHaveLength(4);
    expect(validateTreeGroupConsistency(ui.layoutTreeV2, ui.editorGroups).consistent).toBe(true);
    expect(ui.workspaceEntries[mainKey]?.editor).toBe("code");
    expect(ui.workspaceEntries[pkgKey]?.editor).toBe("notepad");
    expect(ui.workspaceEntries[readmeKey]?.editor).toBe("markdown");
    expect(ui.workspaceEntries[pdfKey]?.editor).toBe("module");

    // Re-opening package.json from Go to File / Search / Git reuses its existing view instead of duplicating.
    const reused = await opener({
      workspaceId,
      workspaceInstanceId: instanceId,
      target: { kind: "absolute", path: "/atlas/package.json" },
      origin: "goto",
    });
    expect(reused).toMatchObject({ kind: "reused", groupId: pkg.groupId, viewId: pkg.viewId });
  });

  it("preserves viewId on tab move, assigns distinct viewId on duplicate, reorders cleanly, and keeps mixed entries across replaceFileState", async () => {
    const opener = createWorkspaceDocumentOpener();
    const pkg = await opener({
      workspaceId,
      workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "package.json" },
      origin: "tree",
    });
    if (pkg.kind !== "opened") throw new Error("expected opened");

    const yaml = await opener({
      workspaceId,
      workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "settings.yaml" },
      origin: "tree",
      groupId: pkg.groupId,
    });
    if (yaml.kind !== "opened") throw new Error("expected opened");

    const right = await opener({
      workspaceId,
      workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "README.md" },
      origin: "tree",
      groupId: pkg.groupId,
      split: "right",
    });
    if (right.kind !== "opened") throw new Error("expected opened");

    const store = useCodeWorkspaceStore.getState();
    const pkgKey = `root:${rootId}:package.json`;
    const yamlKey = `root:${rootId}:settings.yaml`;
    // Reorder within primary leaf: move settings.yaml to index 0.
    store.reorderLayoutTab(instanceId, pkg.groupId, yamlKey, 0);
    let ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    expect(ui.editorGroups[pkg.groupId]?.openOrder).toEqual([
      yamlKey,
      pkgKey,
    ]);

    // Move package.json to right group -> viewId is preserved!
    store.moveLayoutTab(instanceId, pkg.groupId, right.groupId, pkgKey);
    ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    expect(ui.workspaceEntries[pkgKey]?.viewIdByGroup?.[right.groupId]).toBe(pkg.viewId);
    expect(ui.workspaceEntries[pkgKey]?.viewIdByGroup?.[pkg.groupId]).toBeUndefined();

    // Duplicate settings.yaml into right group -> source keeps tab, target gets distinct viewId.
    store.duplicateLayoutTab(instanceId, pkg.groupId, right.groupId, yamlKey);
    ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    expect(ui.editorGroups[pkg.groupId]?.openOrder).toContain(yamlKey);
    expect(ui.editorGroups[right.groupId]?.openOrder).toContain(yamlKey);
    expect(ui.workspaceEntries[yamlKey]?.viewIdByGroup?.[right.groupId]).not.toBe(yaml.viewId);
    expect(validateTreeGroupConsistency(ui.layoutTreeV2, ui.editorGroups).consistent).toBe(true);

    // Code buffer replaceFileState must NOT strip non-code workspaceEntries.
    store.replaceFileState(instanceId, { openFiles: {}, lspFiles: {}, keyChanges: {} });
    ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    expect(ui.workspaceEntries[pkgKey]).toBeDefined();
    expect(ui.editorGroups[right.groupId]?.openOrder).toContain(pkgKey);
  });

  it("drops stale async path resolution responses for the same group without overwriting a newer tab", async () => {
    let resolveSlow!: (path: string) => void;
    const slowPromise = new Promise<string>((res) => { resolveSlow = res; });
    vi.mocked(explorerCanonicalPath)
      .mockImplementationOnce(() => slowPromise)
      .mockImplementationOnce(async (p) => p);

    const opener = createWorkspaceDocumentOpener();
    const slowOpen = opener({
      workspaceId,
      workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "slow.json" },
      origin: "tree",
      groupId: "primary",
    });

    const fastOpen = await opener({
      workspaceId,
      workspaceInstanceId: instanceId,
      target: { kind: "root", rootId, path: "fast.yaml" },
      origin: "tree",
      groupId: "primary",
    });
    expect(fastOpen.kind).toBe("opened");

    resolveSlow("/atlas/slow.json");
    const slowResult = await slowOpen;
    expect(slowResult).toEqual({ kind: "stale" });

    const ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    expect(ui.editorGroups.primary?.activeKey).toBe(`root:${rootId}:fast.yaml`);
    expect(ui.editorGroups.primary?.openOrder).toEqual([`root:${rootId}:fast.yaml`]);
  });
});
