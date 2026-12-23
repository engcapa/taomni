import { useModuleDocumentFocus } from "./useModuleDocumentFocus";
import { useModuleWindowTransfer } from "./useModuleWindowTransfer";
import { useEffect, useId, useMemo, useRef, useState } from "react";
import { FileText, Package, Shield } from "lucide-react";
import type { FileViewerTabInfo, Tab } from "../../types";
import type { DocumentWorkspace } from "../../lib/documentWorkspaces";
import { readDocumentSystemFont } from "../../lib/openFile/documentSystemFont";
import { usesEditLease, usesOriginalSave } from "../../lib/openFile/moduleOriginalSave";
import { fileExtension } from "../../lib/openFile/classifyFile";
import { documentProvider } from "../../lib/openFile/documentProvider";
import { usePluginFrontendRegistry } from "../../lib/usePluginFrontendRegistry";
import { usePluginFrontendStore } from "../../stores/pluginFrontendStore";
import { useModuleMarketplaceStore } from "../../stores/moduleMarketplaceStore";
import { openSettingsSection } from "../../lib/settingsNavigation";
import { releasePluginTransfer, stagePluginDocumentTransfer } from "../../lib/ipc/plugin";
import { getAppPlatform, isTauriRuntime, type AppPlatform } from "../../lib/runtime";
import { basename, sftpOpenPath } from "../../lib/sftp";
import { moduleCopyExtensions, openDocumentMedia, readModuleDocument, saveModuleDocumentCopy, selectModuleDocumentPicture, selectModuleProjectWorkbook, type MediaSourceLease, type ModuleSaveCopyOptions } from "../../lib/openFile/mediaStream";
import { trackModuleDocumentDraft, viewerHasChanges } from "../../lib/openFile/closeGuard";
import { editDocumentError, openModuleDocumentEdit, type DocumentDraftEntry, type DocumentDraftVersion, type DocumentEditLease } from "../../lib/openFile/documentEdit";
import { officeOpenBytes } from "../../lib/openFile/preferences";
import { openFile } from "../../lib/openFile";
import { activateDocumentWorkspaceTab } from "../../lib/openFile/openDocumentWorkspace";
import { chooseWorkspaceDocument } from "../../lib/openFile/chooseWorkspaceDocument";
import { createWorkspaceDocument, workspaceCreateType } from "../../lib/openFile/createWorkspaceDocument";
import { viewerCreateTemp, viewerReleaseTemp } from "../../lib/viewer";
import { useDocumentStore, type ModuleDocumentDraft } from "../../stores/documentStore";
import { activeFileWorkspaceTab, useExplorerStore } from "../../stores/explorerStore";
import { documentPathKey } from "../../lib/openFile/pathIdentity";
import { PluginTabPane } from "../plugins/PluginTabPane";
import { DocumentRecoveryDialogs } from "./DocumentRecoveryDialogs";
import { useViewerLabels } from "./viewerLabels";
import {
  isDraftVersionDismissed,
  markDraftVersionDismissed,
  moduleDocumentSessionKey,
  setDocumentBusyOperation,
  setDocumentUnlockedState,
  useModuleDocumentEditOwner,
} from "./useModuleDocumentEditOwner";
import { useWorkspacePlatformStore } from "../../stores/workspacePlatformStore";
import { selectCodeWorkspaceUi, useCodeWorkspaceStore } from "../../stores/codeWorkspaceStore";
import { workspaceEditorInstanceId } from "../../lib/workspaceRuntimeIdentity";
import { useAppStore } from "../../stores/appStore";
import "./moduleDocument.css";

export interface WorkspaceDocumentEntry {
  id: string;
  title: string;
  active: boolean;
  dirty: boolean;
}

const EMPTY_TABS: Tab[] = [];
const EMPTY_MODULE_DRAFTS: Record<string, ModuleDocumentDraft> = {};
const EMPTY_TEXT_DOCUMENTS: ReturnType<typeof useDocumentStore.getState>["documents"] = {};

