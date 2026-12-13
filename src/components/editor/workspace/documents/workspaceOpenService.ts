import { explorerCanonicalPath } from "../../../../lib/explorer";
import { classifyFile, fileExtension } from "../../../../lib/openFile/classifyFile";
import { workspaceDocumentSessions } from "../../../../lib/openFile/documentSessions";
import {
  isGroupOpenSequenceCurrent,
  nextGroupOpenSequence,
  resolveEditor,
  type EditorKind,
  type Location,
  type OpenOutcome,
  type WorkspaceOpenRequest,
} from "../../../../lib/openFile/editorRouting";
import { documentPathKey } from "../../../../lib/openFile/pathIdentity";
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

export interface WorkspaceCodeFileOpener {
  openCodeFile: (
    ref: CodeWorkspaceFileRef,
    options: {
      groupId?: EditorGroupId;
      preview?: boolean;
      activate?: boolean;
      restoring?: boolean;
      isCurrent?: () => boolean;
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
  if (ui.openFiles[previewKey]?.dirty || ui.openFiles[previewKey]?.saving) return false;
  const entry = ui.workspaceEntries[previewKey];
  if (entry) {
    const doc = useDocumentStore.getState().documents[entry.docKey];
    if (doc?.dirty || doc?.saving) return false;
    const session = workspaceDocumentSessions.get(entry.docKey)?.getSnapshot();
    if (session?.dirty || session?.saving) return false;
  }
  return true;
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

    const store = useCodeWorkspaceStore.getState();
    store.ensureInstance(request.workspaceInstanceId);

    const initialGroupId = resolveTargetGroupId(request.workspaceInstanceId, request.groupId);
    const sequence = nextGroupOpenSequence(request.workspaceInstanceId, initialGroupId);
    const isStillValid = (): boolean => {
      if (request.signal?.aborted) return false;
      if (request.workspaceId && !useWorkspacePlatformStore.getState().getWorkspace(request.workspaceId)) {
        return false;
      }
      return isGroupOpenSequenceCurrent(request.workspaceInstanceId, initialGroupId, sequence);
    };

    let canonicalPath = resolvedTarget.rawPath;
    try {
      canonicalPath = await explorerCanonicalPath(resolvedTarget.rawPath);
    } catch {
      /* Missing files remain openable so viewers can render recoverable error states. */
    }
    if (!isStillValid()) {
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
      if (!isStillValid()) {
        return request.signal?.aborted ? { kind: "cancelled" } : { kind: "stale" };
      }
    }

    const hasDirtyTextDraft = Boolean(
      useDocumentStore.getState().documents[docKey]?.dirty
      || readViewerDrafts()[docKey],
    );
    const existingSession = workspaceDocumentSessions.get(docKey);
    const sessionEditor = existingByDoc?.explicitEditor ?? existingSession?.getSnapshot().editor;
    const resolved = resolveEditor({
      path: canonicalPath,
      explicitEditor: request.editor,
      sessionEditor: request.editor ? undefined : sessionEditor,
      hasDirtyTextDraft,
      isProjectXml: projectXml,
      readOnlyReason: request.readOnlyReason,
      fileKind: classifyFile(canonicalPath),
    });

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
    let targetGroupId = resolveTargetGroupId(request.workspaceInstanceId, request.groupId);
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
      explicitEditor: request.editor ?? existingByDoc?.explicitEditor,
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
      pendingLocation: request.location ? { ...request.location } : existingByDoc?.pendingLocation,
    };
    useCodeWorkspaceStore.getState().upsertWorkspaceEntry(request.workspaceInstanceId, entry);

    const session = workspaceDocumentSessions.claim({
      docKey,
      path: canonicalPath,
      editor: resolved.editor,
      providerSlug: resolved.providerSlug,
      readOnlyReason: resolved.readOnlyReason,
    });
    session.setEditor(resolved.editor, resolved.providerSlug);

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
      const codeResult = await adapter.openCodeFile(ref, {
        groupId: targetGroupId,
        preview: request.preview ?? false,
        activate: request.origin !== "restore",
        restoring: request.origin === "restore",
        isCurrent: isStillValid,
      });
      if (!codeResult) {
        return request.signal?.aborted ? { kind: "cancelled" } : { kind: "stale" };
      }
      if (request.location?.kind === "text") {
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
      if (effectivePreview) {
        previewKey = group.pinnedKeys.includes(entryKey) ? null : entryKey;
      } else if (previewKey === entryKey) {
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

/**
 * Switch an open mixed entry between its default editor and Code Editor (§2.1 rule 4).
 * When switching away from a dirty buffer that cannot be handed off losslessly,
 * saves first and aborts the switch if saving fails or is cancelled.
 */
export async function switchWorkspaceEntryEditor(params: {
  workspaceInstanceId: string;
  workspaceId: string;
  entryKey: string;
  targetEditor: EditorKind;
  groupId: string;
  saveBeforeSwitch?: () => Promise<boolean>;
  openDocument: (request: WorkspaceOpenRequest) => Promise<OpenOutcome>;
}): Promise<OpenOutcome> {
  const { workspaceInstanceId, workspaceId, entryKey, targetEditor, groupId, saveBeforeSwitch, openDocument } = params;
  const ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), workspaceInstanceId);
  const entry = ui.workspaceEntries[entryKey];
  if (!entry) {
    return { kind: "failed", code: "entry_not_found", detail: "Document entry not found", retryable: false };
  }
  const currentCodeBuffer = ui.openFiles[entryKey];
  const currentDocBuffer = useDocumentStore.getState().documents[entry.docKey];
  const isDirty = Boolean(currentCodeBuffer?.dirty || currentDocBuffer?.dirty);

  if (isDirty && saveBeforeSwitch) {
    const saved = await saveBeforeSwitch();
    if (!saved) {
      return { kind: "cancelled" };
    }
  }

  return openDocument({
    workspaceId,
    workspaceInstanceId,
    target: entry.ref,
    origin: "tree",
    editor: targetEditor,
    groupId,
    preview: false,
    readOnlyReason: entry.readOnlyReason,
    source: entry.source,
  });
}
