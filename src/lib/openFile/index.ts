import { makeLooseFile } from "../../components/editor/workspace/model/files";
import { requestMarkdownJump } from "../markdownLinks";
import { useAppStore } from "../../stores/appStore";
import { useExplorerStore } from "../../stores/explorerStore";
import { useWorkspacePlatformStore } from "../../stores/workspacePlatformStore";
import { useDocumentStore } from "../../stores/documentStore";
import { useNotepadPreferences } from "../../stores/notepadPreferences";
import { nextUntitledName, useNotepadStore } from "../../stores/notepadStore";
import { useRecentFilesStore } from "../../stores/app/recentFiles";
import { explorerCanonicalPath } from "../explorer";
import { basename, sftpOpenPath } from "../sftp";
import { openPlatformCodeWorkspace } from "../openPlatformCodeWorkspace";
import { classifyFile, fileExtension, isDelimitedFile, supportsFileViewer } from "./classifyFile";
import { getFileHandler, UnavailableFileHandlerError } from "./handlers";
import { useFileOpenPreferences } from "./preferences";
import { documentPathKey, UNTITLED_KEY_PREFIX } from "./pathIdentity";
import type { FileViewerTabInfo } from "../../types";
import { activateCodeDocument, removeCleanViewerTabs } from "./codeDocumentOwner";
import { readViewerDrafts } from "../../stores/viewerDrafts";
import { isDocumentWorkspace } from "../documentWorkspaces";
import { openDocumentWorkspace } from "./openDocumentWorkspace";
import { documentProvider } from "./documentProvider";
import { isProjectXml } from "./projectXml";
import { workspaceEditorInstanceId } from "../workspaceRuntimeIdentity";
import { openLocalHtml } from "../browser/openLocalHtml";
import type { OpenLocalHtmlRequest } from "./localHtml";
import { openOfflineHtml, reuseOfflineHtml } from "./offlineHtml";
import { mailHtmlFailureLabel } from "./localHtmlMailError";
import {
  hasWorkspaceDocumentOpener,
  openWorkspaceDocument,
  type EditorKind,
  type Location,
  type WorkspaceOpenOrigin,
  type WorkspaceSplitDirection,
} from "./editorRouting";

export { classifyFile, fileExtension, supportsFileViewer } from "./classifyFile";
export type { FileKind } from "./classifyFile";
export {
  canSwitchEditorToCode,
  clampTextLocation,
  hasWorkspaceDocumentOpener,
  isTextReadableKind,
  normalizeLocationFromLsp,
  openWorkspaceDocument,
  registerWorkspaceDocumentOpener,
  resolveEditor,
  type EditorKind,
  type EditorResolution,
  type EditorResolutionAction,
  type EditorResolutionInput,
  type Location,
  type OpenOutcome,
  type WorkspaceDocumentOpener,
  type WorkspaceOpenOrigin,
  type WorkspaceOpenRequest,
  type WorkspaceSplitDirection,
} from "./editorRouting";
export {
  getFileHandler,
  isHandlerAvailable,
  isOfficeExtension,
  listFileHandlers,
  OFFICE_EXTENSIONS,
  registerFileHandler,
  UnavailableFileHandlerError,
} from "./handlers";
export interface OpenFileTarget {
  path: string;
  source?: "local" | "remote-temp" | "mail-attachment";
  readOnlyReason?: string;
}
export type OpenFileMode = "taomni" | "notepad" | "workspace" | "system" | "source" | "taoffice";
export interface OpenFileOptions {
  /** A queued open must not reactivate a document the user has left. */
  stillCurrent?: () => boolean;
  context: string;
  workspaceId?: string;
  mode?: OpenFileMode;
  /** Explicit internal editor override (distinct from `mode: "source"` text view). */
  editor?: EditorKind;
  groupId?: string;
  split?: WorkspaceSplitDirection;
  preview?: boolean;
  location?: Location;
  line?: number;
  alternate?: boolean;
  host?: "explorer";
}

