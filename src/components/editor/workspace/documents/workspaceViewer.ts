import { guardViewerClose, isDirtyCloseBypassed, viewerHasChanges } from "../../../../lib/openFile/closeGuard";
import type { WorkspaceGroupEntry } from "../../../../stores/codeWorkspaceStore";
import { useDocumentStore } from "../../../../stores/documentStore";
import type { FileViewerTabInfo } from "../../../../types";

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

// Module drafts use the actual viewer object as the edit lease identity.
// Keep the association transient, including when a restore recreates the view.
const owners = new WeakMap<FileViewerTabInfo, { instanceId: string; groupId: string; entryKey: string }>();

export function createWorkspaceViewer(entry: WorkspaceGroupEntry, instanceId: string, groupId: string) {
  const viewer = buildViewerTabInfo(entry);
  owners.set(viewer, { instanceId, groupId, entryKey: entry.entryKey });
  return viewer;
}

export function guardWorkspaceViewerClose(
  entry: WorkspaceGroupEntry,
  instanceId: string,
  groupId: string,
  sharedWithOtherGroup: boolean,
): Promise<boolean> | undefined {
  if (isDirtyCloseBypassed(entry.path)) return;
  const draft = useDocumentStore.getState().moduleDrafts[entry.docKey];
  const owner = draft?.owner;
  if (owner) {
    const view = owners.get(owner);
    if (view?.instanceId !== instanceId || view.groupId !== groupId || view.entryKey !== entry.entryKey) return;
  } else if (sharedWithOtherGroup && !draft) {
    return;
  }
  const target = owner ?? buildViewerTabInfo(entry);
  if (!viewerHasChanges(target)) return;
  return new Promise<boolean>((resolve) => {
    guardViewerClose([target], () => resolve(true), () => resolve(false));
  });
}
