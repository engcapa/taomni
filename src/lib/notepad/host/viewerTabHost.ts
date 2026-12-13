import { guardViewerClose } from "../../openFile/closeGuard";
import { workspaceDocumentSessions } from "../../openFile/documentSessions";
import { hasWorkspaceDocumentOpener, openWorkspaceDocument } from "../../openFile/editorRouting";
import { documentPathKey, isUntitledKey } from "../../openFile/pathIdentity";
import { openFile, openUntitledNotepadDocument } from "../../openFile";
import { workspaceEditorInstanceId } from "../../workspaceRuntimeIdentity";
import { useAppStore } from "../../../stores/appStore";
import { groupsContainingEntry, pickEntryGroup } from "../../../stores/codeWorkspace/entryGroups";
import { selectCodeWorkspaceUi, useCodeWorkspaceStore } from "../../../stores/codeWorkspaceStore";
import { useDocumentStore } from "../../../stores/documentStore";
import { useExplorerStore } from "../../../stores/explorerStore";
import { useWorkspacePlatformStore } from "../../../stores/workspacePlatformStore";
import { useNotepadStore } from "../../../stores/notepadStore";
import type { HostedDocRef, NotepadHostAdapter, NotepadHostContext } from "./types";

function workspaceEntryByDocKey(ctx: NotepadHostContext | undefined, key: string) {
  const ws = useWorkspacePlatformStore.getState();
  const space = ws.getWorkspace(ctx?.workspaceId ?? ws.activeWorkspaceId);
  if (!space) return null;
  const instanceId = workspaceEditorInstanceId(space);
  const ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
  for (const entry of Object.values(ui.workspaceEntries)) {
    if (entry.docKey === key) {
      // Target the requesting view's group, then the active group (design §3.3 item 5).
      const groupId = pickEntryGroup(ui, entry.entryKey, ctx?.groupId);
      return { space, instanceId, entry, groupId };
    }
  }
  return null;
}

function titleFromPath(path: string): string {
  if (isUntitledKey(path)) {
    return useNotepadStore.getState().docs[documentPathKey(path)]?.titleHint ?? "Untitled";
  }
  return path.split(/[\\/]/).pop() || path;
}

function workspaceMatches(workspace: string | undefined, host: NotepadHostContext["host"] | undefined) {
  if (host === "notepad") return workspace === "notepad";
  return workspace === undefined || (host === undefined && workspace === "notepad");
}

