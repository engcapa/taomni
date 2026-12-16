import { useCallback, useRef } from "react";
import { type LspWorkspaceEditOperation } from "../../../../lib/editor/lsp";
import { fileOpenWorkspaceId } from "../../../../lib/fileOpenContext";
import { selectCodeWorkspaceUi, useCodeWorkspaceStore, type EditorGroupId } from "../../../../stores/codeWorkspaceStore";
import { absoluteWorkspacePath, basename, fileKey, parentPath } from "../codeWorkspaceModel";
import { createOpenFile } from "../controller/fileActions";
import { extractContextSnippet, type PendingClosedFile } from "../controller/model";
import { isPathContainedInRoot } from "../navigationHistoryModel";
import { useWorkspaceFileActions } from "../useWorkspaceFileActions";
import { useWorkspaceNavigation } from "../useWorkspaceNavigation";
import { type PersistedEditorViewState } from "../workspaceLayoutPersistence";
import { useWorkspaceActionPorts } from "./useWorkspaceActionPorts";
import { useWorkspaceKeyboard } from "./useWorkspaceKeyboard";
import { useWorkspaceLayoutPersistence } from "./useWorkspaceLayoutPersistence";
import { useWorkspaceProjectRuntime } from "./useWorkspaceProjectRuntime";
import { useWorkspaceRecoveryActions } from "./useWorkspaceRecoveryActions";
import { useWorkspaceSession } from "./useWorkspaceSession";
import { useWorkspaceSurfaceState } from "./useWorkspaceSurfaceState";
import { useWorkspaceTreeInteractions } from "./useWorkspaceTreeInteractions";
import { useWorkspaceTreeOpening } from "./useWorkspaceTreeOpening";
import { useWorkspaceDropImport } from "./useWorkspaceDropImport";
import { useWorkspaceZoom } from "./useWorkspaceZoom";
import { useWorkspaceHost } from "../workspaceHostIntegration";
import { useWorkspaceDocumentRouter } from "../documents/useWorkspaceDocumentRouter";
import type { Location } from "../../../../lib/openFile/editorRouting";


export interface UseWorkspaceFileOpeningContext {
  project: ReturnType<typeof useWorkspaceProjectRuntime>;
  session: ReturnType<typeof useWorkspaceSession>;
  visible: boolean;
  surfaceState: ReturnType<typeof useWorkspaceSurfaceState>;
  keyboard: ReturnType<typeof useWorkspaceKeyboard>;
  ports: ReturnType<typeof useWorkspaceActionPorts>;
  workspace: import("../../../../types").CodeWorkspaceTabInfo;
}

