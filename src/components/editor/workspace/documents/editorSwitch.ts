import type { EditorKind, Location, OpenOutcome, WorkspaceOpenRequest } from "../../../../lib/openFile/editorRouting";
import { canSwitchEditorToCode } from "../../../../lib/openFile/editorRouting";
import type { WorkspaceGroupEntry } from "../../../../stores/codeWorkspaceStore";

/** User decision for switching a document with unsaved changes (design §2.1 rule 4). */
export type EditorSwitchDecision = "save-and-switch" | "save-as" | "cancel";

export interface EditorSwitchDocumentState {
  dirty: boolean;
  /** Monotonic text revision; the switch only proceeds if it is unchanged after saving. */
  revision: number;
  readOnly: boolean;
  /** Large file not fully loaded for editing. */
  largeUnconfirmed: boolean;
}

export interface EditorSwitchDeps {
  label: (zh: string, en: string) => string;
  /** Current state of the source buffer (Notepad document or Code Editor buffer). */
  readState: () => EditorSwitchDocumentState | null;
  isCurrent?: () => boolean;
  /** Ask the user how to handle unsaved changes. `allowSaveAs` hides the Save As choice when false. */
  confirm: (entry: WorkspaceGroupEntry, allowSaveAs: boolean) => Promise<EditorSwitchDecision>;
  /** Save the original document. Resolves to an error detail on failure, null on success. */
  save: () => Promise<string | null>;
  /** Save a copy without changing the original's identity or dirty state. */
  saveAs?: () => Promise<void> | void;
  /** Current cursor line in the source view, preserved across the switch. */
  cursorLine?: () => number | undefined;
  open: (request: WorkspaceOpenRequest) => Promise<OpenOutcome>;
}

export interface EditorSwitchParams {
  workspaceInstanceId: string;
  workspaceId: string;
  groupId: string;
  entry: WorkspaceGroupEntry;
  targetEditor: EditorKind;
}

/**
 * Reason the entry cannot switch to `targetEditor`, or undefined when allowed.
 * Switching never raises privileges: read-only, protected, oversized and
 * non-text sources stay in their current editor.
 */
export function editorSwitchBlockReason(
  entry: WorkspaceGroupEntry,
  targetEditor: EditorKind,
  state: Pick<EditorSwitchDocumentState, "readOnly" | "largeUnconfirmed"> | null,
  label: (zh: string, en: string) => string,
): string | undefined {
  if (targetEditor === entry.editor) return label("已在该编辑器中打开", "Already open in this editor");
  if (entry.unsupportedBinary || (targetEditor === "code" && entry.fileKind && !canSwitchEditorToCode(entry.fileKind))) {
    return label("该文件不能作为文本安全打开", "This file cannot be opened safely as text");
  }
  if (entry.readOnlyReason) {
    return label(`只读文档不能切换编辑器：${entry.readOnlyReason}`, `Read-only document cannot switch editors: ${entry.readOnlyReason}`);
  }
  if (state?.readOnly) return label("只读文档不能切换编辑器", "Read-only document cannot switch editors");
  if (state?.largeUnconfirmed) {
    return label("大文件仅加载了部分内容，请先加载全文", "Large file is only partially loaded; open the full file first");
  }
  return undefined;
}

function failed(code: string, detail: string, retryable: boolean): OpenOutcome {
  return { kind: "failed", code, detail, retryable };
}

/**
 * Explicit "Open with" switch between Tao Notepad and Code Editor for one
 * document session. Unsaved changes are never saved silently: the user picks
 * Save and switch, Save As (stay), or Cancel. The switch happens only after a
 * successful save whose revision still matches the buffer.
 */
export async function runEditorSwitch(params: EditorSwitchParams, deps: EditorSwitchDeps): Promise<OpenOutcome> {
  const { entry, targetEditor } = params;
  const before = deps.readState();
  const blocked = editorSwitchBlockReason(entry, targetEditor, before, deps.label);
  if (blocked) return failed("switch_blocked", blocked, false);

  if (before?.dirty) {
    const decision = await deps.confirm(entry, Boolean(deps.saveAs));
    if (decision === "cancel") return { kind: "cancelled" };
    if (deps.isCurrent?.() === false) return { kind: "stale" };
    if (decision === "save-as") {
      await deps.saveAs?.();
      return { kind: "cancelled" };
    }
    const revision = before.revision;
    let error: string | null;
    try {
      error = await deps.save();
    } catch (cause) {
      error = cause instanceof Error ? cause.message : String(cause);
    }
    if (error) {
      return failed("save_failed", deps.label(
        `无法保存 ${entry.title}：${error}。已保留原编辑器和修改，可重试。`,
        `Could not save ${entry.title}: ${error}. The original editor and changes were kept; retry to switch.`,
      ), true);
    }
    const after = deps.readState();
    if (!after || after.dirty || after.revision !== revision) {
      return failed("changed_during_save", deps.label(
        `${entry.title} 在保存期间被修改，未切换编辑器。`,
        `${entry.title} changed while saving; the editor was not switched.`,
      ), true);
    }
  }

  const isCurrent = () => {
    if (deps.isCurrent?.() === false) return false;
    const state = deps.readState();
    return state?.revision === before?.revision && !state?.dirty && !state?.readOnly && !state?.largeUnconfirmed;
  };
  if (!isCurrent()) return { kind: "stale" };
  const line = deps.cursorLine?.();
  const location: Location | undefined = line && line > 0 ? { kind: "text", line, column: 1 } : undefined;
  return deps.open({
    workspaceId: params.workspaceId,
    workspaceInstanceId: params.workspaceInstanceId,
    // Absolute path, not the stored ref: a Save As / rename keeps the entry key
    // but moves the document, and the opener maps the path back onto its root.
    target: { kind: "absolute", path: entry.path },
    origin: "tree",
    editor: targetEditor,
    groupId: params.groupId,
    preview: false,
    location,
    isCurrent,
    readOnlyReason: entry.readOnlyReason,
    source: entry.source,
  });
}
