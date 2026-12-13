import { useCallback, useEffect, useRef } from "react";
import type { EditorView } from "@codemirror/view";
import {
  formatJsonDocument,
  isJsoncPath,
  type JsonSyntaxDiagnostic,
} from "../../lib/notepad/configTools/jsonConfigTools";
import { clampTextLocation, type Location } from "../../lib/openFile/editorRouting";

export type NotepadRevealLocation = Extract<Location, { kind: "text" }> & { seq?: number };

export interface UseNotepadWorkspaceBridgeOptions {
  path: string;
  content: string;
  readOnly: boolean;
  revealLocation?: NotepadRevealLocation;
  /** Called once after a reveal has been applied so the host can consume it. */
  onRevealApplied?: (seq: number | undefined, clamped: boolean) => void;
  getActiveView: () => EditorView | null;
  jumpToOffset: (from: number, to?: number, options?: { preserveFocus?: boolean }) => void;
  onError: (message: string | null) => void;
  label: (zh: string, en: string) => string;
}

/**
 * Bridges Code Workspace location reveals and local JSON config formatting into
 * Tao Notepad without inflating NotepadEditor.tsx.
 */
export function useNotepadWorkspaceBridge({
  path,
  content,
  readOnly,
  revealLocation,
  onRevealApplied,
  getActiveView,
  jumpToOffset,
  onError,
  label,
}: UseNotepadWorkspaceBridgeOptions) {
  const revisionRef = useRef(0);
  const lastContentRef = useRef(content);
  if (lastContentRef.current !== content) {
    lastContentRef.current = content;
    revisionRef.current += 1;
  }
  const revision = revisionRef.current;

  // A reveal applies once per request. A newer request (higher seq) supersedes an
  // older one; an older request that arrives late never moves the cursor back.
  const appliedRevealRef = useRef<{ location: NotepadRevealLocation; seq: number } | null>(null);
  useEffect(() => {
    if (!revealLocation) return;
    const applied = appliedRevealRef.current;
    if (applied && (applied.location === revealLocation
      || (revealLocation.seq !== undefined && revealLocation.seq <= applied.seq))) return;
    const view = getActiveView();
    if (!view) return;
    appliedRevealRef.current = { location: revealLocation, seq: revealLocation.seq ?? (applied?.seq ?? 0) };
    const { location, clamped } = clampTextLocation(revealLocation, view.state.doc.toString());
    const doc = view.state.doc;
    const startLine = doc.line(Math.min(location.line, doc.lines));
    const from = Math.min(startLine.from + Math.max(0, location.column - 1), startLine.to);
    let to = from;
    if (location.endLine !== undefined && location.endColumn !== undefined) {
      const endLine = doc.line(Math.min(location.endLine, doc.lines));
      to = Math.min(endLine.from + Math.max(0, location.endColumn - 1), endLine.to);
    }
    jumpToOffset(from, Math.max(from, to));
    if (clamped) {
      onError(label(
        `目标位置超出文件范围，已定位到第 ${location.line} 行第 ${location.column} 列。`,
        `Requested position is outside the file; moved to Ln ${location.line}, Col ${location.column}.`,
      ));
    }
    onRevealApplied?.(revealLocation.seq, clamped);
  }, [revealLocation, content, getActiveView, jumpToOffset, onError, onRevealApplied, label]);

  const handleJumpDiagnostic = useCallback((diag: JsonSyntaxDiagnostic) => {
    jumpToOffset(diag.offset, diag.offset);
  }, [jumpToOffset]);

  const handleFormatJson = useCallback((expectedRevision?: number) => {
    if (readOnly) return;
    const currentRev = revisionRef.current;
    // Formatting requested for an older text version is dropped.
    if (expectedRevision !== undefined && expectedRevision !== currentRev) return;
    const view = getActiveView();
    const liveText = view ? view.state.doc.toString() : lastContentRef.current;
    const result = formatJsonDocument(liveText, currentRev, { allowComments: isJsoncPath(path) });
    if (!result.ok) {
      onError(label(
        `JSON 语法错误（行 ${result.line}，列 ${result.column}）：${result.error}`,
        `JSON syntax error (Ln ${result.line}, Col ${result.column}): ${result.error}`,
      ));
      jumpToOffset(result.offset, result.offset, { preserveFocus: true });
      return;
    }
    onError(null);
    if (!result.changed || !view) return;
    // Single undoable CodeMirror transaction so one Undo restores the original text.
    view.dispatch({
      changes: { from: 0, to: view.state.doc.length, insert: result.text },
      userEvent: "input.format.json",
      scrollIntoView: true,
    });
  }, [getActiveView, jumpToOffset, onError, path, readOnly, label]);

  return {
    revision,
    handleJumpDiagnostic,
    handleFormatJson,
  };
}