export function useWorkspaceFileOpening(context: UseWorkspaceFileOpeningContext) {
  const { project, session, visible, surfaceState, ports, workspace } = context;
  const host = useWorkspaceHost();

  const persistWorkspaceLayoutNowRef = useRef<((targetInstanceId?: string) => void) | null>(null);

  // ED-IMPROVE-007: view snapshots stay in memory and persist with the next
  // debounced layout write. A late report from a replaced view/workspace is
  // dropped instead of resurrecting an old leaf's caret.
  // ED-REPAIR-009: ensure unmount tail captures update viewStatesRef even
  // when the component is in unmount phase, flushing to disk immediately.
  const handleViewStateChange = useCallback((
    groupId: EditorGroupId,
    fileKey: string,
    state: PersistedEditorViewState,
  ) => {
    if (project.semanticQueries.workspaceInstanceIdRef.current !== session.workspaceInstanceId) return;
    const current = session.layoutHydration.viewStatesRef.current;
    const leaf = current[groupId];
    if (leaf?.[fileKey] === state) return;
    session.layoutHydration.viewStatesRef.current = {
      ...current,
      [groupId]: { ...(leaf ?? {}), [fileKey]: state },
    };
    if (session.mountedRef.current) {
      session.layoutHydration.viewStateChanges.notify();
    } else {
      persistWorkspaceLayoutNowRef.current?.(session.workspaceInstanceId);
    }
  }, [session.workspaceInstanceId, session.mountedRef]);
  useWorkspaceZoom({
    treeFocus: session.treeFocus,
    visible,
    preferences: session.preferences,
    appearance: project.appearance,
    rootRef: surfaceState.rootRef,
  });

  // §8.18.5: openFile enforces the tab limit through the closer defined
  // later in the component; the ref bridges the declaration order.
  const closeFileRef = useRef<
    ((key: string, groupId?: EditorGroupId, options?: { discard?: boolean; }) => Promise<void>) | null
  >(null);
  const pendingClosedFilesRef = useRef(new Map<string, PendingClosedFile>());

  const openCodeFile = useCallback(
    createOpenFile({
      flushPendingEditorText: project.buffers.flushPendingEditorText,
      pendingClosedFilesRef,
      workspaceInstanceId: session.workspaceInstanceId,
      updateEditorGroup: project.uiActions.updateEditorGroup,
      tabPolicyRef: session.tabPolicyOwner.tabPolicyRef,
      activateEditorGroup: project.uiActions.activateEditorGroup,
      openFilesRef: session.bufferState.openFilesRef,
      get mruFileKeysRef() { return context.keyboard.mruFileKeysRef; },
      closeFileRef,
      setStatusMessage: session.setStatusMessage,
      syncLspDocument: project.lsp.syncDocument,
      libraryBuffersRef: session.bufferState.libraryBuffersRef,
      setOpenFiles: project.buffers.setOpenFiles,
      lspDescriptorForPath: project.lsp.descriptorForPath,
      rootsRef: project.projectTree.rootsRef,
      looseFilesRef: project.projectTree.looseFilesRef,
      findRoot: project.projectTree.findRoot,
      restoreBookmarksForFileKey: session.preferences.restoreBookmarksForFileKey,
      onActivateFile: host?.onActivateFile,
    }),
    [
      project.uiActions.activateEditorGroup,
      project.projectTree.findRoot,
      project.buffers.flushPendingEditorText,
      project.lsp.descriptorForPath,
      session.preferences.restoreBookmarksForFileKey,
      session.setStatusMessage,
      project.lsp.syncDocument,
      project.uiActions.updateEditorGroup,
      session.workspaceInstanceId,
      host?.onActivateFile,
    ],
  );
  const revealCodeLocation = useCallback((
    key: string,
    location: Extract<Location, { kind: "text" }>,
    focus: boolean,
  ) => {
    surfaceState.revealNonceRef.current += 1;
    surfaceState.setRevealTarget({
      key,
      line: Math.max(0, location.line - 1),
      character: Math.max(0, location.column - 1),
      end: location.endLine !== undefined && location.endColumn !== undefined
        ? { line: Math.max(0, location.endLine - 1), character: Math.max(0, location.endColumn - 1) }
        : undefined,
      nonce: surfaceState.revealNonceRef.current,
      focus,
    });
  }, []);

  const documentRouter = useWorkspaceDocumentRouter(session.workspaceInstanceId, {
    openCodeFile,
    revealCodeLocation,
    getRoots: () => project.projectTree.rootsRef.current,
    getTabPolicy: () => session.tabPolicyOwner.tabPolicyRef.current,
    onActivateFile: host?.onActivateFile,
  });

  // History, drops and the command palette still consume the original
  // OpenFileResult. Keep their focus contract while sharing editor selection.
  const openFile = useCallback<typeof openCodeFile>(async (ref, options = {}) => {
    const instanceId = session.workspaceInstanceId;
    const key = fileKey(ref);
    if (!fileOpenWorkspaceId(instanceId) || session.bufferState.libraryBuffersRef.current[key]) {
      return openCodeFile(ref, options);
    }
    const outcome = await documentRouter.openDocument({
      target: ref,
      origin: options.restoring || options.activate === false ? "restore" : "history",
      preview: options.preview,
      groupId: options.groupId,
      isCurrent: options.isCurrent,
    });
    if (outcome.kind === "failed") {
      session.setStatusMessage(outcome.detail);
      return { canonicalFileKey: key, groupId: options.groupId ?? "primary", error: outcome.detail };
    }
    // HTML preview was handed to a browser local tab: report a success sentinel
    // so tree/recovery callers do not treat it as a failed open or focus a
    // nonexistent editor buffer.
    if (outcome.kind === "browser") {
      return { canonicalFileKey: key, groupId: options.groupId ?? "primary", error: null };
    }
    if (outcome.kind !== "opened" && outcome.kind !== "reused") return null;
    const ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
    const canonicalFileKey = Object.values(ui.workspaceEntries).find((entry) => entry.docKey === outcome.docKey)?.entryKey ?? key;
    const activated = ui.activeEditorGroupId === outcome.groupId && ui.editorGroups[outcome.groupId]?.activeKey === canonicalFileKey;
    return {
      canonicalFileKey,
      groupId: outcome.groupId,
      error: null,
      ...(activated ? {} : { activated: false as const }),
    };
  }, [documentRouter.openDocument, openCodeFile, session.bufferState.libraryBuffersRef, session.setStatusMessage, session.workspaceInstanceId]);

  // Only platform workspaces own mixed groups. Detached CodeWorkspaceTab
  // instances and library sources keep their existing buffer host.
  const platformOpenDocument = fileOpenWorkspaceId(session.workspaceInstanceId)
    ? documentRouter.openDocument : undefined;
  const treeOpening = useWorkspaceTreeOpening({
    treeFocus: session.treeFocus,
    workspaceInstanceId: session.workspaceInstanceId,
    rootsRef: project.projectTree.rootsRef,
    editorCommands: session.editorCommands,
    buffers: project.buffers,
    splitLayoutLeaf: session.storeActions.splitLayoutLeaf,
    openFile,
    openDocument: platformOpenDocument,
  });
  const recoveryActions = useWorkspaceRecoveryActions({
    recoveryState: project.recoveryState,
    workspaceInstanceId: session.workspaceInstanceId,
    setStatusMessage: session.setStatusMessage,
    openFile,
    openFilesRef: session.bufferState.openFilesRef,
    setOpenFiles: project.buffers.setOpenFiles,
    lspFilesRef: session.bufferState.lspFilesRef,
    syncLspDocument: project.lsp.syncDocument,
    roots: project.projectTree.roots,
  });

  const revealNavLocation = useCallback((key: string, position: { line: number; character: number; }) => {
    surfaceState.revealNonceRef.current += 1;
    surfaceState.setRevealTarget({
      key,
      line: position.line,
      character: position.character,
      nonce: surfaceState.revealNonceRef.current,
    });
  }, []);

  const navigation = useWorkspaceNavigation({
    workspaceInstanceId: session.workspaceInstanceId,
    activeKey: session.workspaceUi.activeKey,
    roots: project.projectTree.roots,
    flatFiles: project.projectTree.treeData.flatFiles,
    visible,
    rootsRef: project.projectTree.rootsRef,
    looseFilesRef: project.projectTree.looseFilesRef,
    openFilesRef: session.bufferState.openFilesRef,
    loadFlatFiles: project.projectTree.treeData.loadFlatFiles,
    openFile,
    openDocument: platformOpenDocument,
    revealLocation: revealNavLocation,
    setSearchEverywhereMode: project.uiActions.setSearchEverywhereMode,
    setSearchEverywhereOpen: project.uiActions.setSearchEverywhereOpen,
    setRecentEntries: project.uiActions.setRecentEntries,
    setRecentFilesOpen: project.uiActions.setRecentFilesOpen,
  });

  // Recent Locations is metadata, not part of the live editing contract. Build
  // its line/context snapshot once per settled input burst so a caret near the
  // end of a large source file does not rescan the entire prefix on every key.
  session.bufferState.flushPendingEditLocationsRef.current = () => {
    for (const [key, file] of session.bufferState.pendingEditorTextByFileRef.current) {
      const caret = session.bufferState.pendingEditorCaretByFileRef.current.get(key);
      if (!caret) continue;
      const activeFilePath = file.path ?? file.title;
      const { position, offset } = caret;
      const { lineText, contextSnippet } = extractContextSnippet(file.text, position.line, offset);
      const isInsideAnyRoot = project.projectTree.rootsRef.current.some((root) => (
        isPathContainedInRoot(activeFilePath, root.path)
      ));
      project.workspaceLocationControllerRef.current.recordUserEdit({
        fileKey: file.key,
        filePath: activeFilePath,
        title: file.title,
        line: position.line,
        character: position.character,
        lineText,
        contextSnippet,
        sourceOwnership: file.library ? "library" : isInsideAnyRoot ? "workspace" : "external",
      });
      navigation.recordEditLocation(file.ref, position);
    }
    session.bufferState.pendingEditorCaretByFileRef.current.clear();
  };

  const openFindInFiles = useCallback((focusTarget: "query" | "replace" = "query") => {
    project.toolWindowRouting.setBottomDockOpen(true);
    project.toolWindowRouting.setBottomDockTab("search");
    session.setSearchFocusTarget(focusTarget);
    project.uiActions.setSearchFocusNonce((nonce) => nonce + 1);
  }, []);

  const findInDirectory = useCallback((path: string) => {
    project.toolWindowRouting.setBottomDockOpen(true);
    project.toolWindowRouting.setBottomDockTab("search");
    project.uiActions.setSearchIncludePreset((current) => ({
      value: path ? `${path}/**` : "",
      nonce: current.nonce + 1,
    }));
  }, []);

  const openTerminalAt = useCallback((rootId: string, path: string, pathIsFile = false) => {
    const root = project.projectTree.findRoot(rootId);
    if (!root) return;
    const relativeDirectory = pathIsFile ? parentPath(path) : path;
    const cwd = absoluteWorkspacePath(root, relativeDirectory);
    project.toolWindowRouting.setBottomDockTab("terminal");
    project.toolWindowRouting.setBottomDockOpen(true);
    ports.terminalDockRef.current?.openAt(cwd, relativeDirectory ? basename(relativeDirectory) : root.name);
  }, [project.projectTree.findRoot]);
  const { navigationHistoryFacade, restoreReady } = useWorkspaceLayoutPersistence({
    rootsRef: project.projectTree.rootsRef,
    workspaceLocationControllerRef: project.workspaceLocationControllerRef,
    removeNavigationLocations: navigation.removeNavigationLocations,
    reconcileNavigationFileReferences: navigation.reconcileFileReferences,
    layoutRestoredOpenFilesRef: session.layoutHydration.layoutRestoredOpenFilesRef,
    workspaceInstanceId: session.workspaceInstanceId,
    initialOpenedKeyRef: project.initialOpenedKeyRef,
    restoreRunRef: project.restoreRunRef,
    looseFiles: project.projectTree.looseFiles,
    activateEditorGroup: project.uiActions.activateEditorGroup,
    openFile,
    openDocument: platformOpenDocument,
    workspace,
    roots: project.projectTree.roots,
    editorGroups: session.workspaceUi.editorGroups,
    libraryBuffersRef: session.bufferState.libraryBuffersRef,
    bottomDockOpen: session.workspaceUi.bottomDockOpen,
    bottomDockTab: session.workspaceUi.bottomDockTab,
    rightPaneOpen: project.toolWindowRouting.rightPaneOpen,
    rightPaneTab: session.workspaceUi.rightPaneTab,
    languagePanelOpen: session.workspaceUi.languagePanelOpen,
    splitOrientation: session.workspaceUi.splitOrientation,
    activeEditorGroupId: session.workspaceUi.activeEditorGroupId,
    expandedRootIds: session.workspaceUi.expandedRootIds,
    expandedDirKeys: session.workspaceUi.expandedDirKeys,
    workspaceUi: session.workspaceUi,
    tabPolicyRef: session.tabPolicyOwner.tabPolicyRef,
    viewStatesRef: session.layoutHydration.viewStatesRef,
    openFilesRef: session.bufferState.openFilesRef,
    setStatusMessage: session.setStatusMessage,
    persistWorkspaceLayoutNowRef,
    tabPolicyRevision: session.tabPolicyOwner.tabPolicyRevision,
    viewStateChanges: session.layoutHydration.viewStateChanges,
    workspaceInstanceIdRef: project.semanticQueries.workspaceInstanceIdRef,
  });

  const applyFileActionResourceOperation = useCallback((
    operation: Exclude<LspWorkspaceEditOperation, { kind: "text"; }>,
  ) => {
    const apply = project.editState.fileActionResourceOperationRef.current;
    if (!apply) {
      return Promise.reject(new Error("Workspace resource operations are not ready"));
    }
    return apply(operation);
  }, []);

  const onRootAdded = useCallback((root: import("../../../../types").CodeWorkspaceRootInfo) => {
    project.toolWindowRouting.toolWindowLayoutRef.current.show("project");
    host?.onFolderOpened?.(root.id);
  }, [host?.onFolderOpened, project.toolWindowRouting.toolWindowLayoutRef]);

  const importDroppedPaths = useWorkspaceDropImport({
    workspaceId: session.workspaceInstanceId,
    rootsRef: project.projectTree.rootsRef,
    loadFlatFiles: project.projectTree.treeData.loadFlatFiles,
    setExpandedRoots: project.uiActions.setExpandedRoots,
    setExpandedDirs: project.uiActions.setExpandedDirs,
    loadDir: project.projectTree.treeData.loadDir,
    refreshPath: project.projectTree.treeData.refreshPath,
    notifyGitChanged: project.gitSnapshotOwner.notifyWorkspacePathGitChanged,
    onStatus: session.setStatusMessage,
  });
  const fileActions = useWorkspaceFileActions({
    importPaths: importDroppedPaths,
    onRootAdded,
    workspaceId: session.workspaceInstanceId,
    locationController: project.workspaceLocationControllerRef.current,
    roots: project.projectTree.roots,
    gitRoots: project.gitSnapshotOwner.gitRoots,
    selected: null,
    getSelected: session.getTreeSelection,
    activeKey: session.workspaceUi.activeKey,
    openFiles: session.workspaceUi.openFiles,
    directories: project.projectTree.treeData.directories,
    expandedRoots: project.projectTree.expandedRoots,
    expandedDirs: project.projectTree.expandedDirs,
    treeViewMode: session.workspaceUi.treeViewMode,
    rootsRef: project.projectTree.rootsRef,
    looseFilesRef: project.projectTree.looseFilesRef,
    openFilesRef: session.bufferState.openFilesRef,
    openOrderRef: session.bufferState.openOrderRef,
    setRoots: project.projectTree.setRoots,
    setLooseFiles: project.projectTree.setLooseFiles,
    setSelected: project.uiActions.setSelected,
    setExpandedRoots: project.uiActions.setExpandedRoots,
    setExpandedDirs: project.uiActions.setExpandedDirs,
    setOpenFiles: project.buffers.setOpenFiles,
    setOpenOrder: project.uiActions.setOpenOrder,
    setActiveKey: project.uiActions.setActiveKey,
    loadDir: project.projectTree.treeData.loadDir,
    loadFlatFiles: project.projectTree.treeData.loadFlatFiles,
    resetTreeData: project.projectTree.treeData.reset,
    removeTreeDataRoot: project.projectTree.treeData.removeRoot,
    openFile,
    openDocument: platformOpenDocument,
    applyResourceOperation: applyFileActionResourceOperation,
    notifyWorkspacePathGitChanged: project.gitSnapshotOwner.notifyWorkspacePathGitChanged,
    onStatus: session.setStatusMessage,
  });
  const treeInteractions = useWorkspaceTreeInteractions({
    treeFocus: session.treeFocus,
    openFilesRef: session.bufferState.openFilesRef,
    fileActions,
    setStatusMessage: session.setStatusMessage,
    toolWindowRouting: project.toolWindowRouting,
    uiActions: project.uiActions,
    treeData: project.projectTree.treeData,
    roots: project.projectTree.roots,
    rootsRef: project.projectTree.rootsRef,
    openFile,
    openTerminalAt,
    terminalDockRef: ports.terminalDockRef,
    selected: null,
    treeFilter: session.workspaceUi.treeFilter,
    showDirectoryTree: () => {
      if (["flat", "files", "packages"].includes(session.workspaceUi.treeViewMode)) project.projectTree.setTreeViewMode("tree");
    },
    getSelected: session.getTreeSelection,
    treeOpening,
    editorCommands: session.editorCommands,
    workspaceCommandRunnerRef: ports.workspaceCommandRunnerRef,
    workspaceInstanceId: session.workspaceInstanceId,
  });
  return {
    openFile,
    openDocument: documentRouter.openDocument,
    fileActions,
    importDroppedPaths,
    pendingClosedFilesRef,
    closeFileRef,
    navigation,
    treeInteractions,
    openFindInFiles,
    treeOpening,
    findInDirectory,
    revealNavLocation,
    handleViewStateChange,
    recoveryActions,
    navigationHistoryFacade,
    restoreReady,
  };
}
