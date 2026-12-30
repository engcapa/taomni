import { entryProtected } from "./entryProtection";
import { explorerCanonicalPath } from "../../../../lib/explorer";
import { classifyFile, fileExtension } from "../../../../lib/openFile/classifyFile";
import { workspaceDocumentSessions } from "../../../../lib/openFile/documentSessions";
import {
  captureGroupOpenScope,
  isGroupOpenSequenceCurrent,
  nextGroupOpenSequence,
  resolveEditor,
  type Location,
  type OpenOutcome,
  type WorkspaceOpenRequest,
} from "../../../../lib/openFile/editorRouting";
import { documentPathKey } from "../../../../lib/openFile/pathIdentity";
import { useFileOpenPreferences } from "../../../../lib/openFile/preferences";
import { isProjectXml } from "../../../../lib/openFile/projectXml";
import { useAppStore } from "../../../../stores/appStore";
import {
  selectCodeWorkspaceUi,
  useCodeWorkspaceStore,
  type EditorGroupId,
  type WorkspaceGroupEntry,
} from "../../../../stores/codeWorkspaceStore";
import { useDocumentStore } from "../../../../stores/documentStore";
import { readViewerDrafts } from "../../../../stores/viewerDrafts";
import { useWorkspacePlatformStore } from "../../../../stores/workspacePlatformStore";
import type { CodeWorkspaceFileRef, CodeWorkspaceRootInfo } from "../../../../types";
import {
  absoluteWorkspacePath,
  basename,
  fileKey,
  looseIdForPath,
  relativePathWithinRoot,
} from "../codeWorkspaceModel";
import { findLeafNode, getAllLeafNodes } from "../recursiveLayoutTree";
import type { WorkspaceTabPolicyV3 } from "../workspaceTabPolicy";
import { openOfflineHtml } from "../../../../lib/openFile/offlineHtml";

export interface WorkspaceCodeFileOpener {
  openCodeFile: (
    ref: CodeWorkspaceFileRef,
    options: {
      groupId?: EditorGroupId;
      preview?: boolean;
      activate?: boolean;
      restoring?: boolean;
      isCurrent?: () => boolean;
      /** Commit the first document claim in the same turn as its ready, loading or error tab. */
      beforeGroupPublish?: () => void;
      /** An already visible read may finish without winning selection again. */
      canFinishPublishedRead?: () => boolean;
    },
  ) => Promise<{ canonicalFileKey: string; groupId: string; error: string | null } | null>;
  revealCodeLocation?: (fileKeyValue: string, location: Extract<Location, { kind: "text" }>, focus: boolean) => void;
  getRoots: () => CodeWorkspaceRootInfo[];
  getTabPolicy?: () => WorkspaceTabPolicyV3 | undefined;
  closeCodeFile?: (key: string, groupId?: EditorGroupId, options?: { discard?: boolean }) => Promise<void>;
  saveCodeFile?: (key: string) => Promise<void>;
  onActivateFile?: (ref: CodeWorkspaceFileRef) => void;
}

function makeViewId(entryKey: string): string {
  const suffix = typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
    ? crypto.randomUUID().slice(0, 8)
    : Math.random().toString(36).slice(2, 10);
  return `view:${entryKey}:${suffix}`;
}

export function ensureEntryViewId(
  entry: WorkspaceGroupEntry | undefined,
  entryKey: string,
  groupId: string,
): string {
  return entry?.viewIdByGroup?.[groupId] ?? makeViewId(entryKey);
}

function resolveRefAndPath(
  target: WorkspaceOpenRequest["target"],
  roots: readonly CodeWorkspaceRootInfo[],
): { ref: CodeWorkspaceFileRef; rawPath: string; subtitle: string } | { error: string } {
  if (target.kind === "root") {
    const root = roots.find((item) => item.id === target.rootId);
    if (!root) {
      return { error: `Workspace root folder not found (${target.rootId})` };
    }
    const rawPath = absoluteWorkspacePath(root, target.path);
    return { ref: target, rawPath, subtitle: target.path };
  }
  if (target.kind === "loose") {
    return { ref: target, rawPath: target.path, subtitle: target.path };
  }
  const absPath = target.path;
  for (const root of roots) {
    const rel = relativePathWithinRoot(root.path, absPath);
    if (rel !== null) {
      return {
        ref: { kind: "root", rootId: root.id, path: rel },
        rawPath: absPath,
        subtitle: rel,
      };
    }
  }
  return {
    ref: { kind: "loose", id: looseIdForPath(absPath), path: absPath },
    rawPath: absPath,
    subtitle: absPath,
  };
}

