import { useEffect, useRef } from "react";
import { embeddedNotepadViewKey, registerEmbeddedNotepadCommands } from "../../lib/notepad/host/embeddedCommands";
import { notepadLanguageLabel, type NotepadSyntaxMode } from "../../lib/notepad/syntaxMode";
import { useWorkspaceDocumentViewStatusStore } from "../../stores/codeWorkspace/documentViewStatus";
import type { CursorMetrics } from "./NotepadCodeMirrorPane";

/** Identifies the Code Workspace view that hosts an embedded Notepad editor. */
export interface NotepadWorkspaceViewRef {
  workspaceInstanceId: string;
  groupId: string;
  viewId: string;
}

export interface UseNotepadWorkspaceStatusOptions {
  view: NotepadWorkspaceViewRef | undefined;
  docKey: string;
  path: string;
  syntaxMode: NotepadSyntaxMode | undefined;
  metrics: CursorMetrics;
  encoding: string;
  bom: boolean;
  eol: "LF" | "CRLF" | "CR";
  dirty: boolean;
  readOnly: boolean;
}

/**
 * Publishes the embedded Notepad cursor, encoding, line ending, language and
 * dirty state to the workspace status bar (Scheme B). The view clears its entry
 * when it unmounts or moves, so a closed view never leaves stale values behind.
 */
export function useNotepadWorkspaceStatus({
  view,
  docKey,
  path,
  syntaxMode,
  metrics,
  encoding,
  bom,
  eol,
  dirty,
  readOnly,
}: UseNotepadWorkspaceStatusOptions): void {
  const instanceId = view?.workspaceInstanceId;
  const groupId = view?.groupId;
  const viewId = view?.viewId;

  useEffect(() => {
    if (!instanceId || !groupId || !viewId) return;
    useWorkspaceDocumentViewStatusStore.getState().publish({
      workspaceInstanceId: instanceId,
      groupId,
      viewId,
      docKey,
      line: metrics.line,
      column: metrics.column,
      selectionChars: metrics.selChars,
      selectionLineBreaks: Math.max(0, metrics.selLines - 1),
      encoding: `${encoding || "UTF-8"}${bom ? " BOM" : ""}`,
      eol,
      languageId: notepadLanguageLabel(path, syntaxMode ?? "auto"),
      dirty,
      readOnly,
    });
  }, [
    instanceId,
    groupId,
    viewId,
    docKey,
    path,
    syntaxMode,
    metrics.line,
    metrics.column,
    metrics.selChars,
    metrics.selLines,
    encoding,
    bom,
    eol,
    dirty,
    readOnly,
  ]);

  useEffect(() => {
    if (!instanceId || !groupId || !viewId) return;
    return () => useWorkspaceDocumentViewStatusStore.getState().clear(instanceId, groupId, viewId);
  }, [instanceId, groupId, viewId]);
}

/** Registers the embedded view's Notepad command executor for workspace-level callers. */
export function useNotepadEmbeddedCommands(
  view: NotepadWorkspaceViewRef | undefined,
  execute: (commandId: string) => Promise<unknown> | unknown,
): void {
  const executeRef = useRef(execute);
  executeRef.current = execute;
  const instanceId = view?.workspaceInstanceId;
  const groupId = view?.groupId;
  const viewId = view?.viewId;
  useEffect(() => {
    if (!instanceId || !groupId || !viewId) return;
    return registerEmbeddedNotepadCommands(embeddedNotepadViewKey(instanceId, groupId, viewId), (commandId) => {
      void executeRef.current(commandId);
      return true;
    });
  }, [instanceId, groupId, viewId]);
}