/** The renderer receives operations bound to this document, never a general path reader. */
export interface ModuleDocumentInput {
  pdfSurface?: HTMLDivElement | null;
  recoveryOpen?: boolean;
  workspaceDocuments?: readonly WorkspaceDocumentEntry[];
  onExportBusyChange?: (busy: boolean) => void;
  onUnlockedChange?: (unlocked: boolean) => void;
  document: {
    name: string;
    extension: string;
    platform: AppPlatform;
    readOnly: boolean;
    maxOpenBytes?: number;
    craftRuntimeScope?: string;
    read: () => Promise<Blob>;
    stageTransferInput?: () => Promise<{ token: string; size: number; release: () => void }>;
    readOriginal?: () => Promise<Blob>;
    openDocument?: (trigger: HTMLIFrameElement) => Promise<void>;
    createDocument?: (trigger: HTMLIFrameElement) => Promise<void>;
    openLastCopy?: () => Promise<void>;
    downloadOnly?: boolean;
    closeDocument?: (trigger: HTMLIFrameElement, all?: boolean) => void;
    switchDocument?: (tabId: string) => void;
    readSystemFont?: typeof readDocumentSystemFont;
    saveCopy?: (bytes: Uint8Array, options?: ModuleSaveCopyOptions) => Promise<string | null>;
    choosePicture?: () => Promise<File | null>;
    chooseProjectWorkbook?: () => Promise<File | null>;
    saveOriginal?: DocumentEditLease["commit"];
    openDiskVersion?: () => Promise<void>;
    revealSaveConflict?: () => void;
    openRecovery?: () => void;
    openDrafts?: () => void;
    drafts?: DocumentEditLease["drafts"];
    recovered?: DocumentDraftVersion;
    copyExtensions?: ReturnType<typeof moduleCopyExtensions>;
    trackDraft?: (draft: Omit<ModuleDocumentDraft, "path">) => () => void;
    openMedia: (mime: string) => Promise<MediaSourceLease>;
    openSystem: () => Promise<void>;
  };
}

