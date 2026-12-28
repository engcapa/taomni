import { useEffect, useRef } from "react";
import { migrateLegacyViewerDrafts } from "../notepad/persistence/draftMigration";
import { loadSessionFromDisk } from "../notepad/persistence/sessionManager";
import { notepadBackupList, notepadBackupRead } from "../notepad/ipc";
import { useNotepadPreferences } from "../../stores/notepadPreferences";
import { useNotepadStore } from "../../stores/notepadStore";
import { useAppStore } from "../../stores/appStore";
import { useExplorerStore } from "../../stores/explorerStore";
import { useWorkspacePlatformStore } from "../../stores/workspacePlatformStore";
import { useDocumentStore } from "../../stores/documentStore";
import type { Tab } from "../../types";
import { convertLegacyViewerTabs, enqueuePendingLocalHtml, isRetiredPreviewViewer } from "./localHtmlRecovery";
import { classifyFile } from "./classifyFile";
import { isUntitledKey } from "./pathIdentity";

export const VIEWER_TABS_KEY = "taomni.viewer.tabs.v1";
interface Snapshot { tabs: Tab[]; activeTabId: string | null }
const restored = new WeakSet<Document>();
function read(): Snapshot {
  let raw: unknown = null;
  try { raw = JSON.parse(localStorage.getItem(VIEWER_TABS_KEY) ?? "{}"); } catch { raw = null; }
  const converted = convertLegacyViewerTabs(raw);
  if (converted.pending.length || converted.changed) {
    // Old HTML preview tabs become explicit pending local references; the
    // cleaned snapshot is written back only after the pending list committed.
    if (enqueuePendingLocalHtml(converted.pending)) {
      try { localStorage.setItem(VIEWER_TABS_KEY, JSON.stringify(converted.snapshot)); } catch { /* Retry next launch. */ }
    }
  }
  return converted.snapshot;
}

function untitledTabIds(): Set<string> {
  const tabs = [
    ...useAppStore.getState().tabs,
    ...useExplorerStore.getState().tabs,
    ...useWorkspacePlatformStore.getState().workspaces.flatMap(workspace => workspace.openTabs),
  ];
  const ids = new Set<string>();
  for (const tab of tabs) {
    const viewer = tab.fileViewer;
    if ("type" in tab ? tab.type !== "file-viewer" : tab.kind !== "viewer") continue;
    if (viewer && isUntitledKey(viewer.path) && (!viewer.source || viewer.source === "local")) {
      ids.add(viewer.path);
    }
  }
  return ids;
}

/** Durable local tab metadata is separate from bounded document drafts. Remote
 * copies, protocol tokens, clipboard bytes and temporary paths never recover. */