function canonicalizeRefAgainstRoots(
  canonicalPath: string,
  fallbackRef: CodeWorkspaceFileRef,
  roots: readonly CodeWorkspaceRootInfo[],
): { ref: CodeWorkspaceFileRef; subtitle: string } {
  for (const root of roots) {
    const rel = relativePathWithinRoot(root.path, canonicalPath);
    if (rel !== null) {
      return {
        ref: { kind: "root", rootId: root.id, path: rel },
        subtitle: rel,
      };
    }
  }
  if (fallbackRef.kind === "root") {
    return { ref: fallbackRef, subtitle: fallbackRef.path };
  }
  return {
    ref: { kind: "loose", id: looseIdForPath(canonicalPath), path: canonicalPath },
    subtitle: canonicalPath,
  };
}

function findExistingEntryByDocKey(
  entries: Record<string, WorkspaceGroupEntry>,
  docKey: string,
): WorkspaceGroupEntry | undefined {
  for (const entry of Object.values(entries)) {
    if (entry.docKey === docKey) return entry;
  }
  return undefined;
}

function resolveTargetGroupId(
  workspaceInstanceId: string,
  requestedGroupId: string | undefined,
): EditorGroupId {
  const ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), workspaceInstanceId);
  if (requestedGroupId && findLeafNode(ui.layoutTreeV2, requestedGroupId)) {
    return requestedGroupId;
  }
  if (findLeafNode(ui.layoutTreeV2, ui.activeEditorGroupId)) {
    return ui.activeEditorGroupId;
  }
  return getAllLeafNodes(ui.layoutTreeV2)[0]?.id ?? "primary";
}

function isPreviewEligibleForReplacement(
  workspaceInstanceId: string,
  previewKey: string | null,
  pinnedKeys: readonly string[],
): boolean {
  if (!previewKey || pinnedKeys.includes(previewKey)) return false;
  const ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), workspaceInstanceId);
  return !entryProtected(ui, previewKey);
}

/**
 * Create the unified workspace document opener for a workspace instance (§2, §3.2).
 * Can run both inside a mounted CodeWorkspace (with `adapter.openCodeFile`) and
 * headlessly as a store-backed fallback when a platform workspace is not yet mounted.
 */
