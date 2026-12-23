import { useZoomTarget } from "../../hooks/useZoomTarget";
import { useLiveWindow } from "../detached/liveWindowContext";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import type { EditorView } from "@codemirror/view";
import { extractMarkedMatchesText, type FindHighlightSpec } from "../../lib/notepad/cm6/marksAndTokens";
import { isImeComposing, useNotepadKeymap } from "../../lib/notepad/commands/keymap";
import { createHostContext, viewerTabHost } from "../../lib/notepad/host/viewerTabHost";
import { notepadListDirTextFiles } from "../../lib/notepad/ipc";
import { loadValidatedMacros, normalizeMacroSteps } from "../../lib/notepad/macro/macroManager";
import {
  acquireSharedPeriodicBackup,
  collectDirtyNotepadSnapshots,
  getSharedNotepadBackupManager,
} from "../../lib/notepad/persistence/sharedBackupCoordinator";
import { documentPathKey, isUntitledKey } from "../../lib/openFile/pathIdentity";
import { writeText } from "../../lib/clipboard";
import { collectSelectedText } from "../../lib/editor/columnSelection";
import { hasBlockingFocusOverlay, isNonSupersedingActivationFocusTarget } from "../../lib/editorFocusPolicy";
import type { ViewerDocument } from "../../lib/viewer";
import { syntaxPath } from "../../lib/notepad/syntaxMode";
import { useDocumentStore } from "../../stores/documentStore";
import { useNotepadPreferences } from "../../stores/notepadPreferences";
import { createDefaultDocState, useNotepadStore, type NotepadSearchResultHit } from "../../stores/notepadStore";
import { useViewerLabels } from "../viewer/viewerLabels";
import type { NotepadEditModalKind } from "./dialogs/EditToolDialogs";
import type { NotepadLifecycleModal } from "./dialogs/FileLifecycleDialogs";
import type { NotepadMacroModalKind } from "./dialogs/MacroDialogs";
import type { NotepadPickerDialog } from "./dialogs/PickerDialogs";
import type { NotepadSessionModalKind } from "./dialogs/SessionBackupDialogs";
import type { NotepadToolboxKind } from "./dialogs/ToolboxDialogs";
import { FindReplaceBar } from "./FindReplaceBar";
import { type CursorMetrics } from "./NotepadCodeMirrorPane";
import { NotepadCommandRow } from "./NotepadCommandRow";
import { NotepadContextMenu, type NotepadContextMenuRequest } from "./NotepadContextMenu";
import { NotepadDialogsHost } from "./NotepadDialogsHost";
import { NotepadJsonBar } from "./NotepadJsonBar";
import { NotepadLargeFileBanner } from "./NotepadLargeFileBanner";
import { NotepadSplitPanes } from "./NotepadSplitPanes";
import { NotepadStatusBar } from "./NotepadStatusBar";
import { FloatingPanels, PanelDockView } from "./panels/PanelHost";
import { useNotepadActions } from "./useNotepadActions";
import { useNotepadWorkspaceBridge } from "./useNotepadWorkspaceBridge";
import { useNotepadEmbeddedCommands, useNotepadWorkspaceStatus, type NotepadWorkspaceViewRef } from "./useNotepadWorkspaceStatus";
import { useNotepadZoom } from "./useNotepadZoom";
import type { Location, WorkspaceSplitDirection } from "../../lib/openFile/editorRouting";
import "./notepad.css";

