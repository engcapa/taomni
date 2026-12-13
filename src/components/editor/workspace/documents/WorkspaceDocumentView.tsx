import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AlertCircle, ExternalLink, FolderOpen } from "lucide-react";
import { openExplorer } from "../../../../lib/explorer/openExplorer";
import { workspaceDocumentSessions } from "../../../../lib/openFile/documentSessions";
import type { WorkspaceSplitDirection } from "../../../../lib/openFile/editorRouting";
import { parentPath, sftpOpenPath } from "../../../../lib/sftp";
import { pickOwnerGroup } from "../../../../stores/codeWorkspace/entryGroups";
import {
  selectCodeWorkspaceUi,
  useCodeWorkspaceStore,
  type WorkspaceGroupEntry,
} from "../../../../stores/codeWorkspaceStore";
import { useDocumentStore } from "../../../../stores/documentStore";
import type { FileViewerTabInfo } from "../../../../types";
import { ViewerContent } from "../../../viewer/ViewerShell";
import { useViewerLabels } from "../../../viewer/viewerLabels";
import { consumeWorkspaceEntryPendingLocation } from "./workspaceOpenService";
import { workspaceEditorSwitchBlockReason } from "./workspaceEditorSwitch";

export interface WorkspaceDocumentViewProps {
  entry: WorkspaceGroupEntry;
  groupId: string;
  viewId: string;
  workspaceInstanceId: string;
  workspaceId?: string;
  visible: boolean;
  isActiveGroup: boolean;
  onActivateGroup?: () => void;
  onSwitchToCode?: () => void;
  onDelegateSplit?: (direction: WorkspaceSplitDirection) => void;
}

function buildViewerTabInfo(entry: WorkspaceGroupEntry): FileViewerTabInfo {
  const mode: FileViewerTabInfo["mode"] = entry.editor === "notepad"
    ? "notepad"
    : "taomni";
  const kind: FileViewerTabInfo["kind"] = entry.editor === "notepad"
    ? "text"
    : entry.editor === "markdown"
      ? "markdown"
      : entry.editor === "html"
        ? "html"
        : entry.editor === "image"
          ? (entry.fileKind === "svg" ? "svg" : "image")
          : entry.editor === "archive"
            ? "archive"
            : entry.editor === "module"
              ? (entry.fileKind === "pdf" ? "pdf" : "document")
              : "text";

  return {
    path: entry.path,
    originalPath: entry.path,
    kind,
    mode,
    readOnlyReason: entry.readOnlyReason,
    source: entry.source ?? "local",
    title: entry.title,
  };
}

/**
 * Renders a non-code shared document view (Tao Notepad, Markdown, TaOffice,
 * Table, HTML, Image, Archive) inside a Code Workspace mixed editor group (§3.3).
 */