export function createWorkspaceDocumentOpener(
  adapter?: WorkspaceCodeFileOpener,
) {
  return async (request: WorkspaceOpenRequest): Promise<OpenOutcome> => {
    if (request.signal?.aborted) {
      return { kind: "cancelled" };
    }

    const platformStore = useWorkspacePlatformStore.getState();
    const workspace = platformStore.getWorkspace(request.workspaceId);
    if (!workspace && !adapter) {
      return {
        kind: "failed",
        code: "workspace_unavailable",
        detail: "Workspace closed or unavailable",
        retryable: false,
      };
    }
    if (request.workspaceId && !workspace) {
      return {
        kind: "failed",
        code: "workspace_unavailable",
        detail: "Workspace closed or unavailable",
        retryable: false,
      };
    }

    const roots: readonly CodeWorkspaceRootInfo[] = adapter?.getRoots()
      ?? (workspace?.rootFolders.map((folder) => ({
        id: folder.id,
        name: folder.name,
        path: folder.path,
        kind: "folder" as const,
      })) ?? []);

    const resolvedTarget = resolveRefAndPath(request.target, roots);
    if ("error" in resolvedTarget) {
      return {
        kind: "failed",
        code: "root_not_found",
        detail: resolvedTarget.error,
        retryable: false,
      };
    }

    const restoring = request.origin === "restore";
    // Reserve the user's selection before resolving the path. This reads
    // the target group without creating an editor or claiming a document.
    const initialGroupId = resolveTargetGroupId(request.workspaceInstanceId, request.groupId);
    const sequence = !restoring
      ? nextGroupOpenSequence(request.workspaceInstanceId, initialGroupId)
      : null;
    const liveReadScope = sequence === null ? null : captureGroupOpenScope(request.workspaceInstanceId, initialGroupId);
    // Probe validity before creating any workspace instance or layout entry:
    // an HTML open must never leave a half-initialised workspace behind.
    const isRequestCurrent = (): boolean => {
      if (request.signal?.aborted) return false;
      if (request.workspaceId && !useWorkspacePlatformStore.getState().getWorkspace(request.workspaceId)) {
        return false;
      }
      if (sequence !== null
        && !isGroupOpenSequenceCurrent(request.workspaceInstanceId, initialGroupId, sequence)) return false;
      return request.isCurrent?.() !== false;
    };

    let canonicalPath = resolvedTarget.rawPath;
    try {
      canonicalPath = await explorerCanonicalPath(resolvedTarget.rawPath);
    } catch {
      /* Missing files remain openable so viewers can render recoverable error states. */
    }
    if (!isRequestCurrent()) {
      return request.signal?.aborted ? { kind: "cancelled" } : { kind: "stale" };
    }

    const docKey = documentPathKey(canonicalPath);
    const canonicalRefInfo = canonicalizeRefAgainstRoots(canonicalPath, resolvedTarget.ref, roots);
    const currentUiBeforeProbe = selectCodeWorkspaceUi(
      useCodeWorkspaceStore.getState(),
      request.workspaceInstanceId,
    );
    const existingByDoc = findExistingEntryByDocKey(currentUiBeforeProbe.workspaceEntries, docKey);
    const ref = existingByDoc?.ref ?? canonicalRefInfo.ref;
    const entryKey = existingByDoc?.entryKey ?? fileKey(ref);

    const extension = fileExtension(canonicalPath);
    let projectXml = false;
    if (extension === "xml") {
      try {
        projectXml = await isProjectXml(canonicalPath);
      } catch {
        projectXml = false;
      }
      if (!isRequestCurrent()) {
        return request.signal?.aborted ? { kind: "cancelled" } : { kind: "stale" };
      }
    }

    const hasDirtyTextDraft = Boolean(
      useDocumentStore.getState().documents[docKey]?.dirty
      || readViewerDrafts()[docKey],
    );
    const legacyChoice = restoring && !existingByDoc
      ? workspace?.openTabs.find((tab) => tab.editorFile && fileKey(tab.editorFile) === entryKey)?.preferredEditor
      : undefined;
    const existingSession = workspaceDocumentSessions.get(docKey);
    const sessionEditor = existingByDoc?.explicitEditor ?? existingSession?.getSnapshot().editor;
    const association = useFileOpenPreferences.getState().associations[extension];
    const associatedEditor = association === "workspace" ? "code"
      : association === "notepad" ? "notepad" : undefined;
    const resolved = resolveEditor({
      path: canonicalPath,
      explicitEditor: request.editor ?? legacyChoice,
      sessionEditor: request.editor ? undefined : sessionEditor ?? (hasDirtyTextDraft ? undefined : associatedEditor),
      hasDirtyTextDraft,
      isProjectXml: projectXml,
      readOnlyReason: existingByDoc?.readOnlyReason ?? request.readOnlyReason,
      fileKind: classifyFile(canonicalPath),
    });

    // A restore only publishes a pending reference. Explicit opens share
    // Core's document owner before any editor, split or session is claimed.
    if (resolved.editor === "html") {
      if (restoring) return { kind: "stale" };
      const source = request.source ?? existingByDoc?.source ?? "local";
      const readOnlyReason = resolved.readOnlyReason ?? request.readOnlyReason;
      const outcome = await openOfflineHtml({
        documentKey: docKey,
        path: canonicalPath,
        originalPath: resolvedTarget.rawPath,
        source,
        readOnlyReason,
        workspaceId: request.workspaceId,
        signal: request.signal,
        stillCurrent: isRequestCurrent,
      });
      if (outcome.kind === "opened" || outcome.kind === "reused") {
        return {
          kind: "html-preview",
          docKey,
          ownerId: outcome.ownerId,
          previewRef: outcome.previewRef,
          recentPath: !readOnlyReason && outcome.source === "local" ? outcome.path : undefined,
          disposition: outcome.disposition,
        };
      }
      if (outcome.kind === "failed") {
        return { kind: "failed", code: outcome.code, detail: outcome.detail, retryable: outcome.retryable };
      }
      return outcome.kind === "cancelled" ? { kind: "cancelled" } : { kind: "stale" };
    }

    const store = useCodeWorkspaceStore.getState();
    store.ensureInstance(request.workspaceInstanceId);
    const isStillValid = (): boolean => {
      if (!isRequestCurrent()) return false;
      const current = useCodeWorkspaceStore.getState().byInstanceId[request.workspaceInstanceId];
      return !!current && !!findLeafNode(current.layoutTreeV2, initialGroupId);
    };
    if (!isStillValid()) {
      return request.signal?.aborted ? { kind: "cancelled" } : { kind: "stale" };
    }

    if (request.editor && resolved.editor !== request.editor) {
      return {
        kind: "failed",
        code: "editor_unsupported",
        detail: `Cannot open ${basename(canonicalPath)} with ${request.editor}`,
        retryable: false,
      };
    }

    // Re-read latest layout state after async checks.
    const latestStore = useCodeWorkspaceStore.getState();
    const ui = selectCodeWorkspaceUi(latestStore, request.workspaceInstanceId);
    let targetGroupId = initialGroupId;
    let reused = false;

    if (request.split) {
      latestStore.splitLayoutLeafDirection(request.workspaceInstanceId, targetGroupId, request.split);
      const afterSplit = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), request.workspaceInstanceId);
      targetGroupId = afterSplit.activeEditorGroupId;
    } else if (!request.groupId) {
      // §2.2: reuse existing view in active group first, then any group in the workspace.
      const activeGroup = ui.editorGroups[targetGroupId];
      if (activeGroup?.openOrder.includes(entryKey)) {
        reused = true;
      } else {
        const existingLeaf = getAllLeafNodes(ui.layoutTreeV2).find((leaf) => leaf.openFileKeys.includes(entryKey));
        if (existingLeaf) {
          targetGroupId = existingLeaf.id;
          reused = true;
        }
      }
    } else if (ui.editorGroups[targetGroupId]?.openOrder.includes(entryKey)) {
      reused = true;
    }

    const viewId = ensureEntryViewId(existingByDoc, entryKey, targetGroupId);
    const entry: WorkspaceGroupEntry = {
      entryKey,
      ref,
      path: canonicalPath,
      docKey,
      title: basename(canonicalPath),
      subtitle: existingByDoc?.subtitle ?? canonicalRefInfo.subtitle,
      editor: resolved.editor,
      explicitEditor: request.editor ?? existingByDoc?.explicitEditor ?? (resolved.editor === legacyChoice ? legacyChoice : undefined),
      providerSlug: resolved.providerSlug,
      providerUnavailableReason: resolved.providerUnavailableReason,
      readOnlyReason: resolved.readOnlyReason,
      source: request.source ?? existingByDoc?.source ?? "local",
      fileKind: resolved.fileKind,
      unsupportedBinary: resolved.unsupportedBinary,
      viewIdByGroup: {
        ...(existingByDoc?.viewIdByGroup ?? {}),
        [targetGroupId]: viewId,
      },
      pendingLocation: request.location
        ? { ...request.location, seq: nextRevealSequence() }
        : existingByDoc?.pendingLocation,
    };
    const switchingToCode = resolved.editor === "code" && existingByDoc && existingByDoc.editor !== "code" && adapter;
    // A read can be superseded before its first tab exists. An eager claim
    // would force later HTML opens into Code even after the read was cancelled.
    const firstCodeRead = resolved.editor === "code" && adapter && !existingByDoc && !existingSession;
    let published = false;
    let claimed: ReturnType<typeof workspaceDocumentSessions.get>;
    const publishEntry = () => {
      if (published) return;
      published = true;
      useCodeWorkspaceStore.getState().upsertWorkspaceEntry(request.workspaceInstanceId, entry);
      const session = workspaceDocumentSessions.claim({
        docKey,
        path: canonicalPath,
        editor: resolved.editor,
        providerSlug: resolved.providerSlug,
        readOnlyReason: resolved.readOnlyReason,
      });
      session.setEditor(resolved.editor, resolved.providerSlug);
      claimed = session;
    };
    if (!switchingToCode && !firstCodeRead) publishEntry();

    // Foreground opens activate the workspace unless restoring in background.
    if (request.origin !== "restore" && request.workspaceId) {
      const currentPlatform = useWorkspacePlatformStore.getState();
      if (currentPlatform.activeWorkspaceId !== request.workspaceId) {
        currentPlatform.setActiveWorkspace(request.workspaceId);
      }
      if (useAppStore.getState().activeSideTab !== "workspaces") {
        useAppStore.getState().setActiveSideTab("workspaces");
      }
    }

    if (resolved.editor === "code" && adapter?.openCodeFile) {
      const canPublish = () => {
        if (!isStillValid()) return false;
        if (!firstCodeRead || published) return true;
        const live = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), request.workspaceInstanceId);
        const incumbent = live.workspaceEntries[entryKey];
        const owner = workspaceDocumentSessions.get(docKey)?.getSnapshot();
        return !!findLeafNode(live.layoutTreeV2, targetGroupId)
          && (!incumbent || (incumbent.docKey === docKey && incumbent.editor === "code"
            && incumbent.source === entry.source && incumbent.readOnlyReason === entry.readOnlyReason))
          && (!owner || (owner.editor === "code" && !owner.dirty
            && owner.readOnlyReason === entry.readOnlyReason));
      };
      const codeResult = await adapter.openCodeFile(ref, {
        groupId: targetGroupId,
        preview: request.preview ?? false,
        activate: request.origin !== "restore",
        restoring: request.origin === "restore",
        isCurrent: canPublish,
        beforeGroupPublish: firstCodeRead ? publishEntry : undefined,
        canFinishPublishedRead: () => {
          if (!claimed) return isStillValid();
          if (request.signal?.aborted || request.isCurrent?.("published") === false) return false;
          if (liveReadScope && !liveReadScope()) return false;
          if (request.workspaceId && !useWorkspacePlatformStore.getState().getWorkspace(request.workspaceId)) return false;
          const live = useCodeWorkspaceStore.getState().byInstanceId[request.workspaceInstanceId];
          const tab = live?.workspaceEntries[entryKey];
          const session = workspaceDocumentSessions.get(docKey);
          if (!live || !tab || session !== claimed || !live.editorGroups[targetGroupId]?.openOrder.includes(entryKey)) return false;
          const owner = session.getSnapshot();
          return tab.docKey === docKey && tab.viewIdByGroup?.[targetGroupId] === viewId
            && tab.editor === "code" && tab.source === entry.source && tab.readOnlyReason === entry.readOnlyReason
            && owner.editor === "code" && !owner.dirty && owner.readOnlyReason === entry.readOnlyReason;
        },
      });
      if (!codeResult) {
        return request.signal?.aborted ? { kind: "cancelled" } : { kind: "stale" };
      }
      if (!published && (firstCodeRead || !codeResult.error)) {
        if (!canPublish()) return request.signal?.aborted ? { kind: "cancelled" } : { kind: "stale" };
        publishEntry();
      }
      if (!codeResult.error && isStillValid() && request.location?.kind === "text") {
        adapter.revealCodeLocation?.(codeResult.canonicalFileKey, request.location, request.origin !== "restore");
      }
      if (codeResult.error) {
        return {
          kind: "failed",
          code: "open_failed",
          detail: codeResult.error,
          retryable: true,
        };
      }
      return {
        kind: reused ? "reused" : "opened",
        docKey,
        viewId,
        groupId: codeResult.groupId,
      };
    }

    // Non-code mixed entry (or headless code entry): commit into target group & layoutTreeV2.
    const tabPolicy = adapter?.getTabPolicy?.();
    const previewModeEnabled = tabPolicy?.previewMode ?? true;
    const reusePreview = tabPolicy?.reusePreview ?? true;
    const openPosition = tabPolicy?.openPosition ?? "end";
    const effectivePreview = Boolean(request.preview && previewModeEnabled);

    useCodeWorkspaceStore.getState().updateEditorGroup(request.workspaceInstanceId, targetGroupId, (group) => {
      const alreadyOpen = group.openOrder.includes(entryKey);
      let nextOrder = group.openOrder;
      let previewKey = group.previewKey;
      if (!alreadyOpen) {
        if (
          effectivePreview
          && reusePreview
          && previewKey
          && previewKey !== entryKey
          && isPreviewEligibleForReplacement(request.workspaceInstanceId, previewKey, group.pinnedKeys)
        ) {
          nextOrder = nextOrder.filter((k) => k !== previewKey);
        }
        if (openPosition === "after-active") {
          const activeIdx = nextOrder.indexOf(group.activeKey ?? "");
          if (activeIdx >= 0) {
            nextOrder = [...nextOrder.slice(0, activeIdx + 1), entryKey, ...nextOrder.slice(activeIdx + 1)];
          } else {
            nextOrder = [...nextOrder, entryKey];
          }
        } else {
          nextOrder = [...nextOrder, entryKey];
        }
      }
      if (effectivePreview && !alreadyOpen) {
        previewKey = group.pinnedKeys.includes(entryKey) ? null : entryKey;
      } else if (!effectivePreview && previewKey === entryKey) {
        previewKey = null;
      }
      return {
        ...group,
        openOrder: nextOrder,
        activeKey: request.origin === "restore" ? (group.activeKey ?? entryKey) : entryKey,
        previewKey,
      };
    });

    if (request.origin !== "restore") {
      useCodeWorkspaceStore.getState().setActiveEditorGroup(request.workspaceInstanceId, targetGroupId);
      if (adapter?.onActivateFile) {
        adapter.onActivateFile(ref);
      } else if (request.workspaceId) {
        // Headless fallback: ensure platform tab exists and is active.
        const currentPlatform = useWorkspacePlatformStore.getState();
        const existingTab = currentPlatform.getWorkspace(request.workspaceId)?.openTabs.find(
          (t) => t.kind === "file" && t.editorFile && fileKey(t.editorFile) === entryKey,
        );
        if (existingTab) {
          currentPlatform.setActiveWorkspaceTab(request.workspaceId, existingTab.id);
        } else if (ref.kind === "root") {
          currentPlatform.openFileInWorkspace(request.workspaceId, { rootId: ref.rootId, path: ref.path });
        }
      }
    }

    return {
      kind: reused ? "reused" : "opened",
      docKey,
      viewId,
      groupId: targetGroupId,
    };
  };
}

let revealSequence = 0;

/** Monotonic sequence attached to pending locations so a late, older reveal never wins. */
export function nextRevealSequence(): number {
  revealSequence += 1;
  return revealSequence;
}

/**
 * Clear an entry's pending location once its view applied it, unless a newer
 * request replaced it meanwhile (`seq` mismatch).
 */
export function consumeWorkspaceEntryPendingLocation(
  workspaceInstanceId: string,
  entryKey: string,
  seq: number | undefined,
): void {
  const store = useCodeWorkspaceStore.getState();
  const entry = selectCodeWorkspaceUi(store, workspaceInstanceId).workspaceEntries[entryKey];
  if (!entry?.pendingLocation) return;
  if (seq !== undefined && entry.pendingLocation.seq !== seq) return;
  store.upsertWorkspaceEntry(workspaceInstanceId, { ...entry, pendingLocation: undefined });
}
