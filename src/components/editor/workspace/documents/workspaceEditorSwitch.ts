import { choiceAppDialog, confirmAppDialog } from "../../../../lib/appDialogs";
import { getLocale } from "../../../../lib/i18n";
import { embeddedNotepadViewKey, executeEmbeddedNotepadCommand } from "../../../../lib/notepad/host/embeddedCommands";
import type { EditorKind, OpenOutcome, WorkspaceOpenRequest } from "../../../../lib/openFile/editorRouting";
import { selectDocumentViewStatus, useWorkspaceDocumentViewStatusStore } from "../../../../stores/codeWorkspace/documentViewStatus";
import { selectCodeWorkspaceUi, useCodeWorkspaceStore, type WorkspaceGroupEntry } from "../../../../stores/codeWorkspaceStore";
import { useDocumentStore } from "../../../../stores/documentStore";
import { useNotepadStore } from "../../../../stores/notepadStore";
import { editorSwitchBlockReason, runEditorSwitch, type EditorSwitchDecision, type EditorSwitchDocumentState } from "./editorSwitch";

const label = (zh: string, en: string) => (getLocale() === "zh-CN" ? zh : en);

export interface InteractiveEditorSwitchParams {
  workspaceInstanceId: string;
  workspaceId: string;
  groupId: string;
  entryKey: string;
  targetEditor: EditorKind;
  saveCodeFile: (key: string) => Promise<void>;
  /** 1-based cursor line of the Code Editor in `groupId`, when the source is code. */
  codeCursorLine?: () => number | undefined;
  openDocument: (request: WorkspaceOpenRequest) => Promise<OpenOutcome>;
}

function readEntry(workspaceInstanceId: string, entryKey: string): WorkspaceGroupEntry | undefined {
  return selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), workspaceInstanceId).workspaceEntries[entryKey];
}

/** Source buffer state for a switch: the Code Editor buffer or the shared document. */
export function readEditorSwitchState(workspaceInstanceId: string, entry: WorkspaceGroupEntry): EditorSwitchDocumentState | null {
  if (entry.editor === "code") {
    const file = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), workspaceInstanceId).openFiles[entry.entryKey];
    if (!file) return null;
    return { dirty: file.dirty, revision: file.documentRevision, readOnly: Boolean(file.library), largeUnconfirmed: false };
  }
  const doc = useDocumentStore.getState().documents[entry.docKey];
  if (!doc) return null;
  const largeUnconfirmed = doc.large && !useNotepadStore.getState().docs[entry.docKey]?.largeEditConfirmed;
  return { dirty: doc.dirty, revision: doc.revision, readOnly: doc.readOnly, largeUnconfirmed: Boolean(largeUnconfirmed) };
}

/** Visible reason the entry may not switch to `targetEditor` (undefined when allowed). */
export function workspaceEditorSwitchBlockReason(
  workspaceInstanceId: string,
  entry: WorkspaceGroupEntry,
  targetEditor: EditorKind,
): string | undefined {
  return editorSwitchBlockReason(entry, targetEditor, readEditorSwitchState(workspaceInstanceId, entry), label);
}

async function confirmSwitch(entry: WorkspaceGroupEntry, allowSaveAs: boolean): Promise<EditorSwitchDecision> {
  const title = label("切换编辑器", "Switch editor");
  const message = label(
    `${entry.title} 有未保存的修改。保存后才能切换编辑器。`,
    `${entry.title} has unsaved changes. Save it before switching editors.`,
  );
  if (!allowSaveAs) {
    const ok = await confirmAppDialog({ title, message, confirmLabel: label("保存并切换", "Save and switch") });
    return ok ? "save-and-switch" : "cancel";
  }
  const choice = await choiceAppDialog({
    title,
    message,
    primaryLabel: label("保存并切换", "Save and switch"),
    secondaryLabel: label("另存为…", "Save As…"),
    cancelLabel: label("取消", "Cancel"),
  });
  return choice === "primary" ? "save-and-switch" : choice === "secondary" ? "save-as" : "cancel";
}

/**
 * Workspace "Open with Code Editor / Tao Notepad" for a mixed-group entry.
 * Never saves silently and never switches after a failed or stale save.
 */
export async function switchWorkspaceEntryEditorInteractive(params: InteractiveEditorSwitchParams): Promise<OpenOutcome> {
  const { workspaceInstanceId, groupId, entryKey } = params;
  const entry = readEntry(workspaceInstanceId, entryKey);
  if (!entry) {
    return { kind: "failed", code: "entry_not_found", detail: label("文档已关闭", "The document is no longer open"), retryable: false };
  }
  const viewId = entry.viewIdByGroup?.[groupId];
  const notepadViewKey = viewId ? embeddedNotepadViewKey(workspaceInstanceId, groupId, viewId) : null;
  const initialState = readEditorSwitchState(workspaceInstanceId, entry);
  if (!initialState) return { kind: "stale" };
  return runEditorSwitch({
    workspaceInstanceId,
    workspaceId: params.workspaceId,
    groupId,
    entry,
    targetEditor: params.targetEditor,
  }, {
    label,
    isCurrent: () => {
      const ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), workspaceInstanceId);
      const latest = ui.workspaceEntries[entryKey];
      return latest?.docKey === entry.docKey && latest.editor === entry.editor
        && latest.viewIdByGroup?.[groupId] === viewId
        && ui.editorGroups[groupId]?.openOrder.includes(entryKey)
        && readEditorSwitchState(workspaceInstanceId, latest)?.revision === initialState.revision;
    },
    readState: () => {
      const latest = readEntry(workspaceInstanceId, entryKey);
      return latest ? readEditorSwitchState(workspaceInstanceId, latest) : null;
    },
    confirm: confirmSwitch,
    save: async () => {
      try {
        if (entry.editor === "code") await params.saveCodeFile(entryKey);
        else await useDocumentStore.getState().save(entry.path);
      } catch (cause) {
        return cause instanceof Error ? cause.message : String(cause);
      }
      const state = readEditorSwitchState(workspaceInstanceId, entry);
      if (state?.dirty) {
        const docError = entry.editor === "code" ? null : useDocumentStore.getState().documents[entry.docKey]?.error;
        return docError || label("保存未完成", "Save did not complete");
      }
      return null;
    },
    saveAs: entry.editor === "notepad" && notepadViewKey
      ? async () => { await executeEmbeddedNotepadCommand(notepadViewKey, "file.saveCopy"); }
      : undefined,
    cursorLine: () => {
      if (entry.editor === "code") return params.codeCursorLine?.();
      const status = selectDocumentViewStatus(useWorkspaceDocumentViewStatusStore.getState(), workspaceInstanceId, groupId, viewId);
      return status?.line;
    },
    open: params.openDocument,
  });
}