export const viewerTabHost: NotepadHostAdapter = {
  async openFile(path, ctx) {
    await openFile(
      { path },
      {
        context: "global",
        mode: "notepad",
        host: ctx.host === "explorer" ? "explorer" : undefined,
        workspaceId: ctx.host === "workspace" ? ctx.workspaceId : undefined,
      },
    );
  },

  openUntitled(ctx, initialContent, options) {
    if (ctx.host === "workspace" && ctx.workspaceId && hasWorkspaceDocumentOpener(ctx.workspaceId)) {
      const space = useWorkspacePlatformStore.getState().getWorkspace(ctx.workspaceId);
      if (space) {
        const docId = openUntitledNotepadDocument({
          host: "main",
          workspaceId: ctx.workspaceId,
          content: initialContent,
          title: options?.title,
          encoding: options?.encoding,
          bom: options?.bom,
          eol: options?.eol,
          dirty: options?.dirty,
        });
        void openWorkspaceDocument({
          workspaceId: ctx.workspaceId,
          workspaceInstanceId: workspaceEditorInstanceId(space),
          target: { kind: "absolute", path: docId },
          origin: "new",
          editor: "notepad",
          groupId: ctx.groupId,
          preview: false,
        });
        return docId;
      }
    }
    return openUntitledNotepadDocument({
      host: ctx.host === "explorer" ? "explorer" : "main",
      workspaceId: ctx.workspaceId,
      content: initialContent,
      title: options?.title,
      encoding: options?.encoding,
      bom: options?.bom,
      eol: options?.eol,
      dirty: options?.dirty,
    });
  },

  activateDoc(docKey, ctx) {
    const key = documentPathKey(docKey);
    if (!ctx || ctx.host === "explorer" || ctx.host === "notepad") {
      const ex = useExplorerStore.getState();
      const tab = ex.tabs.find((t) => t.fileViewer && workspaceMatches(t.fileWorkspace, ctx?.host) && documentPathKey(t.fileViewer.path) === key);
      if (tab) {
        ex.setActiveTab(tab.id);
        if (tab.fileWorkspace === "notepad") useAppStore.getState().setActiveSideTab("notepad");
        return true;
      }
    }
    if (!ctx || ctx.host === "main") {
      const app = useAppStore.getState();
      const tab = app.tabs.find((t) => t.type === "file-viewer" && t.fileViewer && documentPathKey(t.fileViewer.path) === key);
      if (tab) {
        app.setActiveTab(tab.id);
        return true;
      }
    }
    if (!ctx || ctx.host === "workspace") {
      const mixed = workspaceEntryByDocKey(ctx, key);
      if (mixed && mixed.groupId) {
        const codeStore = useCodeWorkspaceStore.getState();
        codeStore.setLeafActiveTab(mixed.instanceId, mixed.groupId, mixed.entry.entryKey);
        codeStore.setActiveEditorGroup(mixed.instanceId, mixed.groupId);
        useWorkspacePlatformStore.getState().setActiveWorkspace(mixed.space.id);
        return true;
      }
      const ws = useWorkspacePlatformStore.getState();
      const targetWsId = ctx?.workspaceId ?? ws.activeWorkspaceId;
      const space = ws.getWorkspace(targetWsId);
      const tab = space?.openTabs.find((t) => t.kind === "viewer" && t.fileViewer && documentPathKey(t.fileViewer.path) === key);
      if (tab && space) {
        ws.setActiveWorkspaceTab(space.id, tab.id);
        return true;
      }
    }
    return false;
  },

  closeDoc(docKey, ctx) {
    const key = documentPathKey(docKey);
    if (!ctx || ctx.host === "explorer" || ctx.host === "notepad") {
      const ex = useExplorerStore.getState();
      const tab = ex.tabs.find((t) => t.fileViewer && workspaceMatches(t.fileWorkspace, ctx?.host) && documentPathKey(t.fileViewer.path) === key);
      if (tab) {
        ex.closeTab(tab.id);
        return true;
      }
    }
    if (!ctx || ctx.host === "main") {
      const app = useAppStore.getState();
      const tab = app.tabs.find((t) => t.type === "file-viewer" && t.fileViewer && documentPathKey(t.fileViewer.path) === key);
      if (tab) {
        app.removeTab(tab.id);
        return true;
      }
    }
    if (!ctx || ctx.host === "workspace") {
      const mixed = workspaceEntryByDocKey(ctx, key);
      if (mixed && mixed.groupId) {
        const groupId = mixed.groupId;
        const closeView = () => {
          const codeStore = useCodeWorkspaceStore.getState();
          codeStore.closeLayoutTabInLeaf(mixed.instanceId, groupId, mixed.entry.entryKey);
          const afterUi = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), mixed.instanceId);
          if (groupsContainingEntry(afterUi, mixed.entry.entryKey).length === 0) {
            codeStore.removeWorkspaceEntry(mixed.instanceId, mixed.entry.entryKey);
          }
        };
        // Another group still shows the document: only this view is released and
        // the shared session keeps its edits. The last view goes through the guard.
        const ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), mixed.instanceId);
        if (groupsContainingEntry(ui, mixed.entry.entryKey).some((id) => id !== groupId)) {
          closeView();
          return true;
        }
        const viewerInfo = {
          path: mixed.entry.path,
          kind: "text" as const,
          mode: "notepad" as const,
          source: mixed.entry.source ?? "local",
          title: mixed.entry.title,
        };
        guardViewerClose([viewerInfo], closeView);
        return true;
      }
      const ws = useWorkspacePlatformStore.getState();
      const targetWsId = ctx?.workspaceId ?? ws.activeWorkspaceId;
      const space = ws.getWorkspace(targetWsId);
      const tab = space?.openTabs.find((t) => t.kind === "viewer" && t.fileViewer && documentPathKey(t.fileViewer.path) === key);
      if (tab && space) {
        ws.closeWorkspaceTab(space.id, tab.id);
        return true;
      }
    }
    return false;
  },

  closeMany(docKeys, options) {
    const keySet = new Set(docKeys.map((k) => documentPathKey(k)));
    const keepPinned = options?.keepPinned !== false;
    if (!options?.host || options.host === "explorer" || options.host === "notepad") {
      const ex = useExplorerStore.getState();
      const ids = ex.tabs
        .filter((t) => t.fileViewer && workspaceMatches(t.fileWorkspace, options?.host) && keySet.has(documentPathKey(t.fileViewer.path)) && !(keepPinned && t.pinned))
        .map((t) => t.id);
      if (ids.length > 0) ex.closeTabs(ids);
    }
    if (!options?.host || options.host === "main") {
      const app = useAppStore.getState();
      const ids = app.tabs
        .filter((t) => t.type === "file-viewer" && t.fileViewer && keySet.has(documentPathKey(t.fileViewer.path)) && !(keepPinned && t.pinned))
        .map((t) => t.id);
      if (ids.length > 0) app.removeTabs(ids);
    }
    if (!options?.host || options.host === "workspace") {
      const ws = useWorkspacePlatformStore.getState();
      const targetWsId = options?.workspaceId ?? ws.activeWorkspaceId;
      const space = ws.getWorkspace(targetWsId);
      if (space) {
        const matched = space.openTabs.filter(
          (t) => t.kind === "viewer" && t.fileViewer && keySet.has(documentPathKey(t.fileViewer.path)),
        );
        guardViewerClose(matched.flatMap((tab) => tab.fileViewer ? [tab.fileViewer] : []), () => {
          for (const tab of matched) ws.closeWorkspaceTab(space.id, tab.id);
        });
      }
    }
  },

  listOpenDocs(ctx) {
    const docs = useDocumentStore.getState().documents;
    const refs: HostedDocRef[] = [];
    const seen = new Set<string>();

    const pushRef = (ref: Omit<HostedDocRef, "dirty" | "untitled">) => {
      if (seen.has(ref.docKey)) return;
      seen.add(ref.docKey);
      refs.push({
        ...ref,
        untitled: isUntitledKey(ref.docKey),
        dirty: Boolean(docs[ref.docKey]?.dirty),
      });
    };

    if (!ctx?.host || ctx.host === "explorer" || ctx.host === "notepad") {
      for (const tab of useExplorerStore.getState().tabs) {
        if (tab.fileViewer && workspaceMatches(tab.fileWorkspace, ctx?.host)) {
          const docKey = documentPathKey(tab.fileViewer.path);
          pushRef({
            tabId: tab.id,
            host: tab.fileWorkspace === "notepad" ? "notepad" : "explorer",
            docKey,
            path: tab.fileViewer.path,
            title: tab.fileViewer.title ?? tab.title ?? titleFromPath(tab.fileViewer.path),
            pinned: Boolean(tab.pinned),
          });
        }
      }
    }
    if (!ctx?.host || ctx.host === "main") {
      for (const tab of useAppStore.getState().tabs) {
        if (tab.type === "file-viewer" && tab.fileViewer) {
          const docKey = documentPathKey(tab.fileViewer.path);
          pushRef({
            tabId: tab.id,
            host: "main",
            docKey,
            path: tab.fileViewer.path,
            title: tab.fileViewer.title ?? tab.title ?? titleFromPath(tab.fileViewer.path),
            pinned: Boolean(tab.pinned),
          });
        }
      }
    }
    if (!ctx?.host || ctx.host === "workspace") {
      const ws = useWorkspacePlatformStore.getState();
      const space = ws.getWorkspace(ctx?.workspaceId ?? ws.activeWorkspaceId);
      if (space) {
        const instanceId = workspaceEditorInstanceId(space);
        const ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
        for (const group of Object.values(ui.editorGroups)) {
          for (const entryKey of group.openOrder) {
            const entry = ui.workspaceEntries[entryKey];
            if (!entry) continue;
            pushRef({
              tabId: entry.entryKey,
              host: "workspace",
              workspaceId: space.id,
              docKey: entry.docKey,
              path: entry.path,
              title: entry.title || titleFromPath(entry.path),
              pinned: group.pinnedKeys.includes(entryKey),
            });
          }
        }
      }
      for (const tab of space?.openTabs ?? []) {
        if (tab.kind === "viewer" && tab.fileViewer) {
          const docKey = documentPathKey(tab.fileViewer.path);
          pushRef({
            tabId: tab.id,
            host: "workspace",
            workspaceId: space?.id,
            docKey,
            path: tab.fileViewer.path,
            title: tab.fileViewer.title ?? tab.title ?? titleFromPath(tab.fileViewer.path),
            pinned: false,
          });
        }
      }
    }
    return refs;
  },

  getActiveDoc(ctx) {
    const all = this.listOpenDocs(ctx);
    const activeIds = new Set<string | null>([
      useExplorerStore.getState().activeTabId,
      useExplorerStore.getState().activeDocumentTabs.notepad ?? null,
      useAppStore.getState().activeTabId,
    ]);
    const ws = useWorkspacePlatformStore.getState();
    const space = ws.getWorkspace(ctx?.workspaceId ?? ws.activeWorkspaceId);
    if (space?.activeTabId) activeIds.add(space.activeTabId);
    if (space) {
      const ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), workspaceEditorInstanceId(space));
      if (ui.activeKey) activeIds.add(ui.activeKey);
    }
    return all.find((r) => activeIds.has(r.tabId)) ?? null;
  },

  rekeyDoc(oldKey, newPath, newTitle) {
    const oldNorm = documentPathKey(oldKey);
    const newNorm = documentPathKey(newPath);
    const title = newTitle || newPath.split(/[\\/]/).pop() || newPath;

    useNotepadStore.getState().rekeyDoc(oldNorm, newNorm, title);
    workspaceDocumentSessions.get(oldNorm)?.rekey(newPath, newNorm);

    // Update mixed-group workspace entries holding this document so Save As / Rename
    // refreshes the workspace tab title and path in-place.
    const codeState = useCodeWorkspaceStore.getState();
    for (const [instanceId, ui] of Object.entries(codeState.byInstanceId)) {
      for (const entry of Object.values(ui.workspaceEntries)) {
        if (entry.docKey === oldNorm) {
          codeState.upsertWorkspaceEntry(instanceId, {
            ...entry,
            path: newPath,
            docKey: newNorm,
            title,
            subtitle: newPath,
          });
        }
      }
    }

    useExplorerStore.setState((state) => ({
      tabs: state.tabs.map((t) =>
        t.fileViewer && documentPathKey(t.fileViewer.path) === oldNorm
          ? {
              ...t,
              title,
              fileViewer: { ...t.fileViewer, path: newPath, untitled: false, title },
            }
          : t,
      ),
    }));

    useAppStore.setState((state) => ({
      tabs: state.tabs.map((t) =>
        t.type === "file-viewer" && t.fileViewer && documentPathKey(t.fileViewer.path) === oldNorm
          ? {
              ...t,
              title,
              fileViewer: { ...t.fileViewer, path: newPath, untitled: false, title },
            }
          : t,
      ),
    }));

    useWorkspacePlatformStore.setState((state) => ({
      workspaces: state.workspaces.map((ws) => ({
        ...ws,
        openTabs: ws.openTabs.map((t) =>
          t.kind === "viewer" && t.fileViewer && documentPathKey(t.fileViewer.path) === oldNorm
            ? {
                ...t,
                title,
                fileViewer: { ...t.fileViewer, path: newPath, untitled: false, title },
              }
            : t,
        ),
      })),
    }));
  },

  pinDoc(docKey, pinned) {
    const key = documentPathKey(docKey);
    useExplorerStore.setState((state) => {
      const updated = state.tabs.map((t) => {
        if (!t.fileViewer || documentPathKey(t.fileViewer.path) !== key) return t;
        const nextPinned = pinned ?? !t.pinned;
        return { ...t, pinned: nextPinned };
      });
      const pinnedTabs = updated.filter((t) => t.pinned);
      const unpinnedTabs = updated.filter((t) => !t.pinned);
      return { tabs: [...pinnedTabs, ...unpinnedTabs] };
    });

    useAppStore.setState((state) => {
      const updated = state.tabs.map((t) => {
        if (t.type !== "file-viewer" || !t.fileViewer || documentPathKey(t.fileViewer.path) !== key) return t;
        const nextPinned = pinned ?? !t.pinned;
        return { ...t, pinned: nextPinned };
      });
      return { tabs: updated };
    });
  },
};

export function createHostContext(
  host?: "explorer" | "notepad",
  workspaceId?: string,
  workspaceView?: { groupId: string; viewId: string },
): NotepadHostContext {
  if (host) return { host };
  if (workspaceId) {
    return workspaceView
      ? { host: "workspace", workspaceId, groupId: workspaceView.groupId, viewId: workspaceView.viewId }
      : { host: "workspace", workspaceId };
  }
  return { host: "main" };
}
