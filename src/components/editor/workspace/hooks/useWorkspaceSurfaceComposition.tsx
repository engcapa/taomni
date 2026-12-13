import { type LspWorkspaceEdit } from "../../../../lib/editor/lsp";
import type { WorkspaceSearchMatch } from "../../../../lib/editor/workspaceSearch";
import { createApplyTabPolicy } from "../controller/applyTabPolicy";
import { createReplaceMatches } from "../controller/replaceMatches";
import { getAllLeafNodes } from "../recursiveLayoutTree";
import { createWorkspaceDockContents } from "../views/createWorkspaceDockContents";
import { createWorkspaceLayoutRenderer } from "../views/createWorkspaceLayoutRenderer";
import { createWorkspaceSideContents } from "../views/createWorkspaceSideContents";
import { createRenderEditorGroup } from "../views/editorGroupView";
import { createToolWindowChrome } from "../views/toolWindowChrome";
import { type WorkspaceTabPolicyV3 } from "../workspaceTabPolicy";
import type { useWorkspaceActionPorts } from "./useWorkspaceActionPorts";
import type { useWorkspaceCommandRouting } from "./useWorkspaceCommandRouting";
import type { useWorkspaceDocumentEditing } from "./useWorkspaceDocumentEditing";
import type { useWorkspaceEditingFeatures } from "./useWorkspaceEditingFeatures";
import { useWorkspaceExecutionRuntime } from "./useWorkspaceExecutionRuntime";
import type { useWorkspaceFileOpening } from "./useWorkspaceFileOpening";
import type { useWorkspaceIntelligenceRuntime } from "./useWorkspaceIntelligenceRuntime";
import type { useWorkspaceProjectRuntime } from "./useWorkspaceProjectRuntime";
import type { useWorkspaceSemanticFeatures } from "./useWorkspaceSemanticFeatures";
import type { useWorkspaceSession } from "./useWorkspaceSession";
import type { useWorkspaceSurfaceState } from "./useWorkspaceSurfaceState";
import { useWorkspaceHost } from "../workspaceHostIntegration";
import { useProjectTreeOpenFileHints } from "./useProjectTreeOpenFileHints";
import { switchWorkspaceEntryEditor } from "../documents/workspaceOpenService";
import { fileOpenWorkspaceId } from "../../../../lib/fileOpenContext";
import { useDocumentStore } from "../../../../stores/documentStore";
import { selectCodeWorkspaceUi, useCodeWorkspaceStore } from "../../../../stores/codeWorkspaceStore";


export interface UseWorkspaceSurfaceCompositionContext {
  session: ReturnType<typeof useWorkspaceSession>;
  editing: ReturnType<typeof useWorkspaceDocumentEditing>;
  project: ReturnType<typeof useWorkspaceProjectRuntime>;
  editorFeatures: ReturnType<typeof useWorkspaceEditingFeatures>;
  semantics: ReturnType<typeof useWorkspaceSemanticFeatures>;
  commands: ReturnType<typeof useWorkspaceCommandRouting>;
  surfaceState: ReturnType<typeof useWorkspaceSurfaceState>;
  files: ReturnType<typeof useWorkspaceFileOpening>;
  insight: ReturnType<typeof useWorkspaceIntelligenceRuntime>;
  ports: ReturnType<typeof useWorkspaceActionPorts>;
  executionRuntime: ReturnType<typeof useWorkspaceExecutionRuntime>;
  visible: boolean;
}

