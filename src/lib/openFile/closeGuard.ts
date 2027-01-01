import { useDocumentStore, type ModuleDocumentDraft, type ViewerCloseRequest } from "../../stores/documentStore";
import type { FileViewerTabInfo } from "../../types";
import { documentOwnsExitDecision } from "./exitDecisions";
import { alertAppDialog, formatUnknownError } from "../appDialogs";
import { getLocale } from "../i18n";
import { getCoreNotepadBackupManager } from "../notepad/persistence/backupQueue";
import { documentPathKey, isUntitledKey } from "./pathIdentity";

const dirtyCloseBypass = new Set<string>();
const pendingDraftCloses = new Set<string>();

export function trackModuleDocumentDraft(draft: ModuleDocumentDraft): () => void {
  const key = documentPathKey(draft.path);
  useDocumentStore.setState((state) => ({ moduleDrafts: { ...state.moduleDrafts, [key]: draft } }));
  return () => useDocumentStore.setState((state) => {
    if (state.moduleDrafts[key] !== draft) return state;
    const moduleDrafts = { ...state.moduleDrafts };
    delete moduleDrafts[key];
    return { moduleDrafts };
  });
}

function ownsModuleDraft(draft: ModuleDocumentDraft | undefined, target: FileViewerTabInfo | string): boolean {
  return !draft?.owner || typeof target === "string" || draft.owner === target;
}

export function viewerHasChanges(target: FileViewerTabInfo | string, state = useDocumentStore.getState()): boolean {
  const key = documentPathKey(typeof target === "string" ? target : target.path);
  const draft = state.moduleDrafts?.[key];
  return Boolean((draft && ownsModuleDraft(draft, target)) || state.documents[key]?.dirty);
}

export async function saveViewerChanges(path: string, closing?: ViewerCloseRequest): Promise<boolean> {
  const state = useDocumentStore.getState();
  const draft = state.moduleDrafts?.[documentPathKey(path)];
  if (draft) {
    if (!closing) return draft.save();
    return draft.save({
      handOffConflict: () => {
        if (useDocumentStore.getState().closeRequest !== closing) return false;
        useDocumentStore.setState({ closeRequest: undefined });
        closing.cancel?.();
        return true;
      },
    });
  }
  await state.save(path);
  return true;
}

export function discardViewerChanges(path: string): void | Promise<void> {
  const state = useDocumentStore.getState();
  const key = documentPathKey(path);
  const draft = state.moduleDrafts?.[key];
  if (draft) return draft.discard();
  state.discard(path);
  if (isUntitledKey(key)) return getCoreNotepadBackupManager().pruneDoc(key).catch(() => undefined);
}

export async function keepViewerDrafts(paths: string[]): Promise<boolean> {
  const state = useDocumentStore.getState();
  const textPaths = [];
  for (const path of paths) {
    const draft = state.moduleDrafts[documentPathKey(path)];
    if (draft) {
      if (!draft.keep || !(await draft.keep())) return false;
    } else {
      textPaths.push(path);
    }
  }
  if (textPaths.length) await state.persistRecoveryDrafts(textPaths);
  return true;
}

/** A resolved close can re-enter tab APIs while its callback is running. */
export function isDirtyCloseBypassed(path: string): boolean {
  return dirtyCloseBypass.has(documentPathKey(path));
}

async function keepDraftsAndClose(paths: string[], proceed: () => void, cancel?: () => void): Promise<void> {
  for (const path of paths) pendingDraftCloses.add(path);
  try {
    for (;;) {
      const store = useDocumentStore.getState();
      const drafts = paths.map((path) => store.documents[path]).filter((document) => document?.dirty);
      if (!drafts.length) break;
      await store.persistRecoveryDrafts(drafts.map((draft) => draft.path), { showInlineError: false });
      // The editor can still receive input while the native write is pending.
      const current = useDocumentStore.getState().documents;
      const changed = paths.some((path) => current[path]?.dirty && current[path].revision !== store.documents[path]?.revision);
      if (!changed) break;
    }
  } catch (error) {
    cancel?.();
    const detail = formatUnknownError(error);
    const zh = getLocale() === "zh-CN";
    void alertAppDialog({
      title: zh ? "无法保留草稿" : "Could not keep the draft",
      message: zh
        ? `草稿仍保持打开。请重试关闭，或使用「另存为」保存内容。\n\n${detail}`
        : `The draft is still open. Try closing it again or use Save As to keep its contents.\n\n${detail}`,
      tone: "error",
    });
    return;
  } finally {
    for (const path of paths) pendingDraftCloses.delete(path);
  }
  proceed();
}

