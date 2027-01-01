import { act, cleanup, render, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { flushSync } from "react-dom";
import type { CodeWorkspaceTabProps } from "../../editor/workspace/controller/model";
import { WorkspaceCodeEditor } from "../WorkspaceCodeEditor";
import { useAppStore } from "../../../stores/appStore";
import { useWorkspacePlatformStore } from "../../../stores/workspacePlatformStore";
import { useWorkspaceGitContextStore } from "../../../stores/workspaceGitContextStore";
import type { CodeWorkspaceContext } from "../../../stores/app/types";
import { useCodeWorkspaceStore } from "../../../stores/codeWorkspaceStore";
import { revealWorkspaceFolder } from "../workspaceFolderReveal";

const editor = vi.hoisted(() => ({ props: null as CodeWorkspaceTabProps | null }));
vi.mock("../../editor/CodeWorkspaceTab", () => ({
  CodeWorkspaceTab: (props: CodeWorkspaceTabProps) => { editor.props = props; return <div>Editor</div>; },
}));
const root = { id: "root", name: "project", path: "/project", kind: "folder" as const };
let workspaceId: string;
let tabId: string;
const context = (patch: Partial<CodeWorkspaceContext> = {}): CodeWorkspaceContext => ({
  repoRoot: root.path, roots: [root], looseFiles: [], activePath: null,
  openPaths: [], dirtyPaths: [], activeFile: null, openFiles: [], dirtyFiles: [], ...patch,
});
const current = () => useWorkspacePlatformStore.getState().getWorkspace(workspaceId)!;
function Harness({ sharedFiles = false }: { sharedFiles?: boolean }) {
  const workspace = useWorkspacePlatformStore((state) => state.workspaces.find((item) => item.id === workspaceId)!);
  return <WorkspaceCodeEditor workspace={workspace} tabId={tabId} visible sharedFiles={sharedFiles} />;
}
beforeEach(() => {
  localStorage.clear();
  useWorkspacePlatformStore.getState().reloadFromStorage();
  useAppStore.setState({ codeWorkspaceByTab: {}, recentWorkspaces: [] });
  useWorkspaceGitContextStore.setState({ byWorkspace: {} });
  const workspace = useWorkspacePlatformStore.getState().createWorkspace({ name: "project", codeWorkspace: {
    repoRoot: root.path, roots: [root], looseFiles: [], workspaceInstanceId: "recovery-owner",
    initialFile: { kind: "root", rootId: root.id, path: "notes.txt" },
  } });
  workspaceId = workspace.id;
  tabId = useWorkspacePlatformStore.getState().openCodeWorkspaceTab(workspaceId).id;
});
afterEach(cleanup);

describe("platform editor ownership", () => {
  it("forwards a new active file during the synchronous tab commit", () => {
    render(<Harness sharedFiles />);
    act(() => useWorkspacePlatformStore.getState().openFileInWorkspace(workspaceId, { rootId: root.id, path: "first.txt" }));
    expect(editor.props!.hostIntegration?.activeFile).toMatchObject({ path: "first.txt" });
    act(() => {
      flushSync(() => useWorkspacePlatformStore.getState().openFileInWorkspace(workspaceId, { rootId: root.id, path: "second.txt" }));
      expect(editor.props!.hostIntegration?.activeFile).toMatchObject({ path: "second.txt" });
      expect(editor.props!.hostIntegration?.paneFiles).toEqual([{ kind: "root", rootId: root.id, path: "second.txt" }]);
    });
  });

  it("persists an active-file publication without feeding it back as a new shared-editor definition", () => {
    render(<Harness sharedFiles />);
    act(() => useAppStore.getState().setTabCodeWorkspaceContext(tabId, context({
      activeFile: { kind: "root", rootId: root.id, path: "notes.txt" },
    })));
    const input = editor.props!.workspace;
    const host = editor.props!.hostIntegration;
    const folders = current().rootFolders;
    act(() => useAppStore.getState().setTabCodeWorkspaceContext(tabId, context({
      activeFile: { kind: "root", rootId: root.id, path: "second.json" },
    })));
    expect(current().codeWorkspace?.initialFile).toMatchObject({ path: "second.json" });
    expect(useAppStore.getState().recentWorkspaces[0]?.lastActiveFile).toMatchObject({ path: "second.json" });
    expect(current().rootFolders).toBe(folders);
    expect(editor.props!.workspace).toBe(input);
    expect(editor.props!.hostIntegration).toBe(host);
    window.dispatchEvent(new Event("pagehide"));
    useWorkspacePlatformStore.getState().reloadFromStorage();
    expect(current().codeWorkspace?.initialFile).toMatchObject({ path: "second.json" });
  });

  it("does not republish the active file for diagnostics or dirty-file changes", () => {
    render(<Harness sharedFiles />);
    const file = { kind: "root", rootId: root.id, path: "page.html" } as const;
    const publish = (patch: Partial<CodeWorkspaceContext>) => act(() => {
      useAppStore.getState().setTabCodeWorkspaceContext(tabId, context({
        roots: [{ ...root }], activeFile: { ...file }, ...patch,
      }));
    });
    publish({});
    const props = editor.props;
    const recents = useAppStore.getState().recentWorkspaces;
    expect(recents[0]?.lastActiveFile).toEqual(file);
    publish({ dirtyPaths: [file.path], dirtyFiles: [file] });
    publish({ lsp: { diagnostics: [] }, openFiles: [file], dirtyPaths: [file.path], dirtyFiles: [file] });
    expect(useAppStore.getState().codeWorkspaceByTab[tabId]).toMatchObject({
      lsp: { diagnostics: [] }, openFiles: [file], dirtyFiles: [file],
    });
    expect(editor.props).toBe(props);
    expect(useAppStore.getState().recentWorkspaces).toBe(recents);
    act(() => useAppStore.getState().clearRecentWorkspaces());
    publish({ lsp: null });
    expect(useAppStore.getState().recentWorkspaces).toEqual([]);
    publish({ activeFile: { ...file, path: "report.txt" } });
    expect(useAppStore.getState().recentWorkspaces[0]?.lastActiveFile?.path).toBe("report.txt");
    expect(current().codeWorkspace?.initialFile?.path).toBe("report.txt");
  });

  it("still forwards external file targets and project changes to the shared editor", () => {
    render(<Harness sharedFiles />);
    act(() => useAppStore.getState().setTabCodeWorkspaceContext(tabId, context({
      activeFile: { kind: "root", rootId: root.id, path: "notes.txt" },
    })));
    act(() => useWorkspacePlatformStore.getState().updateCodeWorkspace(workspaceId, {
      ...current().codeWorkspace!, initialFile: { kind: "loose", id: "loose", path: "/other/readme.txt" },
      looseFiles: [{ id: "loose", name: "readme.txt", path: "/other/readme.txt" }],
    }));
    expect(editor.props!.workspace.initialFile).toMatchObject({ path: "/other/readme.txt" });
    expect(editor.props!.workspace.looseFiles).toHaveLength(1);
    act(() => useWorkspacePlatformStore.getState().addRootFolder(workspaceId, { path: "/second" }));
    expect(editor.props!.workspace.roots?.map((item) => item.path)).toEqual(["/project", "/second"]);
    expect(current().codeWorkspace?.looseFiles).toHaveLength(1);
  });

  it.each(["default", "imported"])("reveals the actual %s editor instance after another folder is added", (kind) => {
    if (kind === "default") {
      workspaceId = useWorkspacePlatformStore.getState().createWorkspace({ name: "Default" }).id;
      useWorkspacePlatformStore.getState().addRootFolder(workspaceId, { path: "/first" });
    }
    useWorkspacePlatformStore.getState().setActiveWorkspace(workspaceId);
    useAppStore.setState({ activeSideTab: "workspaces", sidebarCollapsed: true });
    render(<Harness />);
    const instanceId = editor.props!.workspace.workspaceInstanceId!;
    act(() => useCodeWorkspaceStore.getState().patchInstance(instanceId, { languagePanelOpen: false }));
    const added = useWorkspacePlatformStore.getState().addRootFolder(workspaceId, { path: "/second" })!;
    act(() => revealWorkspaceFolder(workspaceId, added.id));
    const live = useCodeWorkspaceStore.getState().byInstanceId[instanceId];
    expect(live.languagePanelOpen).toBe(true);
    expect(live.expandedRootIds).toContain(added.id);
    expect(live.expandedDirKeys).toContain(`${added.id}:`);
    expect(useAppStore.getState().sidebarCollapsed).toBe(false);
    expect(current().activeLeftToolWindow).toBe("project");
  });

  it("retains the requested initial file until the editor publishes it, and then records a closed last file", async () => {
    render(<Harness />);
    act(() => useAppStore.getState().setTabCodeWorkspaceContext(tabId, context()));
    expect(current().codeWorkspace?.initialFile).toMatchObject({ path: "notes.txt" });
    act(() => useAppStore.getState().setTabCodeWorkspaceContext(tabId, context({
      activeFile: { kind: "root", rootId: root.id, path: "notes.txt" },
    })));
    await waitFor(() => expect(useAppStore.getState().recentWorkspaces[0]?.lastActiveFile).toMatchObject({ path: "notes.txt" }));
    act(() => useAppStore.getState().setTabCodeWorkspaceContext(tabId, context()));
    expect(current().codeWorkspace?.initialFile).toBeNull();
    expect(current().codeWorkspace?.workspaceInstanceId).toBe("recovery-owner");
  });

  it("does not overwrite a new sidebar project definition with a previous editor publication", () => {
    render(<Harness />);
    act(() => useAppStore.getState().setTabCodeWorkspaceContext(tabId, context()));
    const added = { id: "second", name: "second", path: "/second", kind: "folder" as const };
    act(() => useWorkspacePlatformStore.getState().addRootFolder(workspaceId, added));
    expect(editor.props?.workspace.roots?.map((item) => item.path)).toEqual(["/project", "/second"]);
    expect(current().rootFolders).toHaveLength(2);
    act(() => useAppStore.getState().setTabCodeWorkspaceContext(tabId, context({ roots: [root, added] })));
    expect(current().codeWorkspace?.roots).toHaveLength(2);
  });

  it("uses discovered nested Git repositories and the active repository, disposing the linked tab when roots disappear", () => {
    const view = render(<Harness />);
    const nested = { id: "git", name: "nested", path: "/project/nested", repoRoot: "/project/nested", rootIds: [root.id] };
    const payload = { workspaceName: "project", roots: [nested], activeRepoRoot: nested.repoRoot };
    act(() => editor.props?.onOpenGitManager?.(payload));
    expect(current().openTabs.some((tab) => tab.kind === "git")).toBe(true);
    expect(useWorkspaceGitContextStore.getState().byWorkspace[workspaceId]).toEqual({ roots: payload.roots, activeRepoRoot: payload.activeRepoRoot });
    act(() => editor.props?.onSyncGitManager?.({ ...payload, roots: [], activeRepoRoot: null }));
    expect(current().openTabs.some((tab) => tab.kind === "git")).toBe(false);
    view.unmount();
    expect(useWorkspaceGitContextStore.getState().byWorkspace[workspaceId]).toBeUndefined();
  });
});
