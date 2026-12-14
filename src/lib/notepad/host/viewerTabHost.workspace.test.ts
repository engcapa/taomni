import { beforeEach, describe, expect, it } from "vitest";
import type { ViewerDocument } from "../../viewer";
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

  it("activates and closes the requesting view's group and keeps the session while another group shows it", () => {
    const store = useCodeWorkspaceStore.getState();
    const entryKey = `root:${rootId}:settings.yaml`;
    const docKey = documentPathKey("/atlas/settings.yaml");
    store.upsertWorkspaceEntry(instanceId, {
      entryKey,
      ref: { kind: "root", rootId, path: "settings.yaml" },
      path: "/atlas/settings.yaml",
      docKey,
      title: "settings.yaml",
      subtitle: "settings.yaml",
      editor: "notepad",
    });
    store.updateEditorGroup(instanceId, "primary", (g) => ({ ...g, openOrder: [entryKey], activeKey: entryKey }));
    store.splitLayoutLeaf(instanceId, "primary", "vertical", entryKey);
    const right = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId).activeEditorGroupId;
    expect(right).not.toBe("primary");
    // A dirty buffer: closing one of two views must not prompt or drop the edits.
    useDocumentStore.setState({
      documents: {
        [docKey]: { key: docKey, path: "/atlas/settings.yaml", dirty: true, content: "a: 2\n" } as unknown as ViewerDocument,
      },
    });

    // Focus is on "primary" while the request comes from the right view.
    store.setActiveEditorGroup(instanceId, "primary");
    const ctx = { host: "workspace" as const, workspaceId, groupId: right, viewId: "view-right" };
    expect(viewerTabHost.activateDoc(docKey, ctx)).toBe(true);
    expect(selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId).activeEditorGroupId).toBe(right);

    expect(viewerTabHost.closeDoc(docKey, ctx)).toBe(true);
    const ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    const groupsWithEntry = Object.values(ui.editorGroups).filter((g) => g.openOrder.includes(entryKey)).map((g) => g.id);
    expect(groupsWithEntry).toEqual(["primary"]);
    expect(ui.workspaceEntries[entryKey]).toBeDefined();
    expect(useDocumentStore.getState().documents[docKey]?.dirty).toBe(true);
    expect(useDocumentStore.getState().closeRequest).toBeUndefined();
  });
});