function isLocalNotepadViewer(viewer: FileViewerTabInfo): boolean {
  if (viewer.readOnlyReason || (viewer.source && viewer.source !== "local")) return false;
  return viewer.mode === "notepad" || viewer.mode === "source"
    || viewer.kind === "text" || viewer.kind === "source" || viewer.kind === "binary";
}

export type ViewerCloseTarget = FileViewerTabInfo | string | { viewer: FileViewerTabInfo; promptDraft?: boolean };

/** Defer tab removal until drafts are recoverable and other edits are resolved. */
export function guardViewerClose(
  targets: readonly ViewerCloseTarget[],
  proceed: () => void,
  cancel?: () => void,
  returnFocus?: HTMLElement | null,
): void {
  const store = useDocumentStore.getState();
  const paths = new Map<string, string>();
  const drafts = new Set<string>();
  for (const entry of targets) {
    const promptDraft = typeof entry === "object" && "viewer" in entry ? Boolean(entry.promptDraft) : false;
    const target = typeof entry === "object" && "viewer" in entry ? entry.viewer : entry;
    const path = typeof target === "string" ? target : target.path;
    const key = documentPathKey(path);
    if (dirtyCloseBypass.has(key) || !ownsModuleDraft(store.moduleDrafts[key], target)) continue;
    paths.set(key, path);
    if (promptDraft) {
      drafts.delete(key);
    } else if (!store.moduleDrafts[key] && (isUntitledKey(key) || typeof target !== "string" && isLocalNotepadViewer(target))) {
      drafts.add(key);
    }
  }
  const dirty = [...paths].filter(([, path]) => viewerHasChanges(path, store));
  if (!dirty.length) { proceed(); return; }
  if (store.closeRequest || [...drafts].some((key) => pendingDraftCloses.has(key))) { cancel?.(); return; }

  const decisions = dirty.filter(([key]) => !drafts.has(key));
  const draftPaths = [...drafts];
  const guardedProceed = () => {
    const keys = [...draftPaths, ...decisions.map(([key]) => key)];
    keys.forEach((key) => dirtyCloseBypass.add(key));
    try { proceed(); } finally { keys.forEach((key) => dirtyCloseBypass.delete(key)); }
  };
  const finish = () => {
    const { documents } = useDocumentStore.getState();
    if (draftPaths.some((key) => documents[key]?.dirty)) {
      void keepDraftsAndClose(draftPaths, guardedProceed, cancel);
    } else {
      guardedProceed();
    }
  };
  if (decisions.length) {
    useDocumentStore.setState({ closeRequest: { paths: decisions.map(([, path]) => path), proceed: finish, cancel, returnFocus } });
  } else {
    finish();
  }
}
export function confirmViewerExit(viewers: readonly FileViewerTabInfo[] = []): Promise<boolean> {
  const store = useDocumentStore.getState();
  const dirtyDocuments = Object.values(store.documents).filter((document) => document.dirty);
  const moduleDrafts = Object.values(store.moduleDrafts);
  if (!dirtyDocuments.length && !moduleDrafts.length) return Promise.resolve(true);
  store.flushDrafts();
  const targets = [...dirtyDocuments.map((document) => document.path), ...moduleDrafts.map((draft) => draft.path), ...viewers]
    .filter((target) => {
      const key = documentPathKey(typeof target === "string" ? target : target.path);
      return store.moduleDrafts[key] || !documentOwnsExitDecision(key, store.documents[key]?.revision);
    });
  return new Promise((resolve) => guardViewerClose(targets, () => resolve(true), () => resolve(false)));
}