export function WorkspaceDocumentView({
  entry,
  groupId,
  viewId,
  workspaceInstanceId,
  workspaceId,
  visible,
  isActiveGroup,
  onActivateGroup,
  onSwitchToCode,
  onDelegateSplit,
}: WorkspaceDocumentViewProps) {
  // Keep visited views mounted until close. A background restore must not
  // load every shared editor, request leases or move focus on startup.
  const [visited, setVisited] = useState(visible);
  useEffect(() => {
    if (visible) setVisited(true);
  }, [visible]);
  const label = useViewerLabels();
  const [pdfSurface, setPdfSurface] = useState<HTMLDivElement | null>(null);
  const viewer = useMemo(() => buildViewerTabInfo(entry), [entry]);
  const doc = useDocumentStore((state) => state.documents[entry.docKey]);
  const containerRef = useRef<HTMLDivElement>(null);
  const workspaceView = useMemo(
    () => ({ workspaceInstanceId, groupId, viewId }),
    [workspaceInstanceId, groupId, viewId],
  );

  const handleLocateOriginalView = useCallback(() => {
    const store = useCodeWorkspaceStore.getState();
    const ui = selectCodeWorkspaceUi(store, workspaceInstanceId);
    const ownerGroupId = pickOwnerGroup(ui, entry.entryKey, entry.docKey, groupId);
    if (ownerGroupId) {
      store.setLeafActiveTab(workspaceInstanceId, ownerGroupId, entry.entryKey);
      store.setActiveEditorGroup(workspaceInstanceId, ownerGroupId);
    }
  }, [entry.entryKey, entry.docKey, groupId, workspaceInstanceId]);

  const handleRevealApplied = useCallback((seq: number | undefined) => {
    consumeWorkspaceEntryPendingLocation(workspaceInstanceId, entry.entryKey, seq);
  }, [entry.entryKey, workspaceInstanceId]);

  // Recomputed with the document so read-only / large-file changes update the reason.
  const switchToCodeDisabledReason = onSwitchToCode && entry.editor === "notepad"
    ? workspaceEditorSwitchBlockReason(workspaceInstanceId, entry, "code")
    : undefined;

  useEffect(() => {
    const session = workspaceDocumentSessions.claim({
      docKey: entry.docKey,
      path: entry.path,
      editor: entry.editor,
      providerSlug: entry.providerSlug,
      readOnlyReason: entry.readOnlyReason,
      dirty: Boolean(doc?.dirty),
    });
    session.attachView({
      viewId,
      groupId,
      writable: !entry.readOnlyReason && !entry.unsupportedBinary,
    });
    return () => {
      session.detachView(viewId);
    };
  }, [entry.docKey, entry.path, entry.editor, entry.providerSlug, entry.readOnlyReason, entry.unsupportedBinary, groupId, viewId]);

  useEffect(() => {
    const session = workspaceDocumentSessions.get(entry.docKey);
    if (!session || !doc) return;
    if (doc.dirty && !session.getSnapshot().dirty) {
      session.markEdited();
    } else if (!doc.dirty && session.getSnapshot().dirty) {
      session.markClean();
    }
  }, [entry.docKey, doc?.dirty]);

  if (!visible && !visited) return null;
  if (entry.unsupportedBinary) {
    return (
      <div
        ref={containerRef}
        data-testid="workspace-editor-view"
        data-group-id={groupId}
        data-view-id={viewId}
        data-editor-kind={entry.editor}
        data-doc-key={entry.docKey}
        data-active-group={isActiveGroup || undefined}
        onMouseDown={onActivateGroup}
        className="flex h-full min-h-0 flex-col items-center justify-center gap-3 p-6 text-center text-ui-body text-[var(--taomni-code-muted)]"
      >
        <AlertCircle className="h-6 w-6 text-ui-warning" />
        <div className="font-medium text-[var(--taomni-code-text)]">{entry.title}</div>
        <p className="max-w-md text-ui-small">
          {entry.readOnlyReason ?? label("无法识别的二进制文件，禁止送入可写文本编辑器。", "Unsupported binary file cannot be opened in a writable text editor.")}
        </p>
        <div className="flex items-center gap-2">
          <button
            type="button"
            className="taomni-btn"
            data-testid="workspace-binary-open-system"
            onClick={() => { void sftpOpenPath(entry.path); }}
          >
            <ExternalLink className="h-3.5 w-3.5" />
            {label("用系统应用打开", "Open with System App")}
          </button>
          <button
            type="button"
            className="taomni-btn"
            data-testid="workspace-binary-reveal-explorer"
            onClick={() => { void openExplorer(parentPath(entry.path), { workspaceId }); }}
          >
            <FolderOpen className="h-3.5 w-3.5" />
            {label("在 Explorer 中显示", "Show in Explorer")}
          </button>
        </div>
      </div>
    );
  }

  const isPdfModule = entry.editor === "module" && entry.fileKind === "pdf";

  return (
    <div
      ref={containerRef}
      data-testid="workspace-editor-view"
      data-group-id={groupId}
      data-view-id={viewId}
      data-editor-kind={entry.editor}
      data-doc-key={entry.docKey}
      data-active-group={isActiveGroup || undefined}
      onMouseDown={onActivateGroup}
      className="relative flex h-full min-h-0 w-full flex-col overflow-hidden"
    >
      <div className="relative flex min-h-0 flex-1 flex-col overflow-hidden">
        <div className={isPdfModule ? "file-workspace-pane absolute inset-0" : "flex min-h-0 flex-1 flex-col"}>
          <ViewerContent
            viewer={viewer}
            active={visible && isActiveGroup}
            visible={visible}
            workspaceId={workspaceId}
            pdfSurface={isPdfModule ? pdfSurface : undefined}
            embedded
            embeddedInWorkspace
            workspaceView={workspaceView}
            revealLocation={visible && isActiveGroup ? entry.pendingLocation : undefined}
            onRevealApplied={handleRevealApplied}
            onSwitchToCode={onSwitchToCode}
            switchToCodeDisabledReason={switchToCodeDisabledReason}
            onDelegateSplit={onDelegateSplit}
            onLocateOriginalView={handleLocateOriginalView}
          />
        </div>
        {isPdfModule && (
          <div
            ref={setPdfSurface}
            data-testid="workspace-pdf-group-surface"
            data-group-id={groupId}
            className="pdf-workspace-surface pointer-events-none relative min-h-0 flex-1 empty:hidden"
          />
        )}
      </div>
    </div>
  );
}
