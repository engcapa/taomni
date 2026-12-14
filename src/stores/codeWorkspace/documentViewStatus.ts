import { create } from "zustand";
import type { WorkspaceEol } from "../codeWorkspaceStatusStore";

/**
 * Status published by a non-code document view (Tao Notepad, etc.) embedded in a
 * Code Workspace mixed editor group (design §3.3 Scheme B). The workspace status
 * bar renders these values for the focused view instead of a second status bar
 * inside the group.
 */
export interface WorkspaceDocumentViewStatus {
  workspaceInstanceId: string;
  groupId: string;
  viewId: string;
  docKey: string;
  /** 1-based line. */
  line: number;
  /** 1-based UTF-16 column. */
  column: number;
  selectionChars: number;
  selectionLineBreaks: number;
  encoding: string;
  eol: WorkspaceEol;
  languageId: string | null;
  dirty: boolean;
  readOnly: boolean;
}

export function documentViewStatusKey(workspaceInstanceId: string, groupId: string, viewId: string): string {
  return `${workspaceInstanceId}\u0000${groupId}\u0000${viewId}`;
}

function sameStatus(left: WorkspaceDocumentViewStatus | undefined, right: WorkspaceDocumentViewStatus): boolean {
  if (!left) return false;
  return left.docKey === right.docKey
    && left.line === right.line
    && left.column === right.column
    && left.selectionChars === right.selectionChars
    && left.selectionLineBreaks === right.selectionLineBreaks
    && left.encoding === right.encoding
    && left.eol === right.eol
    && left.languageId === right.languageId
    && left.dirty === right.dirty
    && left.readOnly === right.readOnly;
}

interface WorkspaceDocumentViewStatusState {
  byKey: Record<string, WorkspaceDocumentViewStatus>;
  publish: (status: WorkspaceDocumentViewStatus) => void;
  clear: (workspaceInstanceId: string, groupId: string, viewId: string) => void;
}

export const useWorkspaceDocumentViewStatusStore = create<WorkspaceDocumentViewStatusState>((set, get) => ({
  byKey: {},
  publish: (status) => {
    const key = documentViewStatusKey(status.workspaceInstanceId, status.groupId, status.viewId);
    if (sameStatus(get().byKey[key], status)) return;
    set((state) => ({ byKey: { ...state.byKey, [key]: status } }));
  },
  clear: (workspaceInstanceId, groupId, viewId) => {
    const key = documentViewStatusKey(workspaceInstanceId, groupId, viewId);
    if (!(key in get().byKey)) return;
    set((state) => {
      const next = { ...state.byKey };
      delete next[key];
      return { byKey: next };
    });
  },
}));

export function selectDocumentViewStatus(
  state: WorkspaceDocumentViewStatusState,
  workspaceInstanceId: string,
  groupId: string,
  viewId: string | undefined,
): WorkspaceDocumentViewStatus | null {
  if (!viewId) return null;
  return state.byKey[documentViewStatusKey(workspaceInstanceId, groupId, viewId)] ?? null;
}