export function ModuleDocumentPane({ viewer, host, active, visible, pdfSurface, workspaceTab, workspaceId, onLocateOriginalView }: {
  host?: "explorer";
  visible?: boolean;
  viewer: FileViewerTabInfo;
  active: boolean;
  pdfSurface?: HTMLDivElement | null;
  workspaceTab?: { id: string; workspace: DocumentWorkspace };
  workspaceId?: string;
  onLocateOriginalView?: () => void;
}) {
  const label = useViewerLabels();
  const rootRef = useRef<HTMLElement>(null);
  const currentViewer = useRef(viewer);
  currentViewer.current = viewer;
  const activePane = useRef(active);
  activePane.current = active;
  const currentLabel = useRef(label);
  currentLabel.current = label;
  const id = useId();
  useModuleMarketplaceStore((store) => store.catalog);
  const isDocument = viewer.kind === "document";
  const provider = documentProvider(viewer.path, isDocument, isDocument);
  const slug = provider?.slug ?? "";
  const craftWorkspace = slug === "taoffice-word" || slug === "taoffice-excel" || slug === "taoffice-ppt" || slug === "taoffice-pdf" ? slug : undefined;
  const conflictWorkspace = slug === "taoffice-visio" || slug === "taoffice-project" ? slug : craftWorkspace;
  const state = usePluginFrontendRegistry(slug || undefined);
  const extension = fileExtension(viewer.path);
  const name = basename(viewer.path);
  const record = state.records[slug];
  const epoch = state.epochs[slug] ?? 0;
  const version = record?.manifest?.version;
  const permitted = record?.manifest?.permissions.includes("fs.readUserFile") === true;
  const enabled = permitted && state.status === "ready" && record?.lifecycle === "enabled"
    && record.manifest?.document?.extensions.includes(extension) === true;
  const [input, setInput] = useState<ModuleDocumentInput>();
  const [error, setError] = useState("");
  const [editNotice, setEditNotice] = useState("");
  const [revision, reload] = useState(0);
  const [editLease, setEditLease] = useState<DocumentEditLease>();
  const [recovery, setRecovery] = useState<{
    view: "backups" | "drafts";
    returnFocus: HTMLElement | null;
    entries?: DocumentDraftEntry[];
  }>();
  const { destination, pending } = useModuleWindowTransfer(viewer, slug, editLease);
  const discovered = useRef<DocumentEditLease | null>(null);
  const macroReadOnly = extension === "docm" || extension === "xlsm";
  const intrinsicReadOnlyReason = viewer.readOnlyReason || (macroReadOnly
    ? label("只读预览（包含宏的文件）", "Read-only preview for macro-enabled files") : undefined);
  const path = viewer.path;
  const intrinsicallyReadOnly = !!intrinsicReadOnlyReason || (!!viewer.source && viewer.source !== "local");
  const ownsEditor = useModuleDocumentEditOwner(path, slug, enabled && !intrinsicallyReadOnly);
  const readOnly = intrinsicallyReadOnly || (enabled && ownsEditor === false);
  const readOnlyReason = intrinsicReadOnlyReason || (!intrinsicallyReadOnly && readOnly
    ? label("此文档已在另一个标签页中编辑", "This document is already open for editing in another tab") : undefined);
  const originalPath = viewer.originalPath ?? path;
  const declaredWrite = record?.manifest?.backupPaths.includes(`plugins/${slug}/data/document-versions`) === true;
  const declaredDrafts = record?.manifest?.backupPaths.includes(`plugins/${slug}/data/document-drafts`) === true;
  const workspaceTabId = workspaceTab?.id;
  const workspaceScope = workspaceTab?.workspace;
  const explorerTabs = useExplorerStore((store) => workspaceScope && craftWorkspace ? store.tabs : EMPTY_TABS);
  const activeWorkspaceTabId = useExplorerStore((store) => workspaceScope && craftWorkspace ? activeFileWorkspaceTab(store, workspaceScope) : null);
  const moduleDrafts = useDocumentStore((store) => workspaceScope && craftWorkspace ? store.moduleDrafts : EMPTY_MODULE_DRAFTS);
  const textDocuments = useDocumentStore((store) => workspaceScope && craftWorkspace ? store.documents : EMPTY_TEXT_DOCUMENTS);
  const previousDocuments = useRef<readonly WorkspaceDocumentEntry[]>([]);
  const workspaceDocuments = useMemo(() => {
    if (!workspaceScope || !craftWorkspace) return undefined;
    const snapshot = { moduleDrafts, documents: textDocuments } as ReturnType<typeof useDocumentStore.getState>;
    const next = explorerTabs
      .filter((tab) => tab.fileWorkspace === workspaceScope)
      .map((tab) => ({
        id: tab.id,
        title: tab.title,
        active: tab.id === activeWorkspaceTabId,
        dirty: Boolean(tab.fileViewer && viewerHasChanges(tab.fileViewer, snapshot)),
      }));
    const prev = previousDocuments.current;
    if (prev.length === next.length && prev.every((item, index) => item.id === next[index].id
      && item.title === next[index].title && item.active === next[index].active && item.dirty === next[index].dirty)) {
      return prev;
    }
    previousDocuments.current = next;
    return next;
  }, [workspaceScope, craftWorkspace, explorerTabs, activeWorkspaceTabId, moduleDrafts, textDocuments]);

  useEffect(() => {
    setError("");
    setEditNotice("");
    setInput(undefined);
    setEditLease(undefined);
    setRecovery(undefined);
    if (!enabled || !version || ownsEditor === undefined) return;
    const maxBytes = officeOpenBytes();
    let alive = true;
    const ensureCurrent = () => {
      const current = usePluginFrontendStore.getState();
      if (!alive || current.status !== "ready" || current.pending.has(slug) || (current.epochs[slug] ?? 0) !== epoch
        || current.records[slug]?.lifecycle !== "enabled" || current.records[slug]?.manifest?.version !== version) {
        throw new DOMException("Document was closed or its module changed", "AbortError");
      }
    };
    const leases = new Set<MediaSourceLease>();
    const drafts = new Set<() => void>();
    const transfers = new Set<string>();
    let editLease: DocumentEditLease | undefined;
    const trackDraft = readOnly ? undefined : (draft: Omit<ModuleDocumentDraft, "path">) => {
      ensureCurrent();
      const release = trackModuleDocumentDraft({ path, ...draft, get owner() { return currentViewer.current; } });
      drafts.add(release);
      return () => { if (drafts.delete(release)) release(); };
    };
    const canSaveOriginal = declaredWrite && usesOriginalSave(slug, version, extension);
    const initialize = async () => {
      if (!readOnly && (canSaveOriginal || declaredDrafts && usesEditLease(slug, version, extension))) {
        try {
          editLease = await openModuleDocumentEdit(originalPath, slug, version, declaredDrafts, maxBytes);
          if (!alive) { editLease.close(); return; }
          if (editLease.recoveryError) setEditNotice(editLease.recoveryError);
        } catch (failure) {
          if (!alive) return;
          setEditNotice(editDocumentError(failure));
        }
      }
      if (!alive) return;
      const nativeEdit = editLease;
      let restored: { blob: Blob; version: DocumentDraftVersion } | undefined;
      const transfer = pending.current;
      if (transfer?.path === path && nativeEdit?.drafts) {
        const blob = await nativeEdit.drafts.read(transfer.version, true);
        if (!alive) return;
        restored = { blob, version: transfer.version };
        discovered.current = nativeEdit;
        pending.current = null;
      }
      const original = canSaveOriginal && nativeEdit?.originalWrite !== false ? nativeEdit : undefined;
      let lastCopy: string | undefined;
      setEditLease(nativeEdit);
      setInput({
        document: {
          name, extension, platform: getAppPlatform(), readOnly, maxOpenBytes: maxBytes, trackDraft,
          craftRuntimeScope: craftWorkspace && `${slug}/${version}/${epoch}`,
          openDocument: craftWorkspace
            ? async (trigger) => {
              const current = () => {
                if (!activePane.current || !trigger.isConnected) return false;
                try { ensureCurrent(); return true; } catch { return false; }
              };
              await chooseWorkspaceDocument(craftWorkspace, trigger, current, currentLabel.current, workspaceId, host);
            } : undefined,
          // Editor "New" commands open a separate tab; they never replace this tab's document.
          createDocument: craftWorkspace && workspaceCreateType(craftWorkspace)
            ? async (trigger) => {
              const current = () => {
                if (!activePane.current || !trigger.isConnected) return false;
                try { ensureCurrent(); return true; } catch { return false; }
              };
              await createWorkspaceDocument(craftWorkspace, trigger, current, currentLabel.current,
                { workspaceId, host, nearPath: originalPath });
            } : undefined,
          closeDocument: craftWorkspace && workspaceTabId && workspaceScope
            ? (trigger, all = false) => {
              if (!activePane.current || !trigger.isConnected) return;
              try { ensureCurrent(); } catch { return; }
              const store = useExplorerStore.getState();
              if (all) {
                const ids = store.tabs
                  .filter((tab) => tab.fileWorkspace === workspaceScope)
                  .map((tab) => tab.id);
                if (ids.length) store.closeTabs(ids, trigger);
                return;
              }
              if (store.tabs.some((tab) => tab.id === workspaceTabId && tab.fileWorkspace === workspaceScope)) {
                store.closeTab(workspaceTabId, trigger);
              }
            } : undefined,
          switchDocument: craftWorkspace && workspaceTabId && workspaceScope
            ? (tabId) => {
              if (!activePane.current) return;
              try { ensureCurrent(); } catch { return; }
              const store = useExplorerStore.getState();
              const target = store.tabs.find((tab) => tab.id === tabId && tab.fileWorkspace === workspaceScope);
              if (target) store.setActiveTab(target.id);
            } : undefined,
          readSystemFont: craftWorkspace && isTauriRuntime()
            ? async (family, style) => {
              ensureCurrent();
              const bytes = await readDocumentSystemFont(family, style);
              ensureCurrent();
              return bytes;
            } : undefined,
          saveOriginal: original && (async (request) => {
            ensureCurrent();
            const sessionKey = moduleDocumentSessionKey(path, slug);
            const opId = `save-original:${id}:${crypto.randomUUID()}`;
            setDocumentBusyOperation(sessionKey, opId, true);
            try {
              return await original.commit(request);
            } finally {
              setDocumentBusyOperation(sessionKey, opId, false);
            }
          }),
          drafts: nativeEdit?.drafts,
          openRecovery: original?.backup && (() => {
            ensureCurrent();
            setRecovery({ view: "backups", returnFocus: document.activeElement as HTMLElement });
          }),
          openDrafts: nativeEdit?.drafts && (() => {
            ensureCurrent();
            const returnFocus = document.activeElement as HTMLElement;
            void nativeEdit.drafts!.list().then((entries) => {
              ensureCurrent();
              setRecovery({ view: "drafts", returnFocus, entries });
            }).catch((reason) => { if (alive) setEditNotice(editDocumentError(reason)); });
          }),
          openDiskVersion: original && (async () => {
            ensureCurrent();
            const observed = await readModuleDocument(path, slug, version, maxBytes);
            ensureCurrent();
            await openReadOnlyDocument(currentViewer.current, name, new Uint8Array(await observed.arrayBuffer()), label("磁盘版本，只读", "Disk version, read only"), ensureCurrent);
          }),
          revealSaveConflict: conflictWorkspace && (() => {
            if (activePane.current) return;
            if (host === "explorer") {
              const explorer = useExplorerStore.getState();
              const tab = explorer.tabs.find((entry) => entry.fileViewer === currentViewer.current);
              if (tab) {
                explorer.setActiveTab(tab.id);
                useAppStore.getState().setActiveSideTab("explorer");
              }
              return;
            }
            if (!workspaceId) {
              activateDocumentWorkspaceTab(conflictWorkspace, path);
              return;
            }
            const store = useWorkspacePlatformStore.getState();
            const space = store.getWorkspace(workspaceId);
            if (space) {
              const instanceId = workspaceEditorInstanceId(space);
              const ui = selectCodeWorkspaceUi(useCodeWorkspaceStore.getState(), instanceId);
              const pathKey = documentPathKey(path);
              const entry = Object.values(ui.workspaceEntries).find((item) => item.docKey === pathKey);
              if (entry) {
                const groupId = Object.values(ui.editorGroups).find((g) => g.openOrder.includes(entry.entryKey))?.id;
                if (groupId) {
                  useCodeWorkspaceStore.getState().setLeafActiveTab(instanceId, groupId, entry.entryKey);
                  useCodeWorkspaceStore.getState().setActiveEditorGroup(instanceId, groupId);
                  store.setActiveWorkspace(workspaceId);
                  useAppStore.getState().setActiveSideTab("workspaces");
                  return;
                }
              }
            }
            const tab = space?.openTabs.find((item) => item.fileViewer?.path === path);
            if (tab) {
              store.setActiveWorkspace(workspaceId);
              store.setActiveWorkspaceTab(workspaceId, tab.id);
              useAppStore.getState().setActiveSideTab("workspaces");
            }
          }),
          copyExtensions: readOnly ? undefined : moduleCopyExtensions(slug),
          downloadOnly: !isTauriRuntime(),
          openLastCopy: !readOnly && isTauriRuntime() && craftWorkspace ? async () => {
            ensureCurrent();
            const saved = lastCopy;
            if (!saved || !activePane.current) return;
            await openFile(saved, {
              context: workspaceId ? "workspace-file" : "document-workspace",
              workspaceId, host, mode: "taoffice",
              stillCurrent: () => {
                ensureCurrent();
                return saved === lastCopy && activePane.current;
              },
            });
          } : undefined,
          saveCopy: readOnly ? undefined : async (bytes, options) => {
            ensureCurrent();
            const sessionKey = moduleDocumentSessionKey(path, slug);
            const opId = `save-copy:${id}:${crypto.randomUUID()}`;
            setDocumentBusyOperation(sessionKey, opId, true);
            try {
              const saved = await saveModuleDocumentCopy(path, name, slug, version, bytes, options);
              if (saved && !options?.extension && !options?.pdfExportName) lastCopy = saved;
              return saved;
            } finally {
              setDocumentBusyOperation(sessionKey, opId, false);
            }
          },
          choosePicture: !readOnly && slug === "taoffice-ppt" && isTauriRuntime() ? async () => {
            ensureCurrent();
            const selected = await selectModuleDocumentPicture(path, version);
            ensureCurrent();
            return selected;
          } : undefined,
          chooseProjectWorkbook: !readOnly && slug === "taoffice-project" && isTauriRuntime() ? async () => {
            ensureCurrent();
            const selected = await selectModuleProjectWorkbook(path, version, maxBytes);
            ensureCurrent();
            return selected;
          } : undefined,
          openMedia: async (mime) => {
            ensureCurrent();
            const lease = await openDocumentMedia(path, mime, slug, version, maxBytes);
            try { ensureCurrent(); } catch (error) { lease.close(); throw error; }
            leases.add(lease);
            return { url: lease.url, close: () => { if (leases.delete(lease)) lease.close(); } };
          },
          openSystem: async () => {
            ensureCurrent();
            await sftpOpenPath(path);
          },
          recovered: restored?.version,
          readOriginal: restored && nativeEdit ? async () => nativeEdit.initial : undefined,
          read: async () => {
            if (restored) return restored.blob;
            ensureCurrent();
            if (nativeEdit) return nativeEdit.initial;
            const data = await readModuleDocument(path, slug, version, maxBytes);
            ensureCurrent();
            return data;
          },
          stageTransferInput: slug === "taoffice-project" && isTauriRuntime() ? async () => {
            ensureCurrent();
            const staged = await stagePluginDocumentTransfer(path, slug, version, maxBytes);
            try { ensureCurrent(); } catch (error) {
              void releasePluginTransfer(slug, staged.token).catch(() => {});
              throw error;
            }
            transfers.add(staged.token);
            return {
              token: staged.token,
              size: staged.size,
              release: () => {
                if (transfers.delete(staged.token)) void releasePluginTransfer(slug, staged.token).catch(() => {});
              },
            };
          } : undefined,
        },
      });
    };
    void initialize().catch((reason) => { if (alive) setError(editDocumentError(reason)); });
    return () => {
      alive = false;
      editLease?.close();
      for (const lease of leases) lease.close();
      leases.clear();
      for (const release of drafts) release();
      drafts.clear();
      for (const token of transfers) void releasePluginTransfer(slug, token).catch(() => {});
      transfers.clear();
    };
  }, [enabled, path, originalPath, name, extension, slug, craftWorkspace, conflictWorkspace, host, workspaceId, workspaceTabId, workspaceScope, epoch, version, ownsEditor, readOnly, declaredWrite, declaredDrafts, revision, destination, pending]);

  const draftSignature = (entries: DocumentDraftEntry[]) =>
    entries
      .map((entry) => `${entry.draftId}:${entry.version?.revision ?? "err"}:${entry.version?.updatedAt ?? 0}:${entry.version?.checksum ?? ""}`)
      .join("|");

  useEffect(() => {
    if (!active || !editLease?.drafts || discovered.current === editLease) return;
    let alive = true;
    const sessionKey = moduleDocumentSessionKey(path, slug);
    void editLease.drafts.list().then((entries) => {
      if (!alive) return;
      discovered.current = editLease;
      if (entries.length && !isDraftVersionDismissed(sessionKey, draftSignature(entries))) {
        setRecovery({ view: "drafts", returnFocus: document.activeElement as HTMLElement, entries });
      }
    }).catch((reason) => { if (alive) setEditNotice(editDocumentError(reason)); });
    return () => { alive = false; };
  }, [active, editLease, path, slug]);

  async function preserveEdits() {
    const draft = useDocumentStore.getState().moduleDrafts[documentPathKey(path)];
    if (draft && (!draft.keep || !(await draft.keep()))) {
      throw new Error(label("请先保存当前未保存的更改。", "Save the current edits before restoring a version."));
    }
  }

  const systemAction = <button type="button" className="taomni-btn" data-testid="document-open-system"
    onClick={() => { setError(""); void sftpOpenPath(path).catch((reason) => setError(String(reason))); }}>
    {label("用系统应用打开", "Open in system app")}
  </button>;
  useModuleDocumentFocus({
    active,
    blocked: !enabled || !input || Boolean(recovery) || (!intrinsicallyReadOnly && readOnly),
    rootRef,
    pdfSurface,
    slug,
    readyKey: `${path}:${revision}:${epoch}`,
  });
  const loading = state.status === "idle" || state.status === "loading";
  const unavailable = record?.lifecycle === "disabled" ? label("已禁用", "is disabled")
    : record?.lifecycle === "enabled" && !permitted ? label("没有读取所选文件的权限", "does not have permission to read the selected file")
    : record?.lifecycle === "enabled" ? label("不支持此扩展名", "does not support this extension")
    : record?.lifecycle === "installed" ? label("尚未启用", "is not enabled") : label("尚未安装", "is not installed");
  return <section ref={rootRef} className="fv module-document" data-testid="file-viewer" data-active={active}
    data-kind={viewer.kind} data-path={path} data-module={slug} aria-label={name}>
    {readOnly && <div className="fv-banner info" role="status" data-testid="document-readonly">
      <Shield size={16} aria-hidden="true" />
      <span>{readOnlyReason || label("只读副本", "Read-only copy")}</span>
      {!intrinsicallyReadOnly && onLocateOriginalView && (
        <button type="button" className="fv-button outline" data-testid="document-locate-original" onClick={onLocateOriginalView}>
          {label("定位原视图", "Locate original view")}
        </button>
      )}
    </div>}
    {editNotice && <p data-testid="document-original-save-notice" className="fv-banner warn" role="status">{label("原路径保存状态", "Original save status")} · {editNotice}</p>}
    {editLease && input?.document.saveCopy && recovery && <DocumentRecoveryDialogs
      {...recovery} name={name} path={originalPath} lease={editLease} onClose={() => {
        if (recovery.view === "drafts" && recovery.entries?.length) {
          markDraftVersionDismissed(moduleDocumentSessionKey(path, slug), draftSignature(recovery.entries));
        }
        setRecovery(undefined);
      }}
      preserveEdits={preserveEdits} saveCopy={input.document.saveCopy}
      reload={() => { setRecovery(undefined); reload((value) => value + 1); }}
      openReadOnly={async (blob) => openReadOnlyDocument(currentViewer.current, name, new Uint8Array(await blob.arrayBuffer()),
        label("草稿，只读", "Draft, read only"))}
      resume={(blob, recovered) => {
        setInput((current) => current && { document: {
          ...current.document, readOriginal: current.document.readOriginal ?? current.document.read,
          read: async () => blob, recovered,
        } });
        setRecovery(undefined);
      }} />}
    {enabled && input ? <div className="min-h-0 flex-1" inert={!intrinsicallyReadOnly && readOnly}>
      <PluginTabPane<ModuleDocumentInput> key={destination ? "child" : "home"} tab={{ id, plugin: { slug, kind: "document" } }}
      active={visible ?? active} componentProps={slug === "taoffice-pdf"
        ? {
          ...input,
          pdfSurface,
          recoveryOpen: !!recovery,
          workspaceDocuments,
          onExportBusyChange: (busy: boolean) =>
            setDocumentBusyOperation(moduleDocumentSessionKey(path, slug), `pdf-export:${id}`, busy),
          onUnlockedChange: (unlocked: boolean) =>
            setDocumentUnlockedState(moduleDocumentSessionKey(path, slug), unlocked),
        }
        : workspaceDocuments ? { ...input, workspaceDocuments } : input} unavailableActions={systemAction}
      onOpenSettings={() => openSettingsSection("module-store")} />
    </div>
      : loading || enabled ? <span role="status">{loading
        ? label("正在读取模块状态…", "Checking module status…")
        : label("正在打开文档…", "Opening document…")}</span>
      : <div className="module-document-empty" data-testid="document-module-state">
        <FileText aria-hidden="true" />
        <h2>{name}</h2>
        {state.status === "failed" ? <p role="alert">{label("无法读取模块状态", "Cannot read module status")} · {state.error}</p>
          : <p>{provider?.name ?? extension} {unavailable}</p>}
        <div className="module-document-actions">
          {state.status === "failed" && <button type="button" className="taomni-btn" onClick={() => void state.refresh(slug)}>
            {label("重试", "Retry")}</button>}
          <button type="button" className="taomni-btn" data-testid="document-open-store" onClick={() => openSettingsSection("module-store")}>
            <Package size={16} aria-hidden="true" />{label("打开模块商店", "Open module store")}</button>
          {systemAction}
        </div>
      </div>}
    {error && <p role="alert" className="fv-banner warn">{label("系统应用打开失败，请检查文件关联后重试", "Could not open the system app. Check its file association and retry.")} {error}</p>}
  </section>;
}

async function openReadOnlyDocument(owner: FileViewerTabInfo, name: string, bytes: Uint8Array, reason: string, ensureCurrent?: () => void) {
  const explorerOwner = useExplorerStore.getState().tabs.find(
    (tab) => !tab.fileWorkspace && tab.fileViewer === owner,
  );
  const temp = await viewerCreateTemp(name, bytes);
  try {
    ensureCurrent?.();
    const opened = await openFile({ path: temp.path, source: "remote-temp", readOnlyReason: reason },
      {
        context: "document-recovery-preview", mode: "taomni",
        host: explorerOwner ? "explorer" : undefined,
        stillCurrent: explorerOwner ? () => useExplorerStore.getState().tabs.some(
          (tab) => tab.id === explorerOwner.id && tab.fileViewer === owner,
        ) : undefined,
      });
    if (!opened) await viewerReleaseTemp(temp.path);
  } catch (failure) {
    await viewerReleaseTemp(temp.path).catch(() => {});
    throw failure;
  }
}
