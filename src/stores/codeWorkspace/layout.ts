import type { StoreApi } from "zustand";
import {
  atomicCloseLeaf,
  atomicCloseTabInLeaf,
  atomicDuplicateTab,
  atomicMoveTab,
  atomicReorderTab,
  atomicSetLeafActiveTab,
  atomicSplitLeaf,
  commitLayoutMutation,
  equalizeLeafParentSplit,
  getAllLeafNodes,
  stretchLeafInTree,
  unsplitAllLeaves,
  updateSplitNodeRatios,
  validateLayoutTree,
  type LayoutMutationResult,
} from "../../components/editor/workspace/recursiveLayoutTree";
import { createDefaultCodeWorkspaceUi } from "./defaults";
import { type CodeWorkspaceEditorGroupState, type CodeWorkspaceStoreState, type WorkspaceGroupEntry } from "./model";
import { sameLayoutTree } from "./updates";

function nextViewId(entryKey: string): string {
  const random = typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
    ? crypto.randomUUID().slice(0, 8)
    : Math.random().toString(36).slice(2, 10);
  return `view:${entryKey}:${random}`;
}

function transferEntryViewId(
  entries: Record<string, WorkspaceGroupEntry>,
  fileKey: string,
  sourceLeafId: string,
  targetLeafId: string,
  mode: "move" | "duplicate",
): Record<string, WorkspaceGroupEntry> {
  const entry = entries[fileKey];
  if (!entry) return entries;
  const prevMap = entry.viewIdByGroup ?? {};
  const nextMap = { ...prevMap };
  if (mode === "move") {
    const carried = prevMap[sourceLeafId] ?? nextViewId(fileKey);
    if (!nextMap[targetLeafId]) nextMap[targetLeafId] = carried;
    delete nextMap[sourceLeafId];
  } else if (!nextMap[targetLeafId]) {
    nextMap[targetLeafId] = nextViewId(fileKey);
  }
  return {
    ...entries,
    [fileKey]: { ...entry, viewIdByGroup: nextMap },
  };
}