export function useViewerRecovery(): void {
  // Capture before sibling recovery effects run: Explorer may restore its own
  // fallback first, but a recorded foreground viewer must still win startup.
  const startup = useRef(useAppStore.getState());
  useEffect(() => {
    if (!restored.has(document)) {
      restored.add(document);
      const snapshot = read();
      const app = useAppStore.getState();
      const ids = new Set(app.tabs.map((tab) => tab.id));
      if (!app.tabs.some((tab) => tab.type === "file-viewer")) {
        const tabs = [...app.tabs, ...snapshot.tabs.filter((tab) => !ids.has(tab.id))];
        useAppStore.setState({ tabs });
        if (startup.current.activeSideTab === "home" && startup.current.tabs.every((tab) => tab.type === "welcome") && tabs.some((tab) => tab.id === snapshot.activeTabId)) {
          useAppStore.setState({ activeTabId: snapshot.activeTabId, activeSideTab: "sessions" });
        }
      }
      // A background viewer may have restored its tab without mounting the
      // editor yet. The original tab owns recovery even if it is closed while
      // the backup list is in flight. Do not recreate it in another workspace.
      const claimed = untitledTabIds();
      const owned = (id: string) => claimed.has(id)
        || Boolean(useDocumentStore.getState().documents[id]) || untitledTabIds().has(id);
      void migrateLegacyViewerDrafts().then(async () => {
        if (!useNotepadPreferences.getState().restoreSessionOnStartup) return;
        try {
          const backups = await notepadBackupList();
          const { openUntitledNotepadDocument } = await import("./index");
          for (const entry of backups) {
            if (isUntitledKey(entry.docId) && !owned(entry.docId)) {
              const loaded = await notepadBackupRead(entry.id);
              if (loaded.entry.id !== entry.id || loaded.entry.docId !== entry.docId
                || owned(entry.docId) || !useNotepadPreferences.getState().restoreSessionOnStartup) continue;
              openUntitledNotepadDocument({
                host: "main",
                docId: entry.docId,
                title: loaded.entry.name,
                content: loaded.content,
                encoding: loaded.entry.encoding,
                bom: loaded.entry.bom,
                eol: loaded.entry.eol === "CRLF" || loaded.entry.eol === "CR" ? loaded.entry.eol : "LF",
                dirty: true,
              });
              useDocumentStore.getState().applyRestoredBackup(entry.docId, {
                content: loaded.content,
                encoding: loaded.entry.encoding,
                bom: loaded.entry.bom,
                eol: loaded.entry.eol === "CRLF" || loaded.entry.eol === "CR" ? loaded.entry.eol : "LF",
                savedHash: "",
              });
              useNotepadStore.getState().patchDoc(entry.docId, { backupState: "saved" });
            }
          }
          const session = await loadSessionFromDisk(null).catch(() => null);
          if (session?.tabs.length) {
            const { openFile } = await import("./index");
            for (const tab of session.tabs) {
              if (!tab.untitled && tab.path && !useDocumentStore.getState().documents[tab.docKey]) {
                // A Notepad session entry for an HTML source draft must stay in
                // Notepad; never let the default HTML route send it to preview.
                await openFile(
                  { path: tab.path },
                  { context: "global", host: "explorer", ...(classifyFile(tab.path) === "html" ? { mode: "notepad" as const } : {}) },
                ).catch(() => undefined);
              }
            }
          }
        } catch {
          // Non-fatal startup recovery failure
        }
      });
    }
    let observed = localStorage.getItem(VIEWER_TABS_KEY);
    let replaced = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const flush = () => {
      if (timer) clearTimeout(timer);
      timer = undefined;
      try {
        if (replaced || localStorage.getItem(VIEWER_TABS_KEY) !== observed) { replaced = true; return; }
        const state = useAppStore.getState();
        const tabs = state.tabs.filter((tab) => tab.type === "file-viewer" && tab.fileViewer
          && (!tab.fileViewer.source || tab.fileViewer.source === "local")
          && !isRetiredPreviewViewer(tab.fileViewer));
        const activeTabId = ["sessions", "tools"].includes(state.activeSideTab) && tabs.some((tab) => tab.id === state.activeTabId) ? state.activeTabId : null;
        const serialized = JSON.stringify({ tabs, activeTabId });
        if (serialized !== observed) {
          localStorage.setItem(VIEWER_TABS_KEY, serialized);
          observed = serialized;
        }
        useDocumentStore.getState().flushDrafts();
      } catch { /* Document store exposes draft-storage failures in its banner. */ }
    };
    const schedule = () => { if (!timer) timer = setTimeout(flush, 150); };
    const unsubscribe = useAppStore.subscribe((state, previous) => { if (state.tabs !== previous.tabs || state.activeTabId !== previous.activeTabId || state.activeSideTab !== previous.activeSideTab) schedule(); });
    const unsubscribeWorkspace = useWorkspacePlatformStore.subscribe((state, previous) => {
      if (state.workspaces !== previous.workspaces) schedule();
    });
    const beforeUnload = (event: BeforeUnloadEvent) => {
      flush();
      const store = useDocumentStore.getState();
      if (Object.keys(store.moduleDrafts ?? {}).length || Object.values(store.documents).some((document) => document.dirty)) {
        event.preventDefault();
        event.returnValue = "";
      }
    };
    flush();
    window.addEventListener("pagehide", flush);
    window.addEventListener("beforeunload", beforeUnload);
    return () => { unsubscribe(); unsubscribeWorkspace(); window.removeEventListener("pagehide", flush); window.removeEventListener("beforeunload", beforeUnload); flush(); };
  }, []);
}