function originFromOpenContext(context: string): WorkspaceOpenOrigin {
  if (context === "workspace-tree") return "tree";
  if (context === "workspace-file") return "picker";
  if (context === "terminal-link") return "terminal";
  if (context === "viewer-save-as" || context === "module") return "module";
  if (context === "search") return "search";
  if (context === "git") return "git";
  if (context === "markdown-link" || context === "link") return "link";
  if (context === "goto") return "goto";
  if (context === "history") return "history";
  if (context === "restore") return "restore";
  return "tree";
}
const opening = new Map<string, Promise<string | void>>();

function activateMain(id: string): string {
  const app = useAppStore.getState();
  app.clearTabFilter();
  if (app.activeSideTab !== "sessions") app.setActiveSideTab("sessions");
  app.setActiveTab(id);
  return id;
}
function existingViewer(key: string, workspaceId?: string): string | undefined {
  if (workspaceId) {
    const store = useWorkspacePlatformStore.getState();
    const tab = store.getWorkspace(workspaceId)?.openTabs.find((item) => item.kind === "viewer" && item.fileViewer && documentPathKey(item.fileViewer.path) === key);
    if (!tab) return;
    store.setActiveWorkspace(workspaceId);
    store.setActiveWorkspaceTab(workspaceId, tab.id);
    useAppStore.getState().setActiveSideTab("workspaces");
    return tab.id;
  }
  const tab = useAppStore.getState().tabs.find((item) => item.type === "file-viewer" && item.fileViewer && documentPathKey(item.fileViewer.path) === key);
  if (tab) return activateMain(tab.id);
}

function codeOwner(path: string, workspaceId?: string): { workspaceId: string; rootId: string; relative: string } | undefined {
  const key = documentPathKey(path);
  for (const workspace of useWorkspacePlatformStore.getState().workspaces) {
    if (workspaceId && workspace.id !== workspaceId) continue;
    for (const root of workspace.rootFolders) {
      const rootKey = documentPathKey(root.path);
      if (key.startsWith(`${rootKey}/`)) return { workspaceId: workspace.id, rootId: root.id, relative: path.replace(/\\/g, "/").slice(root.path.replace(/\\/g, "/").replace(/\/+$/, "").length + 1) };
    }
  }
}
function openCode(path: string, workspaceId?: string): string {
  const owner = codeOwner(path, workspaceId);
  if (owner) {
    const store = useWorkspacePlatformStore.getState();
    store.setActiveWorkspace(owner.workspaceId);
    const tab = store.openFileInWorkspace(owner.workspaceId, { rootId: owner.rootId, path: owner.relative });
    useAppStore.getState().setActiveSideTab("workspaces");
    return tab.id;
  }
  const { id } = makeLooseFile(path);
  return openPlatformCodeWorkspace({ repoRoot: "", name: basename(path), looseFiles: [{ id, name: basename(path), path }],
    initialFile: { kind: "loose", id, path } });
}

function collectOpenNotepadTitles(): string[] {
  const titles: string[] = [];
  for (const tab of useExplorerStore.getState().tabs) {
    if (tab.type === "file-viewer") titles.push(tab.title);
  }
  for (const tab of useAppStore.getState().tabs) {
    if (tab.type === "file-viewer") titles.push(tab.title);
  }
  for (const doc of Object.values(useNotepadStore.getState().docs)) {
    if (doc.titleHint) titles.push(doc.titleHint);
  }
  return titles;
}

