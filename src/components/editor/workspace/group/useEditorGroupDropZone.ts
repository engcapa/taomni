import { useCallback, useEffect, useState, type DragEvent } from "react";
import type { WorkspaceSplitDirection } from "../../../../lib/openFile/editorRouting";
import { getAppPlatform } from "../../../../lib/runtime";

export const WORKSPACE_TAB_DRAG_MIME = "application/x-taomni-workspace-tab";

export interface WorkspaceTabDragPayload {
  sourceGroupId: string;
  entryKey: string;
}

export type EditorGroupDropZone = "center" | WorkspaceSplitDirection | null;

let activeDragPayload: WorkspaceTabDragPayload | null = null;

export function setActiveTabDrag(payload: WorkspaceTabDragPayload | null): void {
  activeDragPayload = payload;
}

export function getActiveTabDrag(): WorkspaceTabDragPayload | null {
  return activeDragPayload;
}

export function readTabDragPayload(event: DragEvent): WorkspaceTabDragPayload | null {
  try {
    const raw = event.dataTransfer.getData(WORKSPACE_TAB_DRAG_MIME);
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<WorkspaceTabDragPayload>;
      if (typeof parsed.sourceGroupId === "string" && typeof parsed.entryKey === "string") {
        return { sourceGroupId: parsed.sourceGroupId, entryKey: parsed.entryKey };
      }
    }
  } catch {
    /* Fall back to in-memory payload when dataTransfer is restricted during dragover. */
  }
  return activeDragPayload;
}

export function isDuplicateDragModifier(event: Pick<DragEvent, "ctrlKey" | "altKey">): boolean {
  return getAppPlatform() === "macos" ? event.altKey : event.ctrlKey;
}

export function computeDropZone(
  rect: Pick<DOMRect, "left" | "top" | "width" | "height">,
  clientX: number,
  clientY: number,
): Exclude<EditorGroupDropZone, null> {
  if (rect.width <= 0 || rect.height <= 0) return "center";
  const rx = (clientX - rect.left) / rect.width;
  const ry = (clientY - rect.top) / rect.height;
  const edge = 0.25;
  const distLeft = rx;
  const distRight = 1 - rx;
  const distTop = ry;
  const distBottom = 1 - ry;
  const minDist = Math.min(distLeft, distRight, distTop, distBottom);
  if (minDist >= edge) return "center";
  if (minDist === distLeft) return "left";
  if (minDist === distRight) return "right";
  if (minDist === distTop) return "up";
  return "down";
}

export function useEditorGroupDropZone(options: {
  groupId: string;
  onMoveTab?: (sourceGroupId: string, entryKey: string) => void;
  onDuplicateTab?: (sourceGroupId: string, entryKey: string) => void;
  onSplitDrop?: (sourceGroupId: string, entryKey: string, direction: WorkspaceSplitDirection, duplicate: boolean) => void;
}) {
  const { groupId, onMoveTab, onDuplicateTab, onSplitDrop } = options;
  const [dropZone, setDropZone] = useState<EditorGroupDropZone>(null);

  useEffect(() => {
    if (!dropZone) return undefined;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setDropZone(null);
        setActiveTabDrag(null);
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [dropZone]);

  const handleDragOver = useCallback((event: DragEvent<HTMLElement>) => {
    const payload = readTabDragPayload(event);
    if (!payload) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = isDuplicateDragModifier(event) ? "copy" : "move";
    const zone = computeDropZone(event.currentTarget.getBoundingClientRect(), event.clientX, event.clientY);
    setDropZone((prev) => (prev === zone ? prev : zone));
  }, []);

  const handleDragLeave = useCallback((event: DragEvent<HTMLElement>) => {
    if (!event.currentTarget.contains(event.relatedTarget as Node | null)) {
      setDropZone(null);
    }
  }, []);

  const handleDrop = useCallback((event: DragEvent<HTMLElement>) => {
    const payload = readTabDragPayload(event);
    const zone = dropZone ?? computeDropZone(event.currentTarget.getBoundingClientRect(), event.clientX, event.clientY);
    setDropZone(null);
    setActiveTabDrag(null);
    if (!payload) return;
    event.preventDefault();
    const duplicate = isDuplicateDragModifier(event);
    if (zone === "center") {
      if (payload.sourceGroupId === groupId) return;
      if (duplicate) onDuplicateTab?.(payload.sourceGroupId, payload.entryKey);
      else onMoveTab?.(payload.sourceGroupId, payload.entryKey);
      return;
    }
    onSplitDrop?.(payload.sourceGroupId, payload.entryKey, zone, duplicate);
  }, [dropZone, groupId, onDuplicateTab, onMoveTab, onSplitDrop]);

  return {
    dropZone,
    clearDropZone: () => setDropZone(null),
    handleDragOver,
    handleDragLeave,
    handleDrop,
  };
}
