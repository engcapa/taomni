import { useCallback, useEffect, useRef } from "react";
import { selectCodeWorkspaceUi, useCodeWorkspaceStore } from "../../../../stores/codeWorkspaceStore";
import { fileKey } from "../codeWorkspaceModel";
import { getAllLeafNodes } from "../recursiveLayoutTree";
import type { WorkspaceHostIntegration } from "../workspaceHostIntegration";

/** Adapt an explicit canvas layout request to the existing editor split owner. */
export function useWorkspaceHostCanvas(host: WorkspaceHostIntegration | undefined, workspaceInstanceId: string, ready: boolean) {
  const lastRequest = useRef<string | null>(null);
  const previousLayout = useRef(host?.canvasLayout ?? "single");
  const reconcile = useCallback((requested: WorkspaceHostIntegration) => {
    const keys = requested.paneFiles.map(fileKey);
    const request = JSON.stringify({ layout: requested.canvasLayout, files: keys });
    if (lastRequest.current === request) return;
    const store = useCodeWorkspaceStore.getState();
    // Actions synchronously replace Zustand state. Each dependent layout read
    // must use that new state, including the survivor chosen by Unsplit All.
    const currentUi = () => selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), workspaceInstanceId);
    const ui = currentUi();
    if (keys.some((key) => !ui.workspaceEntries[key] && !ui.openFiles[key] || ui.openFiles[key]?.loading)) return;
    const groups = Object.values(ui.editorGroups);
    if (keys.some((key) => !groups.some((group) => group.openOrder.includes(key)))) return;
    lastRequest.current = request;
    const layoutChanged = previousLayout.current !== requested.canvasLayout;
    previousLayout.current = requested.canvasLayout;
    // The editor's own Split/Move/Unsplit actions remain independent while the
    // outer canvas is Single. Only an explicit change back from Split collapses.
    if (requested.canvasLayout === "single" && !layoutChanged) return;
    store.unsplitAllLayout(workspaceInstanceId);
    const first = getAllLeafNodes(currentUi().layoutTreeV2)[0];
    // Unsplit merges in leaf order, which can put overflow tabs before the
    // second visible file. Restore the host order without dropping local tabs.
    const order = new Map(requested.files.map((ref, index) => [fileKey(ref), index]));
    const preview = groups.find((group) => group.previewKey)?.previewKey;
    store.updateEditorGroup(workspaceInstanceId, first.id, (group) => ({
      ...group,
      previewKey: group.previewKey ?? (preview && group.openOrder.includes(preview) ? preview : null),
      openOrder: [...group.openOrder].sort((a, b) => (order.get(a) ?? order.size) - (order.get(b) ?? order.size)),
    }));
    if (requested.canvasLayout === "single" || keys.length < 2) return;
    store.setLeafActiveTab(workspaceInstanceId, first.id, keys[0]);
    // A toolbar preset distributes existing tabs. The editor's own split
    // command can still create independent views of the same document.
    const split = (parent: string, orientation: "horizontal" | "vertical", key: string) => {
      const source = currentUi().editorGroups[first.id];
      store.splitLayoutLeaf(workspaceInstanceId, parent, orientation);
      const target = currentUi().activeEditorGroupId;
      store.moveLayoutTab(workspaceInstanceId, first.id, target, key);
      if (source.pinnedKeys.includes(key) || source.previewKey === key) {
        store.updateEditorGroup(workspaceInstanceId, target, (group) => ({
          ...group,
          pinnedKeys: source.pinnedKeys.includes(key) ? [key] : [],
          previewKey: source.previewKey === key ? key : null,
        }));
      }
      return target;
    };
    // Orientation names describe the divider. Build rows first so tree order,
    // tab strip order and the visible reading order all agree.
    if (requested.canvasLayout === "grid" && keys.length > 2) {
      const bottom = split(first.id, "horizontal", keys[2]);
      split(first.id, "vertical", keys[1]);
      if (keys[3]) split(bottom, "vertical", keys[3]);
    } else {
      split(first.id, "vertical", keys[1]);
    }
    const current = currentUi();
    const selected = requested.activeFile ? fileKey(requested.activeFile) : keys[0];
    const group = Object.values(current.editorGroups).find((candidate) => candidate.activeKey === selected);
    if (group) store.setActiveEditorGroup(workspaceInstanceId, group.id);
  }, [workspaceInstanceId]);
  useEffect(() => {
    if (host && ready) reconcile(host);
  }, [host, ready, reconcile]);
  return reconcile;
}
