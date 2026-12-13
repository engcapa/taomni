import { beforeEach, describe, expect, it } from "vitest";
import { workspaceDocumentSessions } from "../../openFile/documentSessions";
import { documentPathKey } from "../../openFile/pathIdentity";
import { workspaceEditorInstanceId } from "../../workspaceRuntimeIdentity";
import { selectCodeWorkspaceUi, useCodeWorkspaceStore } from "../../../stores/codeWorkspaceStore";
import { useDocumentStore } from "../../../stores/documentStore";
import { useWorkspacePlatformStore } from "../../../stores/workspacePlatformStore";
import { viewerTabHost } from "./viewerTabHost";

describe("viewerTabHost workspace mixed-group adapter (TASK-05)", () => {
  let workspaceId: string;
  let instanceId: string;
  let rootId: string;

  beforeEach(() => {
    localStorage.clear();
    workspaceDocumentSessions.clear();
    useDocumentStore.setState({ documents: {}, closeRequest: undefined });
    useWorkspacePlatformStore.getState().reloadFromStorage();
    const ws = useWorkspacePlatformStore.getState().createWorkspace({ name: "atlas", rootPath: "/atlas" });
    workspaceId = ws.id;
    instanceId = workspaceEditorInstanceId(ws);
    rootId = ws.rootFolders[0]!.id;
    useCodeWorkspaceStore.getState().disposeInstance(instanceId);
    useCodeWorkspaceStore.getState().ensureInstance(instanceId);
  });

  it("lists, activates, rekeys, and closes mixed-group Notepad entries in workspace scope", () => {
    const store = useCodeWorkspaceStore.getState();
    const entryKey = `root:${rootId}:package.json`;
    const docKey = documentPathKey("/atlas/package.json");
    store.upsertWorkspaceEntry(instanceId, {
      entryKey,
      ref: { kind: "root", rootId, path: "package.json" },
      path: "/atlas/package.json",
      docKey,
      title: "package.json",
      subtitle: "package.json",
      editor: "notepad",
    });
    store.updateEditorGroup(instanceId, "primary", (g) => ({
      ...g,
      openOrder: [entryKey],
      activeKey: entryKey,
    }));
    workspaceDocumentSessions.claim({ docKey, path: "/atlas/package.json", editor: "notepad" });

    const ctx = { host: "workspace" as const, workspaceId };
    const listed = viewerTabHost.listOpenDocs(ctx);
    expect(listed).toHaveLength(1);
    expect(listed[0]).toMatchObject({ docKey, path: "/atlas/package.json", title: "package.json", host: "workspace", workspaceId });
    expect(viewerTabHost.getActiveDoc(ctx)?.docKey).toBe(docKey);

    // Save As / Rename rekeys mixed-group entry and DocumentSession together.
    viewerTabHost.rekeyDoc(docKey, "/atlas/package.renamed.json", "package.renamed.json");
    const newDocKey = documentPathKey("/atlas/package.renamed.json");
    const uiAfterRename = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    expect(uiAfterRename.workspaceEntries[entryKey]?.title).toBe("package.renamed.json");
    expect(uiAfterRename.workspaceEntries[entryKey]?.docKey).toBe(newDocKey);
    expect(workspaceDocumentSessions.get(newDocKey)).toBeDefined();

    // Activate & close through viewerTabHost.
    expect(viewerTabHost.activateDoc(newDocKey, ctx)).toBe(true);
    expect(viewerTabHost.closeDoc(newDocKey, ctx)).toBe(true);
    const uiAfterClose = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    expect(uiAfterClose.editorGroups.primary?.openOrder).toHaveLength(0);
    expect(uiAfterClose.workspaceEntries[entryKey]).toBeUndefined();
  });
});