/** Create a brand-new untitled document in Tao Notepad. */
export function openUntitledNotepadDocument(options: {
  host?: "explorer" | "main";
  workspaceId?: string;
  docId?: string;
  title?: string;
  content?: string;
  encoding?: string;
  bom?: boolean;
  eol?: "LF" | "CRLF" | "CR";
  dirty?: boolean;
} = {}): string {
  const docId = options.docId ?? `${UNTITLED_KEY_PREFIX}${crypto.randomUUID()}`;
  const prefs = useNotepadPreferences.getState();
  const title = options.title ?? nextUntitledName(prefs.untitledPattern, collectOpenNotepadTitles());
  useDocumentStore.getState().createUntitled(docId, {
    content: options.content ?? "",
    encoding: options.encoding ?? prefs.defaultEncoding,
    bom: options.bom ?? prefs.defaultEncoding.toUpperCase().includes("BOM"),
    eol: options.eol ?? prefs.defaultEol,
    dirty: options.dirty,
  });
  useNotepadStore.getState().ensureDoc(docId, title);
  const viewer: FileViewerTabInfo = {
    path: docId,
    kind: "text",
    mode: "notepad",
    source: "local",
    untitled: true,
    title,
  };
  if (options.host === "explorer") {
    useExplorerStore.getState().openTab({
      id: `explorer-viewer-${crypto.randomUUID()}`, type: "file-viewer", title, closable: true, fileViewer: viewer,
    }, true);
    useAppStore.getState().setActiveSideTab("explorer");
  } else {
    openDocumentWorkspace("notepad", viewer, title);
  }
  return docId;
}

