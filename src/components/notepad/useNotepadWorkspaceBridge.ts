import { useCallback, useEffect, useRef } from "react";
import type { EditorView } from "@codemirror/view";
import {
  formatJsonDocument,
  isJsoncPath,
  type JsonSyntaxDiagnostic,
} from "../../lib/notepad/configTools/jsonConfigTools";
import { clampTextLocation, type Location } from "../../lib/openFile/editorRouting";

export interface UseNotepadWorkspaceBridgeOptions {
  path: string;
  content: string;
  readOnly: boolean;
  revealLocation?: Extract<Location, { kind: "text" }>;
  getActiveView: () => EditorView | null;
  jumpToOffset: (from: number, to?: number, options?: { preserveFocus?: boolean }) => void;
  onError: (message: string | null) => void;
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
  getActiveView,
  jumpToOffset,
  onError,
}: UseNotepadWorkspaceBridgeOptions) {
  const revisionRef = useRef(0);
  const lastContentRef = useRef(content);
  if (lastContentRef.current !== content) {
    lastContentRef.current = content;
    revisionRef.current += 1;
  }
  const revision = revisionRef.current;

  const appliedLocationRef = useRef<Extract<Location, { kind: "text" }> | undefined>(undefined);
  useEffect(() => {
    if (!revealLocation || appliedLocationRef.current === revealLocation) return;
    const view = getActiveView();
    if (!view) return;
    appliedLocationRef.current = revealLocation;
    const docText = view.state.doc.toString();
    const { location } = clampTextLocation(revealLocation, docText);
    const startLine = view.state.doc.line(Math.min(location.line, view.state.doc.lines));
    const from = Math.min(startLine.from + Math.max(0, location.column - 1), startLine.to);
    let to = from;
    if (location.endLine !== undefined && location.endColumn !== undefined) {
      const endLine = view.state.doc.line(Math.min(location.endLine, view.state.doc.lines));
      to = Math.min(endLine.from + Math.max(0, location.endColumn - 1), endLine.to);
    }
    jumpToOffset(from, Math.max(from, to));
  }, [revealLocation, content, getActiveView, jumpToOffset]);

  const handleJumpDiagnostic = useCallback((diag: JsonSyntaxDiagnostic) => {
    jumpToOffset(diag.offset, diag.offset);
  }, [jumpToOffset]);

  const handleFormatJson = useCallback((expectedRevision?: number) => {
    if (readOnly) return;
    const currentRev = revisionRef.current;
    if (expectedRevision !== undefined && expectedRevision !== currentRev) return;
    const view = getActiveView();
    const liveText = view ? view.state.doc.toString() : lastContentRef.current;
    const result = formatJsonDocument(liveText, currentRev, {
      allowComments: isJsoncPath(path),
    });
    if (!result.ok) {
      onError(`JSON syntax error (Ln ${result.line}, Col ${result.column}): ${result.error}`);
      jumpToOffset(result.offset, result.offset, { preserveFocus: true });
      return;
    }
    if (!result.changed) {
      onError(null);
      return;
    }
    if (view) {
      // Single undoable CodeMirror transaction so Ctrl+Z restores original text in one step.
      view.dispatch({
        changes: { from: 0, to: view.state.doc.length, insert: result.text },
        userEvent: "input.format.json",
        scrollIntoView: true,
      });
    }
    onError(null);
  }, [getActiveView, jumpToOffset, onError, path, readOnly]);

  return {
    revision,
    handleJumpDiagnostic,
    handleFormatJson,
  };
}