export function NotepadEditor({
  document,
  active = true,
  host,
  workspaceId,
  embeddedInWorkspace = false,
  workspaceView,
  revealLocation,
  onRevealApplied,
  onSwitchToCode,
  switchToCodeDisabledReason,
  onDelegateSplit,
  onError,
  onCursorChange,
}: {
  document: ViewerDocument;
  active?: boolean;
  host?: "explorer" | "notepad";
  workspaceId?: string;
  /** Rendered inside a Code Workspace mixed editor group (Scheme B). */
  embeddedInWorkspace?: boolean;
  /** Hosting workspace group/view; routes host commands and status to that view. */
  workspaceView?: NotepadWorkspaceViewRef;
  revealLocation?: Extract<Location, { kind: "text" }> & { seq?: number };
  onRevealApplied?: (seq: number | undefined, clamped: boolean) => void;
  onSwitchToCode?: () => void;
  switchToCodeDisabledReason?: string;
  onDelegateSplit?: (direction: WorkspaceSplitDirection) => void;
  onError: (message: string | null) => void;
  onCursorChange: (cursor: { line: number; column: number }) => void;
}) {
  const label = useViewerLabels();
  const docKey = documentPathKey(document.path);
  const hostCtx = useMemo(
    () => createHostContext(host, workspaceId, embeddedInWorkspace ? workspaceView : undefined),
    [host, workspaceId, embeddedInWorkspace, workspaceView?.groupId, workspaceView?.viewId],
  );
  const prefs = useNotepadPreferences();
  const storedDocState = useNotepadStore((s) => s.docs[docKey]);
  const symbols = useNotepadStore((s) => s.symbols);
  const ui = useNotepadStore((s) => s.ui);
  const viewMode = useNotepadStore((s) => s.viewMode);
  const insertMode = useNotepadStore((s) => s.insertMode);
  const virtualSpace = useNotepadStore((s) => s.virtualSpace);
  const macro = useNotepadStore((s) => s.macro);
  const compare = useNotepadStore((s) => s.compare);

  const docState = useMemo(() => storedDocState ?? createDefaultDocState(docKey), [storedDocState, docKey]);
  const effectiveReadOnly = document.readOnly || (document.large && !docState.largeEditConfirmed);

  const viewsRef = useRef<[EditorView | null, EditorView | null]>([null, null]);
  const child = useLiveWindow()?.child;
  useLayoutEffect(() => {
    // DOM adoption preserves the undo stack but CodeMirror caches its root
    // for selection changes, caret painting and composition events.
    let moved = false;
    for (const view of viewsRef.current) {
      if (!view || view.root === view.dom.ownerDocument) continue;
      view.setRoot(view.dom.ownerDocument);
      view.requestMeasure();
      moved = true;
    }
    if (moved) {
      const pane = useNotepadStore.getState().docs[docKey]?.activePane ?? 0;
      (viewsRef.current[pane] ?? viewsRef.current[0])?.focus();
    }
  }, [child, docKey]);
  const [metrics, setMetrics] = useState<CursorMetrics>({
    line: 1,
    column: 1,
    offset: 0,
    selChars: 0,
    selLines: 0,
    from: 0,
    to: 0,
  });

  const [lifecycleModal, setLifecycleModal] = useState<NotepadLifecycleModal | null>(null);
  const [editModal, setEditModal] = useState<NotepadEditModalKind>(null);
  const [encodingOpen, setEncodingOpen] = useState(false);
  const [toolboxKind, setToolboxKind] = useState<NotepadToolboxKind>(null);
  const [macroModal, setMacroModal] = useState<NotepadMacroModalKind>(null);
  const [printOpen, setPrintOpen] = useState(false);
  const [sessionModal, setSessionModal] = useState<NotepadSessionModalKind>(null);
  const [prefsOpen, setPrefsOpen] = useState(false);
  const [mapperOpen, setMapperOpen] = useState(false);
  const [aboutOpen, setAboutOpen] = useState(false);
  const [findStatus, setFindStatus] = useState<string | null>(null);
  const [searchingFiles, setSearchingFiles] = useState(false);
  const [tamperInfo, setTamperInfo] = useState<{ expectedHash: string; actualHash: string } | null>(null);
  const [pickerModal, setPickerModal] = useState<NotepadPickerDialog>(null);
  const [contextMenuRequest, setContextMenuRequest] = useState<NotepadContextMenuRequest | null>(null);

  const backupMgr = useMemo(() => getSharedNotepadBackupManager(), []);

  useEffect(() => backupMgr.acquireDoc(docKey), [backupMgr, docKey]);

  useEffect(() => {
    useNotepadStore.getState().ensureDoc(docKey, docState.titleHint);
  }, [docKey, docState.titleHint]);

  // Trigger debounced disk backup when text document is dirty
  useEffect(() => {
    if (!document.dirty) return;
    backupMgr.scheduleDebouncedBackup({
      docId: docKey,
      path: isUntitledKey(document.path) ? null : document.path,
      name: docState.titleHint || document.path.split(/[\\/]/).pop() || "Untitled",
      content: document.content,
      encoding: document.encoding,
      bom: document.bom,
      eol: document.eol,
      savedHash: document.savedHash,
      dirty: document.dirty,
    });
  }, [
    backupMgr,
    docKey,
    docState.titleHint,
    document.dirty,
    document.path,
    document.content,
    document.encoding,
    document.bom,
    document.eol,
    document.savedHash,
  ]);

  // Shared single periodic backup interval aligned with user preferences
  useEffect(
    () => acquireSharedPeriodicBackup(prefs.backupSec, collectDirtyNotepadSnapshots),
    [prefs.backupSec],
  );

  // Validate macro integrity on first load
  useEffect(() => {
    if (macro.loaded) return;
    void loadValidatedMacros()
      .then((res) => {
        useNotepadStore.getState().patchMacro({
          loaded: true,
          hash: res.actualHash,
          tampered: res.tampered,
          saved: res.macros.map((m) => ({
            name: m.name,
            key: m.shortcut,
            steps: normalizeMacroSteps(m.steps),
          })),
        });
        if (res.tampered) {
          setTamperInfo({ expectedHash: res.expectedHash, actualHash: res.actualHash });
          setMacroModal("tamper");
        }
      })
      .catch(() => useNotepadStore.getState().patchMacro({ loaded: true }));
  }, [macro.loaded]);

  const zoom = useNotepadZoom(prefs.fontSize, docState.split ? docState.activePane : 0);
  const zoomRoot = useRef<HTMLDivElement>(null);
  useZoomTarget(zoomRoot, true, zoom.change);
  const formatJsonRef = useRef<() => void>(() => undefined);
  const actions = useNotepadActions({
    zoom: zoom.change,
    docKey,
    document,
    docState,
    hostCtx,
    backupMgr,
    effectiveReadOnly,
    getActiveView: () => viewsRef.current[docState.activePane] ?? viewsRef.current[0],
    onError,
    setFindStatus,
    setSearchingFiles,
    setLifecycleModal,
    setEditModal,
    setEncodingOpen,
    setToolboxKind,
    setMacroModal,
    setPrintOpen,
    setSessionModal,
    setPrefsOpen,
    setMapperOpen,
    setAboutOpen,
    setPickerModal,
    onDelegateSplit: embeddedInWorkspace ? onDelegateSplit : undefined,
    onFormatJson: () => formatJsonRef.current(),
  });
  const wsBridge = useNotepadWorkspaceBridge({
    path: document.path,
    content: document.content,
    readOnly: effectiveReadOnly,
    revealLocation,
    onRevealApplied,
    getActiveView: () => viewsRef.current[docState.activePane] ?? viewsRef.current[0],
    jumpToOffset: actions.jumpToOffset,
    onError,
    label,
  });
  formatJsonRef.current = () => wsBridge.handleFormatJson();

  // Record commands and user text inserts when macro recording is active
  useEffect(() => {
    return actions.registry.onRecordStep((step) => {
      const m = useNotepadStore.getState().macro;
      if (!m.recording) return;
      if (step.type === "insertText" && step.text) {
        const prev = m.buffer[m.buffer.length - 1];
        if (prev && prev.type === "insertText") {
          const updated = [...m.buffer];
          updated[updated.length - 1] = { type: "insertText", text: `${prev.text ?? ""}${step.text}` };
          useNotepadStore.getState().patchMacro({ buffer: updated });
        } else {
          useNotepadStore.getState().patchMacro({
            buffer: [...m.buffer, { type: "insertText", text: step.text }],
          });
        }
        return;
      }
      if (step.type === "command" && step.commandId) {
        useNotepadStore.getState().patchMacro({
          buffer: [...m.buffer, { type: "command", commandId: step.commandId, args: step.args }],
        });
      }
    });
  }, [actions.registry]);

  // Reset cleared change-history baseline whenever disk saved content updates (save / reload / keepMine)
  const prevSavedContentRef = useRef(document.savedContent);
  useEffect(() => {
    if (prevSavedContentRef.current !== document.savedContent) {
      prevSavedContentRef.current = document.savedContent;
      if (useNotepadStore.getState().docs[docKey]?.changeHistoryBaseline !== null) {
        useNotepadStore.getState().patchDoc(docKey, { changeHistoryBaseline: null });
      }
    }
  }, [docKey, document.savedContent]);

  // Apply external activeMatch jump when a panel activates/targets this document
  useEffect(() => {
    const match = docState.activeMatch;
    if (!match) return;
    const v = viewsRef.current[docState.activePane] ?? viewsRef.current[0];
    if (!v) return;
    const sel = v.state.selection.main;
    const from = Math.max(0, Math.min(match.from, v.state.doc.length));
    const to = Math.max(from, Math.min(match.to, v.state.doc.length));
    if (sel.from !== from || sel.to !== to) {
      v.dispatch({ selection: { anchor: from, head: to }, scrollIntoView: true });
    }
  }, [docState.activeMatch, docState.activePane]);

  const savedLines = useMemo(
    () => docState.changeHistoryBaseline ?? document.savedContent.split("\n"),
    [docState.changeHistoryBaseline, document.savedContent],
  );
  const findHighlight: FindHighlightSpec | null = useMemo(
    () =>
      docState.find.open && docState.find.highlightAll && docState.find.query
        ? {
            query: docState.find.query,
            mode: docState.find.mode,
            caseSensitive: docState.find.caseSensitive,
            wholeWord: docState.find.wholeWord,
            dotAll: docState.find.dotAll,
          }
        : null,
    [
      docState.find.open,
      docState.find.highlightAll,
      docState.find.query,
      docState.find.mode,
      docState.find.caseSensitive,
      docState.find.wholeWord,
      docState.find.dotAll,
    ],
  );
  const eolLabel: "LF" | "CRLF" | "CR" = document.eol === "CRLF" || document.eol === "CR" ? document.eol : "LF";
  const symbolConfig = useMemo(
    () => ({
      ...symbols,
      eolLabel,
      showRuler: prefs.showRuler,
      rulerCol: prefs.rulerCol,
      tabSize: 4,
    }),
    [symbols, eolLabel, prefs.showRuler, prefs.rulerCol],
  );
  useNotepadWorkspaceStatus({
    view: embeddedInWorkspace ? workspaceView : undefined,
    docKey,
    path: document.path,
    syntaxMode: docState.syntaxMode,
    metrics,
    encoding: document.encoding,
    bom: document.bom,
    eol: eolLabel,
    dirty: document.dirty,
    readOnly: effectiveReadOnly,
  });
  useNotepadEmbeddedCommands(
    embeddedInWorkspace ? workspaceView : undefined,
    (commandId) => actions.registry.execute(commandId),
  );

  const selectionText = useMemo(() => {
    const v = viewsRef.current[docState.activePane] ?? viewsRef.current[0];
    if (!v || metrics.selChars <= 0) return "";
    return collectSelectedText(v.state) ?? "";
  }, [docState.activePane, metrics.from, metrics.selChars, metrics.to]);

  const handleFolderDrop = async (paths: string[]) => {
    for (const p of paths) {
      try {
        const listed = await notepadListDirTextFiles(p, 20);
        if (listed.totalCandidates > 20 || listed.truncated) {
          setLifecycleModal({
            kind: "folderDrop",
            folder: p,
            totalCandidates: listed.totalCandidates,
            skippedBinary: listed.skippedBinary,
            files: listed.files,
          });
        } else {
          for (const f of listed.files) await viewerTabHost.openFile(f, hostCtx);
        }
      } catch {
        await viewerTabHost.openFile(p, hostCtx);
      }
    }
  };

  // EditorView.observer.win can contain sandboxed Office frames. Keep that
  // object graph out of React's prop inspection and resolve the live pane on click.
  const getPrimaryView = useCallback(() => viewsRef.current[0], []);
  const focusActiveEditor = useCallback(() => {
    const activeView = viewsRef.current[useNotepadStore.getState().docs[docKey]?.activePane ?? 0] ?? viewsRef.current[0];
    activeView?.focus();
  }, [docKey]);

  const hasOpenOverlay = Boolean(
    lifecycleModal || editModal || encodingOpen || toolboxKind || macroModal
    || printOpen || sessionModal || prefsOpen || mapperOpen || aboutOpen || pickerModal || compare,
  );
  const findOpenRef = useRef(docState.find.open);
  findOpenRef.current = docState.find.open;
  const hasOpenOverlayRef = useRef(hasOpenOverlay);
  hasOpenOverlayRef.current = hasOpenOverlay;

  useEffect(() => {
    if (!active || hasOpenOverlayRef.current || findOpenRef.current) return;
    const root = zoomRoot.current;
    const ownerDoc = root?.ownerDocument ?? globalThis.document;
    const win = ownerDoc.defaultView;
    let superseded = false;
    let frameId = 0;
    const onFocusIn = (event: FocusEvent) => {
      if (isNonSupersedingActivationFocusTarget(event.target)) return;
      const editorColumn = root?.querySelector(".np-editor-column");
      if (event.target instanceof Node && editorColumn?.contains(event.target)) return;
      superseded = true;
    };
    ownerDoc.addEventListener("focusin", onFocusIn, true);
    const apply = () => {
      ownerDoc.removeEventListener("focusin", onFocusIn, true);
      if (superseded || hasOpenOverlayRef.current || findOpenRef.current || hasBlockingFocusOverlay(ownerDoc)) return;
      const activeView = viewsRef.current[useNotepadStore.getState().docs[docKey]?.activePane ?? 0] ?? viewsRef.current[0];
      if (activeView && !activeView.hasFocus) activeView.focus();
    };
    if (win?.requestAnimationFrame) frameId = win.requestAnimationFrame(apply);
    else apply();
    return () => {
      ownerDoc.removeEventListener("focusin", onFocusIn, true);
      if (frameId && win?.cancelAnimationFrame) win.cancelAnimationFrame(frameId);
    };
  }, [active, docKey]);

  const handleJumpSearchHit = (hit: NotepadSearchResultHit) => {
    if (hit.docId === docKey || hit.filePath === document.path) {
      actions.jumpToOffset(hit.from, hit.from + hit.matchLength);
      return;
    }
    const targetKey = hit.docId || (hit.filePath ? documentPathKey(hit.filePath) : "");
    if (targetKey) {
      const span = { from: hit.from, to: hit.from + hit.matchLength };
      useNotepadStore.getState().patchDoc(targetKey, {
        activeMatch: span,
        paneSelections: [span, { from: 0, to: 0 }],
      });
    }
    if (hit.filePath) {
      void viewerTabHost.openFile(hit.filePath, hostCtx);
    } else if (hit.docId) {
      viewerTabHost.activateDoc(hit.docId, hostCtx);
    }
  };

  return (
    <div
      className={`np-workbench ${viewMode ? `np-mode-${viewMode}` : ""}`}
      ref={zoomRoot} data-testid="notepad-workbench"
      onKeyDown={(e) => {
        if (e.defaultPrevented || isImeComposing(e.nativeEvent)) return;
        // Design §4.2: every Notepad dialog closes on Esc and returns to the editor.
        if (e.key === "Escape" && !e.ctrlKey && !e.metaKey && !e.altKey) {
          if (pickerModal) { e.preventDefault(); e.stopPropagation(); setPickerModal(null); return; }
          if (lifecycleModal) { e.preventDefault(); e.stopPropagation(); setLifecycleModal(null); return; }
          if (editModal) { e.preventDefault(); e.stopPropagation(); setEditModal(null); return; }
          if (encodingOpen) { e.preventDefault(); e.stopPropagation(); setEncodingOpen(false); return; }
          if (toolboxKind) { e.preventDefault(); e.stopPropagation(); setToolboxKind(null); return; }
          if (macroModal) { e.preventDefault(); e.stopPropagation(); setMacroModal(null); return; }
          if (printOpen) { e.preventDefault(); e.stopPropagation(); setPrintOpen(false); return; }
          if (sessionModal) { e.preventDefault(); e.stopPropagation(); setSessionModal(null); return; }
          if (prefsOpen) { e.preventDefault(); e.stopPropagation(); setPrefsOpen(false); return; }
          if (mapperOpen) { e.preventDefault(); e.stopPropagation(); setMapperOpen(false); return; }
          if (compare) { e.preventDefault(); e.stopPropagation(); useNotepadStore.getState().setCompare(null); return; }
          if (aboutOpen) { e.preventDefault(); e.stopPropagation(); setAboutOpen(false); return; }
          if (viewMode) {
            e.preventDefault();
            e.stopPropagation();
            useNotepadStore.getState().setViewMode("");
            queueMicrotask(focusActiveEditor);
            return;
          }
        }
        const target = e.target as HTMLElement | null;
        if (target?.closest(".np-modal, .np-find-bar") && target.tagName === "INPUT") return;
        const cmd = useNotepadKeymap.getState().findCommandByEvent(e.nativeEvent);
        // Delete is advertised as the Edit > Delete accelerator, but the plain
        // key must stay a native forward-delete inside the editor. The menu item
        // still works through the command registry.
        const plainDelete = e.key === "Delete" && !e.ctrlKey && !e.metaKey && !e.altKey && !e.shiftKey;
        if (cmd && !plainDelete) {
          e.preventDefault();
          e.stopPropagation();
          void actions.registry.execute(cmd);
        }
      }}
      onDragOver={(e) => {
        if (e.dataTransfer?.types?.includes("Files")) {
          e.preventDefault();
        }
      }}
      onDrop={(e) => {
        const dropped = Array.from(e.dataTransfer?.files ?? []).map((f) => (f as File & { path?: string }).path).filter((p): p is string => Boolean(p));
        if (dropped.length > 0) {
          e.preventDefault();
          void handleFolderDrop(dropped);
        }
      }}
    >
      {viewMode && (
        <button
          type="button"
          className="np-exit-view-mode"
          data-testid="notepad-exit-view-mode"
          onClick={() => {
            useNotepadStore.getState().setViewMode("");
            queueMicrotask(focusActiveEditor);
          }}
        >
          {label("退出当前视图 (Esc)", "Exit View Mode (Esc)")}
        </button>
      )}
      <FloatingPanels
        activeDocKey={docKey}
        content={document.content}
        getPrimaryView={getPrimaryView}
        onInsertChar={(ch) => void actions.sessionAndMacroHelpers.insertChar(ch)}
        onSelectDoc={(doc) => viewerTabHost.activateDoc(doc.docKey, { host: doc.host, workspaceId: doc.workspaceId })}
        onCloseDoc={(doc) => viewerTabHost.closeDoc(doc.docKey, { host: doc.host, workspaceId: doc.workspaceId })}
        onJumpHit={handleJumpSearchHit}
      />
      <NotepadCommandRow
        docKey={docKey}
        docState={docState}
        document={document}
        effectiveReadOnly={effectiveReadOnly}
        hostCtx={hostCtx}
        embeddedInWorkspace={embeddedInWorkspace}
        onCommand={(id) => void actions.registry.execute(id)}
        onRunSavedMacro={(name) => {
          const saved = useNotepadStore.getState().macro.saved.find((m) => m.name === name);
          if (saved) void actions.sessionAndMacroHelpers.runSavedMacro(saved);
        }}
      />
      <NotepadJsonBar
        path={document.path}
        syntaxMode={docState.syntaxMode}
        content={document.content}
        revision={wsBridge.revision}
        readOnly={effectiveReadOnly}
        onFormatJson={wsBridge.handleFormatJson}
        onJumpDiagnostic={wsBridge.handleJumpDiagnostic}
        onSwitchToCode={onSwitchToCode}
        switchToCodeDisabledReason={switchToCodeDisabledReason}
      />

      {document.large && !docState.largeEditConfirmed && (
        <NotepadLargeFileBanner document={document} docKey={docKey} onError={onError} />
      )}

      <FindReplaceBar
        find={docState.find}
        statusText={findStatus}
        searchingFiles={searchingFiles}
        onPatch={(patch) => useNotepadStore.getState().patchFind(docKey, patch)}
        onFindNext={actions.searchActions.findNext}
        onFindPrev={actions.searchActions.findPrev}
        onIncrementalSearch={actions.searchActions.incrementalSearch}
        onCount={actions.searchActions.count}
        onFindAllCurrent={actions.searchActions.findAllCurrent}
        onFindAllOpen={actions.searchActions.findAllOpen}
        onReplaceOne={actions.searchActions.replaceOne}
        onReplaceAll={actions.searchActions.replaceAll}
        onReplaceAllOpen={actions.searchActions.replaceAllOpen}
        onFindInFiles={() => void actions.searchActions.findInFiles()}
        onCancelFindInFiles={actions.searchActions.cancelFindInFiles}
        onReplaceInFiles={() => void actions.searchActions.replaceInFiles()}
        onMarkAll={actions.searchActions.markAll}
        onClearMarks={() => useNotepadStore.getState().clearMarks(docKey)}
        onCopyMarked={() => {
          const txt = extractMarkedMatchesText(document.content, docState.marks);
          void writeText(txt).catch((error: unknown) => onError(String(error)));
          setFindStatus(
            txt
              ? label(`已复制 ${txt.split("\n").length} 条标记文本。`, `Copied ${txt.split("\n").length} marked match(es).`)
              : label("暂无标记匹配可复制。", "No marked text to copy."),
          );
        }}
        onClose={() => {
          useNotepadStore.getState().patchFind(docKey, { open: false });
          queueMicrotask(focusActiveEditor);
        }}
      />

      <div className="np-main-area">
        <div className="np-editor-column">
          <NotepadSplitPanes syntaxPath={syntaxPath(document.path, docState.syntaxMode)}
            split={docState.split}
            orient={docState.orient}
            syncScroll={docState.syncScrollV || docState.syncScrollH}
            syncScrollV={docState.syncScrollV}
            syncScrollH={docState.syncScrollH}
            activePane={docState.activePane}
            content={document.content}
            savedLines={savedLines}
            readOnly={effectiveReadOnly}
            wrap={prefs.wrap}
            showLineNumbers={prefs.showLineNumbers}
            fontSizes={zoom.sizes}
            insertMode={insertMode}
            virtualSpace={virtualSpace}
            showChangeHistory={prefs.showChangeHistory}
            symbols={symbolConfig}
            bookmarks={docState.bookmarks}
            marks={docState.marks}
            activeMatch={docState.activeMatch}
            findHighlight={findHighlight}
            historyResetNonce={docState.changeHistoryResetNonce}
            paneSelections={docState.paneSelections}
            paneScrolls={docState.paneScrolls}
            onChange={(nextText) => useDocumentStore.getState().edit(document.path, nextText)}
            onUserTextInsert={(text) => {
              if (useNotepadStore.getState().macro.recording) {
                actions.registry.recordTextInsert(text);
              }
            }}
            onScrollPosition={(pane, top, left) => {
              const cur = useNotepadStore.getState().docs[docKey];
              if (!cur) return;
              const prev = cur.paneScrolls[pane];
              const roundedTop = Math.round(top);
              const roundedLeft = Math.round(left);
              if (prev.top === roundedTop && prev.left === roundedLeft) return;
              const nextScrolls: [{ top: number; left: number }, { top: number; left: number }] = [
                cur.paneScrolls[0],
                cur.paneScrolls[1],
              ];
              nextScrolls[pane] = { top: roundedTop, left: roundedLeft };
              useNotepadStore.getState().patchDoc(docKey, { paneScrolls: nextScrolls });
            }}
            onCursorMetrics={(pane, nextMetrics) => {
              setMetrics(nextMetrics);
              onCursorChange({ line: nextMetrics.line, column: nextMetrics.column });
              const cur = useNotepadStore.getState().docs[docKey];
              if (cur) {
                const prev = cur.paneSelections[pane];
                if (prev.from !== nextMetrics.from || prev.to !== nextMetrics.to) {
                  const nextSels: [{ from: number; to: number }, { from: number; to: number }] = [
                    cur.paneSelections[0],
                    cur.paneSelections[1],
                  ];
                  nextSels[pane] = { from: nextMetrics.from, to: nextMetrics.to };
                  useNotepadStore.getState().patchDoc(docKey, { paneSelections: nextSels });
                }
              }
            }}
            onToggleBookmark={(ln0) => useNotepadStore.getState().toggleBookmark(docKey, ln0)}
            onToggleInsertMode={(ins) => useNotepadStore.getState().setInsertMode(ins)}
            onFocusPane={(pane) => useNotepadStore.getState().patchDoc(docKey, { activePane: pane })}
            onViewsChanged={(views) => { viewsRef.current = views; }}
            onContextMenuRequest={(request) => {
              if (request.paneIndex !== docState.activePane) {
                useNotepadStore.getState().patchDoc(docKey, { activePane: request.paneIndex });
              }
              setContextMenuRequest(request);
            }}
          />
          <PanelDockView
            side="bottom"
            activeDocKey={docKey}
            content={document.content}
            getPrimaryView={getPrimaryView}
            onInsertChar={(ch) => void actions.sessionAndMacroHelpers.insertChar(ch)}
            onSelectDoc={(doc) => viewerTabHost.activateDoc(doc.docKey, { host: doc.host, workspaceId: doc.workspaceId })}
            onCloseDoc={(doc) => viewerTabHost.closeDoc(doc.docKey, { host: doc.host, workspaceId: doc.workspaceId })}
            onJumpHit={handleJumpSearchHit}
          />
        </div>

        <PanelDockView
          side="right"
          activeDocKey={docKey}
          content={document.content}
          getPrimaryView={getPrimaryView}
          onInsertChar={(ch) => void actions.sessionAndMacroHelpers.insertChar(ch)}
          onSelectDoc={(doc) => viewerTabHost.activateDoc(doc.docKey, { host: doc.host, workspaceId: doc.workspaceId })}
          onCloseDoc={(doc) => viewerTabHost.closeDoc(doc.docKey, { host: doc.host, workspaceId: doc.workspaceId })}
          onJumpHit={handleJumpSearchHit}
        />
      </div>

      {ui.statusbar && !embeddedInWorkspace && (
        <NotepadStatusBar
          length={document.content.length}
          lines={document.content.split("\n").length}
          cursorLine={metrics.line}
          cursorColumn={metrics.column}
          selChars={metrics.selChars}
          selLines={metrics.selLines}
          eol={eolLabel}
          encoding={document.encoding}
          bom={document.bom}
          insertMode={insertMode}
          readOnly={effectiveReadOnly}
          readOnlyLocked={Boolean(document.readOnlyReason) || (document.large && !docState.largeEditConfirmed)}
          remote={Boolean(document.readOnlyReason)}
          recording={macro.recording}
          backupIntervalSec={prefs.backupSec}
          lastBackupAt={docState.lastBackupAt}
          zoomPct={zoom.percent}
          backupState={docState.backupState ?? "idle"}
          onCycleEol={() => void actions.sessionAndMacroHelpers.cycleEol()}
          onOpenEncoding={() => setEncodingOpen(true)}
          onToggleInsertMode={() => useNotepadStore.getState().setInsertMode(!useNotepadStore.getState().insertMode)}
          onToggleReadonly={() => void actions.registry.execute("file.toggleReadonly")}
          onResetZoom={() => zoom.change("reset")}
        />
      )}

      <NotepadDialogsHost
        document={document}
        docState={docState}
        hostCtx={hostCtx}
        effectiveReadOnly={effectiveReadOnly}
        selectionText={selectionText}
        currentLine={metrics.line}
        currentOffset={metrics.offset}
        lifecycleModal={lifecycleModal}
        setLifecycleModal={setLifecycleModal}
        editModal={editModal}
        setEditModal={setEditModal}
        encodingOpen={encodingOpen}
        setEncodingOpen={setEncodingOpen}
        toolboxKind={toolboxKind}
        setToolboxKind={setToolboxKind}
        macroModal={macroModal}
        setMacroModal={setMacroModal}
        printOpen={printOpen}
        setPrintOpen={setPrintOpen}
        sessionModal={sessionModal}
        setSessionModal={setSessionModal}
        prefsOpen={prefsOpen}
        setPrefsOpen={setPrefsOpen}
        mapperOpen={mapperOpen}
        setMapperOpen={setMapperOpen}
        pickerModal={pickerModal}
        setPickerModal={setPickerModal}
        aboutOpen={aboutOpen}
        setAboutOpen={setAboutOpen}
        compare={compare}
        tamperInfo={tamperInfo}
        savedMacros={macro.saved}
        onError={onError}
        onSaveAs={actions.handleSaveAs}
        onRename={actions.handleRename}
        onTrash={actions.handleTrash}
        onElevatedSave={actions.handleElevatedSave}
        onGoTo={(mode, val) => {
          const v = viewsRef.current[docState.activePane] ?? viewsRef.current[0];
          if (!v) return;
          if (mode === "line") {
            const ln = Math.max(1, Math.min(val, v.state.doc.lines));
            actions.jumpToOffset(v.state.doc.line(ln).from);
          } else {
            actions.jumpToOffset(Math.max(0, Math.min(val, v.state.doc.length)));
          }
        }}
        onApplyColumn={actions.applyColumnSpec}
        onApplyToolboxText={(nextText, onlySel) => {
          if (!effectiveReadOnly) actions.replaceViewSelection(viewsRef.current[0], nextText, onlySel);
        }}
        onSaveNamedMacro={actions.sessionAndMacroHelpers.saveNamedMacro}
        onRunMultiMacro={actions.sessionAndMacroHelpers.runMulti}
        onDeleteMacro={actions.sessionAndMacroHelpers.deleteMacro}
        onRenameMacro={actions.sessionAndMacroHelpers.renameMacro}
        onRunSavedMacro={actions.sessionAndMacroHelpers.runSavedMacro}
        onSaveSession={actions.sessionAndMacroHelpers.saveSession}
        onLoadSession={actions.sessionAndMacroHelpers.loadSession}
        onPasteSpecial={(text, kind) => {
          const view = viewsRef.current[docState.activePane] ?? viewsRef.current[0];
          if (!view) return;
          const value = kind === "binary" ? text : text.replace(/\0/g, "");
          view.dispatch(view.state.replaceSelection(value));
        }}
        onInsertText={actions.sessionAndMacroHelpers.insertChar}
        onReturnFocus={focusActiveEditor}
      />

      <NotepadContextMenu
        request={contextMenuRequest}
        readOnly={effectiveReadOnly}
        hasSelection={metrics.selChars > 0}
        onCommand={(commandId) => void actions.registry.execute(commandId)}
        onClose={() => setContextMenuRequest(null)}
      />
    </div>
  );
}