export function useWorkspaceSurfaceComposition(context: UseWorkspaceSurfaceCompositionContext) {
  const host = useWorkspaceHost();
  const { executionRuntime, visible, session, editing, project, editorFeatures, semantics, commands, surfaceState, files, insight, ports } = context;
  const treeOpenFileHints = useProjectTreeOpenFileHints(session.workspaceUi.openFiles);

  // §8.19.6: move-tab menu entries only make sense with another split target.
  const leafCountForMenu = getAllLeafNodes(session.workspaceUi.layoutTreeV2).length;

  const renderEditorGroup = createRenderEditorGroup({
    setEditorAiSelection: editing.editorAi.setEditorAiSelection,
    editorGroups: session.workspaceUi.editorGroups,
    openFiles: session.workspaceUi.openFiles,
    workspaceEntries: session.workspaceUi.workspaceEntries,
    lspFiles: session.workspaceUi.lspFiles,
    inspectionPathForFileKey: project.inspections.inspectionPathForFileKey,
    getFileHighlightingLevel: editorFeatures.readerMode.getFileHighlightingLevel,
    currentDiagnosticsForFile: editing.documentLanguage.currentDiagnosticsForFile,
    displayDiagnosticsFor: project.inspections.displayDiagnosticsFor,
    markdownModes: session.workspaceUi.markdownModes,
    readerModeByFile: editorFeatures.readerMode.readerModeByFile,
    workspaceInstanceId: session.workspaceInstanceId,
    editorAppearanceProfile: project.appearance.editorAppearanceProfile,
    activeEditorFontSizes: project.appearance.activeEditorFontSizes,
    navigationBarActiveByGroup: project.telemetry.navigationBarActiveByGroup,
    activeEditorGroupId: session.workspaceUi.activeEditorGroupId,
    breadcrumbPathSegments: editing.documentLanguage.breadcrumbPathSegments,
    roots: project.projectTree.roots,
    absolutePathForOpenFile: editing.absolutePathForOpenFile,
    debug: executionRuntime.debug,
    debugSessionActive: executionRuntime.breakpoints.debugSessionActive,
    workspaceResourceOperationLocked: project.editState.workspaceResourceOperationLocked,
    lspSessionGeneration: project.lsp.sessionGeneration,
    openLanguageServersSettings: semantics.statusBridge.openLanguageServersSettings,
    dismissedBannerKeys: editorFeatures.readerMode.dismissedBannerKeys,
    emptyEditorHints: commands.emptyEditorHints,
    filesWithErrors: commands.filesWithErrors,
    setGoToLineRequest: surfaceState.setGoToLineRequest,
    lspFilesRef: session.bufferState.lspFilesRef,
    showCodeInsightNotice: surfaceState.showCodeInsightNotice,
    setStatusMessage: session.setStatusMessage,
    setLatestClipboardObservation: project.uiActions.setLatestClipboardObservation,
    visible,
    setDismissedBannerKeys: editorFeatures.readerMode.setDismissedBannerKeys,
    actionsController: commands.actionsController,
    documentTransactionOwnerRef: project.editState.documentTransactionOwnerRef,
    claimWorkspaceHistory: project.editState.claimWorkspaceHistory,
    viewStatesRef: session.layoutHydration.viewStatesRef,
    handleViewStateChange: files.handleViewStateChange,
    revealRenderedDocSource: editorFeatures.readerMode.revealRenderedDocSource,
    columnSelectionMode: project.appearance.columnSelectionMode,
    intelligencePreferences: project.intelligence.intelligencePreferences,
    parameterInfoRequestNonce: project.intelligence.parameterInfoRequestNonce,
    workspaceLspSessionManagerRef: project.intelligence.workspaceLspSessionManagerRef,
    handleParameterTrigger: insight.parameterInfo.handleParameterTrigger,
    handleParameterInvalidate: insight.parameterInfo.handleParameterInvalidate,
    handleParameterEscape: insight.parameterInfo.handleParameterEscape,
    parameterPopup: session.referenceSessions.parameterPopup,
    tabPolicy: session.tabPolicyOwner.tabPolicy,
    mruFileKeysRef: commands.keyboard.mruFileKeysRef,
    highlightsByGroup: project.telemetry.highlightsByGroup,
    inlayHintsByGroup: project.telemetry.inlayHintsByGroup,
    semanticTokensByGroup: project.telemetry.semanticTokensByGroup,
    gitLineChangesByFile: semantics.gitDecorations.gitLineChangesByFile,
    showGitHeadDiff: editorFeatures.comparisons.showGitHeadDiff,
    activeKey: session.workspaceUi.activeKey,
    activeRunGutterTargets: executionRuntime.debugEntryPoints.activeRunGutterTargets,
    handleRunGutterClick: executionRuntime.debugEntryPoints.handleRunGutterClick,
    get gitBlameByGroup() { return semantics.gitDecorations.gitBlameByGroup; },
    coverageReport: editorFeatures.coverage.coverageReport,
    coverageOverlayEnabled: editorFeatures.coverage.coverageOverlayEnabled,
    getEffectiveCodeStyleForFile: project.codeStyle.getEffectiveCodeStyleForFile,
    openBreakpointPopup: executionRuntime.breakpoints.openBreakpointPopup,
    setBreakpointPopup: executionRuntime.breakpoints.setBreakpointPopup,
    setGutterMenu: executionRuntime.breakpoints.setGutterMenu,
    debugRunToCursorLine: executionRuntime.breakpoints.debugRunToCursorLine,
    debugStoppedHere: executionRuntime.breakpoints.debugStoppedHere,
    setFileHighlightingLevel: editorFeatures.readerMode.setFileHighlightingLevel,
    navigateDiagnostic: editorFeatures.navigateDiagnostic,
    editorPaneRef: surfaceState.editorPaneRef,
    inactiveEditorPaneRef: surfaceState.inactiveEditorPaneRef,
    breadcrumbSymbolsByGroup: project.telemetry.breadcrumbSymbolsByGroup,
    cursorPositions: project.telemetry.cursorPositions,
    loadBreadcrumbPathChildren: files.treeInteractions.loadBreadcrumbPathChildren,
    navigateBreadcrumbPathChild: files.treeInteractions.navigateBreadcrumbPathChild,
    breadcrumbPathActions: files.treeInteractions.breadcrumbPathActions,
    setSelected: project.uiActions.setSelected,
    setExpandedDirs: project.uiActions.setExpandedDirs,
    loadDir: project.projectTree.treeData.loadDir,
    revealEditorLocation: semantics.librarySources.revealEditorLocation,
    recordNavigationLocation: files.navigation.recordNavigationLocation,
    setNavigationBarActiveByGroup: project.telemetry.setNavigationBarActiveByGroup,
    setRevealTarget: surfaceState.setRevealTarget,
    revealTarget: surfaceState.revealTarget,
    editorPaneStyle: project.appearance.editorPaneStyle,
    flushPendingEditorText: project.buffers.flushPendingEditorText,
    setLeafActiveTab: session.storeActions.setLeafActiveTab,
    updateEditorGroup: project.uiActions.updateEditorGroup,
    activateEditorGroup: project.uiActions.activateEditorGroup,
    ensureLspDocumentSynced: editing.documents.ensureLspDocumentSynced,
    closeFile: editing.fileLifecycle.closeFile,
    setTabPinned: editing.splits.setTabPinned,
    promotePreviewTab: editing.splits.promotePreviewTab,
    closeGroupFiles: editing.splits.closeGroupFiles,
    openFilesRef: session.bufferState.openFilesRef,
    splitEditor: editing.splits.splitEditor,
    splitEditorDirection: editing.splits.splitEditorDirection,
    leafCountForMenu,
    moveTabToAdjacentSplitFrom: editing.splits.moveTabToAdjacentSplitFrom,
    duplicateTabToAdjacentSplitFrom: editing.splits.duplicateTabToAdjacentSplitFrom,
    moveTabBetweenGroups: editing.splits.moveTabBetweenGroups,
    duplicateTabBetweenGroups: editing.splits.duplicateTabBetweenGroups,
    splitDropTab: editing.splits.splitDropTab,
    reorderTabInGroup: editing.splits.reorderTabInGroup,
    switchEntryEditor: (groupId, key, targetEditor) => {
      const workspaceId = fileOpenWorkspaceId(session.workspaceInstanceId) ?? "";
      void switchWorkspaceEntryEditor({
        workspaceInstanceId: session.workspaceInstanceId,
        workspaceId,
        entryKey: key,
        targetEditor,
        groupId,
        saveBeforeSwitch: async () => {
          const ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), session.workspaceInstanceId);
          const entry = ui.workspaceEntries[key];
          if (ui.openFiles[key]?.dirty) {
            await editing.saves.saveFile(key);
            return !selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), session.workspaceInstanceId).openFiles[key]?.dirty;
          }
          if (entry && useDocumentStore.getState().documents[entry.docKey]?.dirty) {
            try {
              await useDocumentStore.getState().save(entry.path);
              return !useDocumentStore.getState().documents[entry.docKey]?.dirty;
            } catch {
              return false;
            }
          }
          return true;
        },
        openDocument: files.openDocument,
      }).then((outcome) => {
        if (outcome.kind === "failed") session.setStatusMessage(outcome.detail);
      });
    },
    copyEditorTabPath: files.treeInteractions.copyEditorTabPath,
    revealEditorTabInTree: files.treeInteractions.revealEditorTabInTree,
    revealEditorTabInExplorer: files.treeInteractions.revealEditorTabInExplorer,
    openEditorTabInTerminal: files.treeInteractions.openEditorTabInTerminal,
    openLocalHistoryForKey: editing.localHistory.openLocalHistoryForKey,
    downloadLibrarySources: semantics.librarySources.downloadLibrarySources,
    downloadingSourcesKeys: surfaceState.downloadingSourcesKeys,
    setMarkdownModes: project.uiActions.setMarkdownModes,
    queueEditorTextUpdate: editing.queueEditorTextUpdate,
    saveFile: editing.saves.saveFile,
    getLspHover: insight.getLspHover,
    pinQuickDocumentation: semantics.documentation.pinQuickDocumentation,
    goToDefinition: insight.semanticNavigation.goToDefinition,
    findReferences: insight.usagesActions.findReferences,
    getLspCompletions: insight.completion.getLspCompletions,
    completionIdentityForFile: insight.completion.completionIdentityForFile,
    reportCompletionDiagnostic: insight.completion.reportCompletionDiagnostic,
    reportCompletionScopeFallback: insight.completion.reportCompletionScopeFallback,
    resolveLspCompletion: insight.completion.resolveLspCompletion,
    editorSelectionRef: session.editorSelectionRef,
    setActiveSelectionStats: project.telemetry.setActiveSelectionStats,
    activeEditorCommandState: session.editorCommands.activeEditorCommandState,
    editorCommandSignatureRef: session.editorCommands.editorCommandSignatureRef,
    setEditorCommandContextRevision: session.editorCommands.setEditorCommandContextRevision,
    noteCaretPosition: files.navigation.noteCaretPosition,
    cursorPositionsRef: project.telemetry.cursorPositionsRef,
    setCursorPositions: project.telemetry.setCursorPositions,
    setViewportRanges: project.telemetry.setViewportRanges,
    syncSplitScroll: project.telemetry.syncSplitScroll,
    splitOrientation: session.workspaceUi.splitOrientation,
    workspaceUi: session.workspaceUi,
    syncScrollOriginGroupIdRef: project.telemetry.syncScrollOriginGroupIdRef,
    getLspSelectionRanges: editing.documentLanguage.getLspSelectionRanges,
    openCodeActionsForLine: editorFeatures.intentions.openCodeActionsForLine,
    showEditorContextMenu: insight.showEditorContextMenu,
    registerEditorCommandPort: session.editorCommands.registerEditorCommandPort,
    openMarkdownHref: semantics.librarySources.openMarkdownHref,
  });
  const editorLayout = createWorkspaceLayoutRenderer({
    setLayoutNodeRatios: session.storeActions.setLayoutNodeRatios,
    workspaceInstanceId: session.workspaceInstanceId,
  });

  // Bottom tool windows (IDEA bottom-docked set); rendered by the dock or,
  // when moved, by another tool window area (ED-PARITY-024).
  const replaceMatches: ((matches: WorkspaceSearchMatch[], replacement: string, edit: LspWorkspaceEdit, snapshot: import("../replaceInFilesModel").ReplacePreviewSnapshot) => Promise<{ ok: boolean; appliedCount?: number; fileCount?: number; message?: string; }>) | undefined = createReplaceMatches({
    setStatusMessage: session.setStatusMessage,
    workspaceInstanceId: session.workspaceInstanceId,
    rootsRef: project.projectTree.rootsRef,
    openFilesRef: session.bufferState.openFilesRef,
    absolutePathForOpenFile: editing.absolutePathForOpenFile,
    workspaceResourceOperationLockedRef: project.editState.workspaceResourceOperationLockedRef,
    applyLspWorkspaceEdit: semantics.editTransactions.applyLspWorkspaceEdit,
  });
  const dockContents = createWorkspaceDockContents({
    problems: insight.problems,
    problemsScopeFiles: insight.problemsScopeFiles,
    intentions: editorFeatures.intentions,
    inspections: project.inspections,
    projectDiagnostics: insight.projectDiagnostics,
    activeCapabilities: editing.documentLanguage.activeCapabilities,
    activeKey: session.workspaceUi.activeKey,
    activeLspState: editing.documentLanguage.activeLspState,
    statusBridge: semantics.statusBridge,
    lsp: project.lsp,
    analysisFiles: insight.analysisFiles,
    telemetry: project.telemetry,
    activeEditorGroupId: session.workspaceUi.activeEditorGroupId,
    semanticIndex: session.semanticIndex,
    projectAnalysis: project.projectAnalysis,
    librarySources: semantics.librarySources,
    roots: project.projectTree.roots,
    workspaceInstanceId: session.workspaceInstanceId,
    searchFocusNonce: session.workspaceUi.searchFocusNonce,
    searchFocusTarget: session.searchFocusTarget,
    searchIncludePreset: session.workspaceUi.searchIncludePreset,
    searchQueryPreset: session.workspaceUi.searchQueryPreset,
    openSearchMatch: semantics.searchNavigation.openSearchMatch,
    prepareReplacePreimages: editing.editPlanning.prepareReplacePreimages,
    replaceMatches,
    structuralSearch: semantics.searchNavigation.structuralSearch,
    openStructuralMatch: semantics.searchNavigation.openStructuralMatch,
    usages: project.usages,
    usagesActions: insight.usagesActions,
    hierarchy: semantics.hierarchy,
    bottomDockOpen: session.workspaceUi.bottomDockOpen,
    bottomDockTab: session.workspaceUi.bottomDockTab,
    openFileTodos: semantics.openFileTodos,
    preferences: session.preferences,
    openTodoOrBookmark: editorFeatures.openTodoOrBookmark,
    bookmarkActions: editorFeatures.bookmarkActions,
    terminalDockRef: ports.terminalDockRef,
    activeRoot: semantics.activeRoot,
    runPanelRef: ports.runPanelRef,
    runWorkspaceTask: project.buildTools.runWorkspaceTask,
    toolConfig: project.buildTools.toolConfig,
    setBuildRunToolsOpen: project.buildTools.setBuildRunToolsOpen,
    activeFileIsJava: executionRuntime.activeFileIsJava,
    activeFile: editing.documentLanguage.activeFile,
    tests: executionRuntime.tests,
    coverage: editorFeatures.coverage,
    openFile: files.openFile,
    gitSnapshotOwner: project.gitSnapshotOwner,
    gitToolWindowMounted: surfaceState.gitToolWindowMounted,
    title: semantics.title,
    activeGitRoot: semantics.activeGitRoot,
    debug: executionRuntime.debug,
    activeFileDebuggable: executionRuntime.activeFileDebuggable,
    debugLaunch: executionRuntime.debugLaunch,
    activeFileJavaRoot: executionRuntime.activeFileJavaRoot,
    debugRuntimeAvailable: executionRuntime.debugRuntimeAvailable,
    debugEntryPoints: executionRuntime.debugEntryPoints,
    openDebugFrame: executionRuntime.openDebugFrame,
    breakpoints: executionRuntime.breakpoints,
    openEvaluateDialogRef: ports.openEvaluateDialogRef,
    editorSelectionRef: session.editorSelectionRef,
    execution: executionRuntime.execution,
    absolutePathForOpenFile: editing.absolutePathForOpenFile,
  });
  const sideContents = createWorkspaceSideContents({
    treeOpenFileHints,
    treeFocus: session.treeFocus,
    appearance: project.appearance,
    treeInteractions: files.treeInteractions,
    treeFilter: session.workspaceUi.treeFilter,
    uiActions: project.uiActions,
    treeViewMode: session.workspaceUi.treeViewMode,
    setTreeViewMode: project.projectTree.setTreeViewMode,
    languagePanelOpen: session.workspaceUi.languagePanelOpen,
    toolWindowActions: editorFeatures.toolWindowActions,
    executeWorkspaceCommand: commands.executeWorkspaceCommand,
    fileActions: files.fileActions,
    workspaceInstanceId: session.workspaceInstanceId,
    activeKey: session.workspaceUi.activeKey,
    get toolWindowOptionsItems() { return toolWindowOptionsItems; },
    treeShowDetails: project.projectTree.treeShowDetails,
    setTreeShowDetails: project.projectTree.setTreeShowDetails,
    treeSort: project.projectTree.treeSort,
    setTreeSort: project.projectTree.setTreeSort,
    roots: project.projectTree.roots,
    looseFiles: project.projectTree.looseFiles,
    treeData: project.projectTree.treeData,
    expandedRoots: project.projectTree.expandedRoots,
    expandedDirs: project.projectTree.expandedDirs,
    gitDecorations: semantics.gitDecorations,
    projectTreeHandlers: commands.projectTreeHandlers,
    telemetry: project.telemetry,
    activeEditorGroupId: session.workspaceUi.activeEditorGroupId,
    activeFile: editing.documentLanguage.activeFile,
    activeLspState: editing.documentLanguage.activeLspState,
    activeCapabilities: editing.documentLanguage.activeCapabilities,
    structure: editorFeatures.structure,
    pinnedDoc: session.workspaceUi.pinnedDoc,
    pinnedDocLocked: session.workspaceUi.pinnedDocLocked,
    documentation: semantics.documentation,
    referenceSessions: session.referenceSessions,
    dockContents,
  });
  const {
    toolWindowOptionsItems,
    leftStripeTop,
    stripeItemsAt,
    moreToolWindowsButton,
    stripeCallbacks,
    renderToolWindowSideArea,
    renderToolWindowPane,
    rightStripeTop,
  } = createToolWindowChrome({
    host,
    toolWindowContents: sideContents.toolWindowContents,
    toolWindowLayout: project.toolWindowRouting.toolWindowLayout,
    currentBottomDockHeight: editorFeatures.toolWindowActions.currentBottomDockHeight,
    handleBottomDockHeightChange: editorFeatures.toolWindowActions.handleBottomDockHeightChange,
    maxBottomDockHeight: editorFeatures.toolWindowActions.maxBottomDockHeight,
    projectPanelRef: session.projectPanelRef,
    rightPanelRef: project.toolWindowRouting.rightPanelRef,
    handleReturnToEditor: session.editorCommands.handleReturnToEditor,
    handleRestoreToolWindowLayout: editorFeatures.toolWindowActions.handleRestoreToolWindowLayout,
    toolWindowNodes: project.toolWindowRouting.toolWindowNodes,
    leftToolRailItems: commands.leftToolRailItems,
    rightToolRailItems: commands.rightToolRailItems,
    bottomDockTabs: dockContents.bottomDockTabs,
    rightPaneTabRef: project.toolWindowRouting.rightPaneTabRef,
  });

  const applyTabPolicy: (policy: WorkspaceTabPolicyV3) => boolean | void | Promise<boolean | void> = createApplyTabPolicy({
    workspaceInstanceId: session.workspaceInstanceId,
    tabPolicyRef: session.tabPolicyOwner.tabPolicyRef,
    openFilesRef: session.bufferState.openFilesRef,
    mruFileKeysRef: commands.keyboard.mruFileKeysRef,
    baseLayoutRevision: session.tabPolicyOwner.baseLayoutRevision,
    resourceRecoveryCoordinatorRef: project.recoveryState.resourceRecoveryCoordinatorRef,
    activeEditorGroupId: session.workspaceUi.activeEditorGroupId,
    closeLspDocumentAndWait: project.lsp.closeDocumentAndWait,
    pendingExternalFileEventsRef: surfaceState.pendingExternalFileEventsRef,
    saveTransactionRegistryRef: project.recoveryState.saveTransactionRegistryRef,
    setOpenFiles: project.buffers.setOpenFiles,
    setMarkdownModes: project.uiActions.setMarkdownModes,
    setLspFiles: project.buffers.setLspFiles,
    setClosedTabsStack: surfaceState.setClosedTabsStack,
    observeResourceCleanupOutcome: project.recoveryState.observeResourceCleanupOutcome,
    setTabPolicy: session.tabPolicyOwner.setTabPolicy,
    setTabPolicyRevision: session.tabPolicyOwner.setTabPolicyRevision,
    libraryBuffersRef: session.bufferState.libraryBuffersRef,
    bottomDockOpen: session.workspaceUi.bottomDockOpen,
    bottomDockTab: session.workspaceUi.bottomDockTab,
    rightPaneOpen: project.toolWindowRouting.rightPaneOpen,
    rightPaneTab: session.workspaceUi.rightPaneTab,
    languagePanelOpen: session.workspaceUi.languagePanelOpen,
    splitOrientation: session.workspaceUi.splitOrientation,
    expandedRootIds: session.workspaceUi.expandedRootIds,
    expandedDirKeys: session.workspaceUi.expandedDirKeys,
    workspaceUi: session.workspaceUi,
    setStatusMessage: session.setStatusMessage,
    setTabPolicyReceipt: session.tabPolicyOwner.setTabPolicyReceipt,
  });
  return {
    applyTabPolicy,
    leftStripeTop,
    stripeItemsAt,
    moreToolWindowsButton,
    stripeCallbacks,
    renderToolWindowSideArea,
    editorLayout,
    renderEditorGroup,
    sideContents,
    renderToolWindowPane,
    dockContents,
    rightStripeTop,
  };
}