export function createWorkspaceLayoutActions(set: StoreApi<CodeWorkspaceStoreState>["setState"], get: StoreApi<CodeWorkspaceStoreState>["getState"]): Pick<CodeWorkspaceStoreState, "setLayoutTreeV2" | "splitLayoutLeaf" | "splitLayoutLeafDirection" | "closeLayoutLeaf" | "moveLayoutTab" | "duplicateLayoutTab" | "reorderLayoutTab" | "setLeafActiveTab" | "closeLayoutTabInLeaf" | "setLayoutNodeRatios" | "equalizeLayoutRatios" | "stretchLayoutLeaf" | "unsplitAllLayout"> {
  return {

    setLayoutTreeV2: (instanceId, layoutTree) => {
      get().ensureInstance(instanceId);
      if (!validateLayoutTree(layoutTree).valid) return;
      set((state) => {
        const current = state.byInstanceId[instanceId] ?? createDefaultCodeWorkspaceUi();
        if (sameLayoutTree(current.layoutTreeV2, layoutTree)) return state;
        return {
          byInstanceId: {
            ...state.byInstanceId,
            [instanceId]: {
              ...current,
              layoutRevision: current.layoutRevision + 1,
              layoutTreeV2: layoutTree,
            },
          },
        };
      });
    },

    splitLayoutLeaf: (instanceId, leafId, orientation, newFileKey, placement = "after") => {
      get().ensureInstance(instanceId);
      set((state) => {
        const current = state.byInstanceId[instanceId] ?? createDefaultCodeWorkspaceUi();
        const currentTree = current.layoutTreeV2;
        const rawResult = atomicSplitLeaf(
          currentTree,
          current.editorGroups,
          current.activeEditorGroupId,
          leafId,
          orientation,
          newFileKey,
          undefined,
          placement,
        );
        const result = commitLayoutMutation(currentTree, current.editorGroups, current.activeEditorGroupId, rawResult);
        if (result.kind !== "changed") {
          return state;
        }
        const workspaceEntries = newFileKey
          ? transferEntryViewId(current.workspaceEntries, newFileKey, leafId, result.activeGroupId, "duplicate")
          : current.workspaceEntries;
        const activeGroup = result.groups[result.activeGroupId];
        return {
          byInstanceId: {
            ...state.byInstanceId,
            [instanceId]: {
              ...current,
              layoutRevision: current.layoutRevision + 1,
              layoutTreeV2: result.tree,
              editorGroups: result.groups,
              workspaceEntries,
              activeEditorGroupId: result.activeGroupId,
              splitOrientation: orientation,
              openOrder: activeGroup?.openOrder ?? current.openOrder,
              activeKey: activeGroup?.activeKey ?? current.activeKey,
            },
          },
        };
      });
    },

    splitLayoutLeafDirection: (instanceId, leafId, direction, newFileKey) => {
      const orientation: "horizontal" | "vertical" = direction === "left" || direction === "right" ? "vertical" : "horizontal";
      const placement: "before" | "after" = direction === "left" || direction === "up" ? "before" : "after";
      get().splitLayoutLeaf(instanceId, leafId, orientation, newFileKey, placement);
    },

    closeLayoutLeaf: (instanceId, leafId) => {
      get().ensureInstance(instanceId);
      set((state) => {
        const current = state.byInstanceId[instanceId] ?? createDefaultCodeWorkspaceUi();
        const rawResult = atomicCloseLeaf(
          current.layoutTreeV2,
          current.editorGroups,
          current.activeEditorGroupId,
          leafId,
        );
        const result = commitLayoutMutation(current.layoutTreeV2, current.editorGroups, current.activeEditorGroupId, rawResult);
        if (result.kind !== "changed") {
          return state;
        }
        const activeGroup = result.groups[result.activeGroupId];
        return {
          byInstanceId: {
            ...state.byInstanceId,
            [instanceId]: {
              ...current,
              layoutRevision: current.layoutRevision + 1,
              layoutTreeV2: result.tree,
              editorGroups: result.groups,
              activeEditorGroupId: result.activeGroupId,
              splitOrientation: result.tree.type === "split" ? result.tree.orientation : null,
              openOrder: activeGroup?.openOrder ?? current.openOrder,
              activeKey: activeGroup?.activeKey ?? null,
            },
          },
        };
      });
    },

    moveLayoutTab: (instanceId, sourceLeafId, targetLeafId, fileKey) => {
      get().ensureInstance(instanceId);
      set((state) => {
        const current = state.byInstanceId[instanceId] ?? createDefaultCodeWorkspaceUi();
        const rawResult = atomicMoveTab(
          current.layoutTreeV2,
          current.editorGroups,
          current.activeEditorGroupId,
          sourceLeafId,
          targetLeafId,
          fileKey,
        );
        const result = commitLayoutMutation(current.layoutTreeV2, current.editorGroups, current.activeEditorGroupId, rawResult);
        if (result.kind !== "changed") {
          return state;
        }
        const activeGroup = result.groups[result.activeGroupId];
        const workspaceEntries = transferEntryViewId(
          current.workspaceEntries,
          fileKey,
          sourceLeafId,
          targetLeafId,
          "move",
        );
        return {
          byInstanceId: {
            ...state.byInstanceId,
            [instanceId]: {
              ...current,
              layoutRevision: current.layoutRevision + 1,
              layoutTreeV2: result.tree,
              editorGroups: result.groups,
              workspaceEntries,
              activeEditorGroupId: result.activeGroupId,
              openOrder: activeGroup?.openOrder ?? current.openOrder,
              activeKey: activeGroup?.activeKey ?? current.activeKey,
            },
          },
        };
      });
    },

    duplicateLayoutTab: (instanceId, sourceLeafId, targetLeafId, fileKey) => {
      get().ensureInstance(instanceId);
      set((state) => {
        const current = state.byInstanceId[instanceId] ?? createDefaultCodeWorkspaceUi();
        const rawResult = atomicDuplicateTab(
          current.layoutTreeV2,
          current.editorGroups,
          current.activeEditorGroupId,
          sourceLeafId,
          targetLeafId,
          fileKey,
        );
        const result = commitLayoutMutation(current.layoutTreeV2, current.editorGroups, current.activeEditorGroupId, rawResult);
        if (result.kind !== "changed") {
          return state;
        }
        const activeGroup = result.groups[result.activeGroupId];
        const workspaceEntries = transferEntryViewId(
          current.workspaceEntries,
          fileKey,
          sourceLeafId,
          targetLeafId,
          "duplicate",
        );
        return {
          byInstanceId: {
            ...state.byInstanceId,
            [instanceId]: {
              ...current,
              layoutRevision: current.layoutRevision + 1,
              layoutTreeV2: result.tree,
              editorGroups: result.groups,
              workspaceEntries,
              activeEditorGroupId: result.activeGroupId,
              openOrder: activeGroup?.openOrder ?? current.openOrder,
              activeKey: activeGroup?.activeKey ?? current.activeKey,
            },
          },
        };
      });
    },

    reorderLayoutTab: (instanceId, leafId, fileKey, targetIndex) => {
      get().ensureInstance(instanceId);
      set((state) => {
        const current = state.byInstanceId[instanceId] ?? createDefaultCodeWorkspaceUi();
        const rawResult = atomicReorderTab(
          current.layoutTreeV2,
          current.editorGroups,
          current.activeEditorGroupId,
          leafId,
          fileKey,
          targetIndex,
        );
        const result = commitLayoutMutation(current.layoutTreeV2, current.editorGroups, current.activeEditorGroupId, rawResult);
        if (result.kind !== "changed") {
          return state;
        }
        const activeGroup = result.groups[result.activeGroupId];
        return {
          byInstanceId: {
            ...state.byInstanceId,
            [instanceId]: {
              ...current,
              layoutRevision: current.layoutRevision + 1,
              layoutTreeV2: result.tree,
              editorGroups: result.groups,
              activeEditorGroupId: result.activeGroupId,
              openOrder: activeGroup?.openOrder ?? current.openOrder,
              activeKey: activeGroup?.activeKey ?? current.activeKey,
            },
          },
        };
      });
    },

    setLeafActiveTab: (instanceId, leafId, fileKey) => {
      get().ensureInstance(instanceId);
      set((state) => {
        const current = state.byInstanceId[instanceId] ?? createDefaultCodeWorkspaceUi();
        const currentTree = current.layoutTreeV2;
        const rawResult = atomicSetLeafActiveTab(
          currentTree,
          current.editorGroups,
          current.activeEditorGroupId,
          leafId,
          fileKey,
        );
        const result = commitLayoutMutation(currentTree, current.editorGroups, current.activeEditorGroupId, rawResult);
        if (result.kind !== "changed") {
          return state;
        }
        const activeGroup = result.groups[result.activeGroupId];
        return {
          byInstanceId: {
            ...state.byInstanceId,
            [instanceId]: {
              ...current,
              layoutRevision: current.layoutRevision + 1,
              layoutTreeV2: result.tree,
              editorGroups: result.groups,
              activeEditorGroupId: result.activeGroupId,
              openOrder: activeGroup?.openOrder ?? current.openOrder,
              activeKey: activeGroup?.activeKey ?? current.activeKey,
            },
          },
        };
      });
    },

    closeLayoutTabInLeaf: (instanceId, leafId, fileKey, policy, lastUsedByKey) => {
      get().ensureInstance(instanceId);
      set((state) => {
        const current = state.byInstanceId[instanceId] ?? createDefaultCodeWorkspaceUi();
        const currentTree = current.layoutTreeV2;
        const rawResult = atomicCloseTabInLeaf(
          currentTree,
          current.editorGroups,
          current.activeEditorGroupId,
          leafId,
          fileKey,
          policy,
          lastUsedByKey,
        );
        const result = commitLayoutMutation(currentTree, current.editorGroups, current.activeEditorGroupId, rawResult);
        if (result.kind !== "changed") {
          return state;
        }
        const activeGroup = result.groups[result.activeGroupId];
        return {
          byInstanceId: {
            ...state.byInstanceId,
            [instanceId]: {
              ...current,
              layoutRevision: current.layoutRevision + 1,
              layoutTreeV2: result.tree,
              editorGroups: result.groups,
              activeEditorGroupId: result.activeGroupId,
              openOrder: activeGroup?.openOrder ?? current.openOrder,
              activeKey: activeGroup?.activeKey ?? current.activeKey,
            },
          },
        };
      });
    },

    setLayoutNodeRatios: (instanceId, splitId, ratios) => {
      get().ensureInstance(instanceId);
      set((state) => {
        const current = state.byInstanceId[instanceId] ?? createDefaultCodeWorkspaceUi();
        const nextTree = updateSplitNodeRatios(current.layoutTreeV2, splitId, ratios);
        if (nextTree === current.layoutTreeV2) return state;
        const validation = commitLayoutMutation(
          current.layoutTreeV2,
          current.editorGroups,
          current.activeEditorGroupId,
          {
            kind: "changed",
            tree: nextTree,
            groups: current.editorGroups,
            activeGroupId: current.activeEditorGroupId,
          },
        );
        if (validation.kind !== "changed") return state;
        return {
          byInstanceId: {
            ...state.byInstanceId,
            [instanceId]: {
              ...current,
              layoutRevision: current.layoutRevision + 1,
              layoutTreeV2: validation.tree,
            },
          },
        };
      });
    },

    equalizeLayoutRatios: (instanceId, leafId) => {
      get().ensureInstance(instanceId);
      set((state) => {
        const current = state.byInstanceId[instanceId] ?? createDefaultCodeWorkspaceUi();
        const nextTree = equalizeLeafParentSplit(current.layoutTreeV2, leafId);
        if (nextTree === current.layoutTreeV2) return state;
        const validation = commitLayoutMutation(
          current.layoutTreeV2,
          current.editorGroups,
          current.activeEditorGroupId,
          { kind: "changed", tree: nextTree, groups: current.editorGroups, activeGroupId: current.activeEditorGroupId },
        );
        if (validation.kind !== "changed") return state;
        return {
          byInstanceId: {
            ...state.byInstanceId,
            [instanceId]: {
              ...current,
              layoutRevision: current.layoutRevision + 1,
              layoutTreeV2: validation.tree,
            },
          },
        };
      });
    },

    stretchLayoutLeaf: (instanceId, leafId, options) => {
      get().ensureInstance(instanceId);
      set((state) => {
        const current = state.byInstanceId[instanceId] ?? createDefaultCodeWorkspaceUi();
        const nextTree = stretchLeafInTree(current.layoutTreeV2, leafId, options);
        if (nextTree === current.layoutTreeV2) return state;
        const validation = commitLayoutMutation(
          current.layoutTreeV2,
          current.editorGroups,
          current.activeEditorGroupId,
          { kind: "changed", tree: nextTree, groups: current.editorGroups, activeGroupId: current.activeEditorGroupId },
        );
        if (validation.kind !== "changed") return state;
        return {
          byInstanceId: {
            ...state.byInstanceId,
            [instanceId]: {
              ...current,
              layoutRevision: current.layoutRevision + 1,
              layoutTreeV2: validation.tree,
            },
          },
        };
      });
    },

    unsplitAllLayout: (instanceId) => {
      get().ensureInstance(instanceId);
      set((state) => {
        const current = state.byInstanceId[instanceId] ?? createDefaultCodeWorkspaceUi();
        const merged = unsplitAllLeaves(current.layoutTreeV2, current.activeEditorGroupId);
        if (!merged) return state;
        const survivorId = merged.tree.id;
        const openOrder = [...merged.mergedKeys];
        // Union pinned tabs from every absorbed leaf; drop anything not merged.
        const pinnedKeys: string[] = [];
        for (const leaf of getAllLeafNodes(current.layoutTreeV2)) {
          for (const key of current.editorGroups[leaf.id]?.pinnedKeys ?? []) {
            if (openOrder.includes(key) && !pinnedKeys.includes(key)) pinnedKeys.push(key);
          }
        }
        const previewCandidate = current.editorGroups[survivorId]?.previewKey ?? null;
        const previewKey =
          previewCandidate != null && openOrder.includes(previewCandidate)
            ? previewCandidate
            : null;

        const nextGroups: Record<string, CodeWorkspaceEditorGroupState> = {};
        // Dormant empty legacy slots carry no layout truth — keep them as-is.
        for (const [id, group] of Object.entries(current.editorGroups)) {
          if (group && id !== survivorId && group.openOrder.length === 0) nextGroups[id] = group;
        }
        nextGroups[survivorId] = {
          id: survivorId,
          openOrder,
          activeKey: merged.tree.activeKey,
          previewKey,
          pinnedKeys,
        };

        const rawResult: LayoutMutationResult = {
          kind: "changed",
          tree: merged.tree,
          groups: nextGroups,
          activeGroupId: survivorId,
        };
        const result = commitLayoutMutation(current.layoutTreeV2, current.editorGroups, current.activeEditorGroupId, rawResult);
        if (result.kind !== "changed") return state;
        const activeGroup = result.groups[result.activeGroupId];
        return {
          byInstanceId: {
            ...state.byInstanceId,
            [instanceId]: {
              ...current,
              layoutRevision: current.layoutRevision + 1,
              layoutTreeV2: result.tree,
              editorGroups: result.groups,
              activeEditorGroupId: result.activeGroupId,
              splitOrientation: result.tree.type === "split" ? result.tree.orientation : null,
              openOrder: activeGroup?.openOrder ?? current.openOrder,
              activeKey: activeGroup?.activeKey ?? null,
            },
          },
        };
      });
    }
  };
}