export function openFile(target: OpenFileTarget | string, request: OpenFileOptions = { context: "global" }): Promise<string | void> {
  const input: OpenFileTarget = typeof target === "string" ? { path: target } : target;
  if (!input.path.trim()) return Promise.reject(new Error("not_found: File path is empty"));
  const fromExplorer = request.context === "explorer" || request.context.startsWith("explorer-");
  const options = fromExplorer ? { ...request, workspaceId: undefined, host: "explorer" as const } : request;
  const insideWorkspace = !!options.workspaceId && !options.alternate
    && (options.context === "workspace-tree" || options.context === "workspace-file");
  const scope = options.workspaceId ?? "main";
  const queueKey = scope;
  const previous = opening.get(queueKey) ?? Promise.resolve();
  const result = previous.catch(() => undefined).then(async () => {
    if (options.stillCurrent?.() === false) return;
    if (options.workspaceId && !fromExplorer && !options.alternate && options.mode !== "system") {
      const targetWorkspace = useWorkspacePlatformStore.getState().getWorkspace(options.workspaceId);
      if (!targetWorkspace) {
        throw new Error("Workspace closed or unavailable");
      }
      if (hasWorkspaceDocumentOpener(options.workspaceId)) {
        const location: Location | undefined = options.location
          ?? (options.line !== undefined ? { kind: "text", line: Math.max(1, options.line), column: 1 } : undefined);
        const explicitEditor: EditorKind | undefined = options.editor
          ?? (options.mode === "workspace" && classifyFile(input.path) === "html" ? "code"
            : options.mode === "notepad" || options.mode === "source" ? "notepad"
            : options.mode === "taoffice" ? "module"
            : undefined);
        const outcome = await openWorkspaceDocument({
          workspaceId: options.workspaceId,
          workspaceInstanceId: workspaceEditorInstanceId(targetWorkspace),
          target: { kind: "absolute", path: input.path },
          origin: originFromOpenContext(options.context),
          isCurrent: options.stillCurrent,
          editor: explicitEditor,
          groupId: options.groupId,
          split: options.split,
          preview: options.preview,
          location,
          readOnlyReason: input.readOnlyReason,
          source: input.source,
        });
        if (outcome.kind === "failed") {
          throw new Error(outcome.detail);
        }
        if (outcome.kind === "html-preview") {
          if (outcome.recentPath && !input.readOnlyReason && (!input.source || input.source === "local")) {
            useRecentFilesStore.getState().recordRecent(outcome.recentPath);
          }
          return outcome.previewRef;
        }
        if (outcome.kind !== "opened" && outcome.kind !== "reused") {
          return undefined;
        }
        if (!input.readOnlyReason && input.source !== "remote-temp" && input.source !== "mail-attachment") {
          useRecentFilesStore.getState().recordRecent(input.path);
        }
        return outcome.viewId;
      }
    }
    let path = input.path;
    try { path = await explorerCanonicalPath(path); } catch { /* Missing paths still have a recoverable viewer error state. */ }
    if (options.stillCurrent && !options.stillCurrent()) return;
    const preferences = useFileOpenPreferences.getState();
    const extension = fileExtension(input.path);
    let mode: OpenFileMode = options.mode ?? preferences.associations[extension] ?? preferences.defaultHandler;
    if (insideWorkspace && !options.mode) mode = "taomni";
    if (options.alternate) mode = mode === "system" ? "taomni" : "system";
    const projectXml = extension === "xml" && (mode === "taomni" || mode === "taoffice") && await isProjectXml(path);
    const classified = classifyFile(input.path);
    const provider = documentProvider(input.path, projectXml, mode === "taoffice" || insideWorkspace);
    const kind = projectXml || ((classified === "binary" || classified === "image") && provider) ? "document" : classified;
    // Explicit internal editor intent always bypasses the HTML preview route.
    if (kind === "html" && options.editor) {
      if (options.editor === "notepad") mode = "notepad";
      else if (options.editor === "code") mode = "workspace";
      else if (options.editor === "html") mode = "taomni";
    }

    const descriptor = mode === "source" ? getFileHandler("notepad") : getFileHandler(mode);
    if (descriptor && !descriptor.available()) {
      throw new UnavailableFileHandlerError(descriptor.id, descriptor.labelEn, path);
    }

    let explicitNotepad = mode === "notepad" || mode === "source";
    if (mode === "system" || (!insideWorkspace && !explicitNotepad && !supportsFileViewer(kind) && kind !== "source")) {
      return sftpOpenPath(path);
    }
    if (mode === "workspace" && (provider || (insideWorkspace && !codeOwner(path, options.workspaceId)))) mode = "taomni";

    const key = documentPathKey(path);
    const readOnlyReason = input.readOnlyReason ?? (input.source && input.source !== "local" ? "只读副本 / Read-only copy" : undefined);
    let resolvedViewerMode: FileViewerTabInfo["mode"] = mode === "source" ? "source" : mode === "notepad" ? "notepad" : "taomni";
    const useNotepad = explicitNotepad || (
      mode === "taomni" && !provider && kind === "text" && !options.workspaceId && !isDelimitedFile(input.path)
    );
    const workspace = useNotepad ? "notepad" : provider && isDocumentWorkspace(provider.slug) ? provider.slug : undefined;
    if (workspace && options.host !== "explorer" && (!options.workspaceId || (!insideWorkspace && options.context !== "viewer-save-as"))) {
      if (!fromExplorer && !explicitNotepad && workspace === "notepad" && !readOnlyReason && !useDocumentStore.getState().documents[key]?.dirty) {
        const code = activateCodeDocument(path);
        if (code) return code;
      }
      return openDocumentWorkspace(workspace, {
        path,
        originalPath: input.path,
        kind: workspace === "notepad" ? "text" : kind,
        mode: workspace === "notepad" ? (mode === "source" ? "source" : "notepad") : "taomni",
        readOnlyReason,
        source: input.source ?? "local",
      }, basename(path));
    }
    // All local entries must reactivate an existing offline document before
    // starting a distinct viewer. Mail retains its separate signed review.
    const openHtmlPreview = async (): Promise<string | void> => {
      if (options.context === "restore") return;
      const workspaceId = options.workspaceId;
      const current = () => (!workspaceId || !!useWorkspacePlatformStore.getState().getWorkspace(workspaceId))
        && options.stillCurrent?.() !== false;
      const selection: OpenLocalHtmlRequest = {
        documentKey: key,
        path,
        originalPath: input.path,
        source: input.source ?? "local",
        readOnlyReason,
        workspaceId,
        stillCurrent: current,
      };
      // Explorer's explicit Open with choice uses Core even on the first
      // open. Its older default and toolbar routes still own fresh legacy
      // tabs, but must never duplicate a live or detached Core document.
      const openWith = request.context === "explorer" && request.mode === "taomni";
      const legacyCandidate = fromExplorer && selection.source === "local" && !openWith;
      const initial = legacyCandidate ? await reuseOfflineHtml(selection) : await openOfflineHtml(selection);
      if (selection.source === "mail-attachment") {
        const label = !current() || initial.kind === "cancelled" || initial.kind === "stale" || initial.kind === "unowned"
          ? "html.mailNotOpened" : initial.kind === "failed" && mailHtmlFailureLabel(initial);
        if (label) {
          const { t } = await import("../i18n");
          throw new Error(t(label));
        }
      }
      if (!current()) return;
      const outcome = legacyCandidate && initial.kind === "unowned" ? await openLocalHtml(selection) : initial;
      if (outcome.kind === "failed") throw new Error(outcome.detail);
      if (outcome.kind !== "opened" && outcome.kind !== "reused") return undefined;
      if (!readOnlyReason && input.source !== "remote-temp" && input.source !== "mail-attachment") {
        useRecentFilesStore.getState().recordRecent(outcome.path || path);
      }
      return "previewRef" in outcome ? outcome.previewRef : outcome.reference;
    };
    if (kind === "html" && !explicitNotepad && (!options.editor || options.editor === "html" || options.editor === "code")) {
      if (mode === "taomni") return openHtmlPreview();
      if (mode === "workspace") {
        const hasDraft = Boolean(useDocumentStore.getState().documents[key]?.dirty || readViewerDrafts()[key]);
        if (readOnlyReason && !hasDraft) return openHtmlPreview();
        if (hasDraft) {
          // Never discard an unsaved HTML source draft to open the code editor:
          // keep editing the draft in Notepad/source mode.
          const existing = existingViewer(key, options.workspaceId);
          if (existing) return existing;
          mode = "source";
          explicitNotepad = true;
          resolvedViewerMode = "source";
        } else {
          if (!useDocumentStore.getState().documents[key] && readViewerDrafts()[key]) {
            await useDocumentStore.getState().open(path);
          }
          removeCleanViewerTabs(path);
          const code = (insideWorkspace ? undefined : activateCodeDocument(path)) ?? openCode(path, options.workspaceId);
          if (!readOnlyReason) useRecentFilesStore.getState().recordRecent(path);
          return code;
        }
      }
    }
    // Opening the next tab deactivates the link source synchronously. Publish
    // its destination before activation so source cleanup cannot lose the jump.
    if (kind === "markdown" && options.location && mode === "taomni") {
      if (options.stillCurrent?.() === false) return;
      if (options.location.kind === "heading") requestMarkdownJump(key, options.location.fragment);
      if (options.location.kind === "text") requestMarkdownJump(key, "", options.location.line);
    }
    const explorerHost = options.host === "explorer" || (!options.workspaceId && useAppStore.getState().activeSideTab === "explorer");
    if (explorerHost && (mode !== "workspace" || !options.mode)) {
      const explorer = useExplorerStore.getState();
      const existing = explorer.tabs.find((tab) => tab.type === "file-viewer" && !tab.fileWorkspace && tab.fileViewer && documentPathKey(tab.fileViewer.path) === key);
      if (existing) {
        if (!useDocumentStore.getState().documents[key]?.dirty && (options.mode === "source" || options.mode === "taomni" || options.mode === "notepad" || options.mode === "taoffice")) {
          explorer.updateViewerMode(existing.id, resolvedViewerMode);
        }
        explorer.setActiveTab(existing.id);
        useAppStore.getState().setActiveSideTab("explorer");
        if (!readOnlyReason) useRecentFilesStore.getState().recordRecent(path);
        return existing.id;
      }
      const id = `explorer-viewer-${crypto.randomUUID()}`;
      const viewer: FileViewerTabInfo = {
        path,
        originalPath: input.path,
        kind: (readOnlyReason && kind === "source") || explicitNotepad ? "text" : kind,
        mode: resolvedViewerMode,
        readOnlyReason,
        source: input.source ?? "local",
      };
      explorer.openTab({ id, type: "file-viewer", title: basename(path), closable: true, fileViewer: viewer }, true);
      useAppStore.getState().setActiveSideTab("explorer");
      if (!readOnlyReason) useRecentFilesStore.getState().recordRecent(path);
      return id;
    }
    if (options.context === "terminal-link") {
      const linked = existingViewer(key, options.workspaceId) ?? existingViewer(key);
      if (linked) return linked;
    }
    if (!readOnlyReason && (mode === "workspace" || (kind === "source" && !explicitNotepad))) {
      if (!useDocumentStore.getState().documents[key] && readViewerDrafts()[key]) {
        await useDocumentStore.getState().open(path);
      }
      const dirty = useDocumentStore.getState().documents[key];
      if (dirty?.dirty) {
        const activated = existingViewer(key, options.workspaceId) ?? existingViewer(key);
        if (activated) return activated;
        // Keep an unsaved HTML source draft in the text editor instead of
        // silently replacing it with a preview.
        mode = kind === "html" ? "source" : "taomni";
        if (mode === "source") explicitNotepad = true;
      } else {
        removeCleanViewerTabs(path);
        return (insideWorkspace ? undefined : activateCodeDocument(path)) ?? openCode(path, options.workspaceId);
      }
    }
    if (!insideWorkspace && !readOnlyReason && !useDocumentStore.getState().documents[key]?.dirty && !explicitNotepad) {
      const code = activateCodeDocument(path);
      if (code) return code;
    }
    const existing = existingViewer(key, options.workspaceId);
    if (existing) {
      if (!useDocumentStore.getState().documents[key]?.dirty && (options.mode === "source" || options.mode === "taomni" || options.mode === "notepad" || options.mode === "taoffice")) {
        const nextMode: FileViewerTabInfo["mode"] = options.mode === "source" ? "source" : options.mode === "notepad" ? "notepad" : "taomni";
        if (options.workspaceId) useWorkspacePlatformStore.setState((state) => ({ workspaces: state.workspaces.map((workspace) => workspace.id === options.workspaceId
          ? { ...workspace, openTabs: workspace.openTabs.map((tab) => tab.id === existing && tab.fileViewer ? { ...tab, fileViewer: { ...tab.fileViewer, mode: nextMode } } : tab) } : workspace) }));
        else useAppStore.setState((state) => ({ tabs: state.tabs.map((tab) => tab.id === existing && tab.fileViewer ? { ...tab, fileViewer: { ...tab.fileViewer, mode: nextMode } } : tab) }));
      }
      if (!readOnlyReason) useRecentFilesStore.getState().recordRecent(path);
      return existing;
    }
    const viewer: FileViewerTabInfo = {
      path,
      originalPath: input.path,
      kind: (readOnlyReason && kind === "source") || explicitNotepad ? "text" : kind,
      mode: mode === "source" ? "source" : mode === "notepad" ? "notepad" : "taomni",
      readOnlyReason,
      source: input.source ?? "local",
    };
    if (options.workspaceId) {
      const store = useWorkspacePlatformStore.getState();
      store.setActiveWorkspace(options.workspaceId);
      const tab = store.openViewerTab(options.workspaceId, viewer);
      useAppStore.getState().setActiveSideTab("workspaces");
      if (!readOnlyReason) useRecentFilesStore.getState().recordRecent(path);
      return tab.id;
    }
    const app = useAppStore.getState();
    const activeIndex = app.tabs.findIndex((tab) => tab.id === app.activeTabId);
    const id = `viewer-${crypto.randomUUID()}`;
    app.addTab({ id, type: "file-viewer", title: basename(path), closable: true, fileViewer: viewer });
    if (activeIndex >= 0) useAppStore.getState().moveTabToIndex(id, activeIndex + 1);
    if (!readOnlyReason) useRecentFilesStore.getState().recordRecent(path);
    return activateMain(id);
  });
  opening.set(queueKey, result);
  void result.finally(() => { if (opening.get(queueKey) === result) opening.delete(queueKey); }).catch(() => {});
  return result;
}
