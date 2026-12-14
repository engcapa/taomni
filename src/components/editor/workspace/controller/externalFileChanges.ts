import type { LspExternalFileChange } from "../../../../lib/editor/lsp";
import type { WorkspaceStyleController } from "../workspaceStyleController";
import { type OpenFileState, errorMessage, fsPathComparisonKey, fsPathEquals, normalizeFsPath } from "../codeWorkspaceModel";
import type { ExternalDiskSnapshot } from "./model";

export interface HandleExternalFileChangeContext {
  workspaceStyleControllerRef: import("react").RefObject<WorkspaceStyleController>;
  semanticIndex: import("../useWorkspaceSemanticIndex").WorkspaceSemanticIndexController;
  openFilesRef: import("react").RefObject<Record<string, import("../editorGroupTypes").OpenFileViewModel>>;
  absolutePathForOpenFile: (file: OpenFileState) => string | null;
  refreshTree: (absolutePath: string) => void;
  restoreEchoSuppressorRef: import("react").RefObject<import("../refactorRecoveryController").RestoreEchoSuppressor>;
  setStatusMessage: (message: string) => void;
  enqueueExternalFileConflict: (file: OpenFileState, disk: ExternalDiskSnapshot | null) => void;
  setOpenFiles: (updater: Record<string, OpenFileState> | ((prev: Record<string, OpenFileState>) => Record<string, OpenFileState>)) => void;
  readDiskSnapshot: (file: OpenFileState) => Promise<ExternalDiskSnapshot>;
  applyDiskSnapshot: (file: OpenFileState, disk: ExternalDiskSnapshot) => void;
  /** Optional delay override for atomic-replace delete retry (defaults to 150ms). */
  deleteRetryDelayMs?: number;
}

export interface ExternalFileChangeHandler {
  (change: LspExternalFileChange): Promise<void>;
  /** Re-run any external change notification deferred while a save was in flight. */
  flushPendingAfterSave: (key: string) => Promise<void>;
}

interface AcceptedDiskBaseline {
  key: string;
  openInstanceId: number | undefined;
  absolutePathKey: string;
  hash: string;
  mtime: number;
  savedText: string;
  loading: boolean;
}

const DELETED_MESSAGE = "File deleted on disk; the open buffer is preserved";
const READ_ERROR_PREFIX = "Cannot read external change: ";
const DEFAULT_DELETE_RETRY_DELAY_MS = 150;

function captureBaseline(
  file: OpenFileState,
  absolutePathForOpenFile: (file: OpenFileState) => string | null,
): AcceptedDiskBaseline {
  const absPath = absolutePathForOpenFile(file) ?? file.path;
  return {
    key: file.key,
    openInstanceId: file.openInstanceId,
    absolutePathKey: fsPathComparisonKey(absPath),
    hash: file.hash,
    mtime: file.mtime,
    savedText: file.savedText,
    loading: file.loading,
  };
}

function matchesBaseline(
  baseline: AcceptedDiskBaseline,
  candidate: OpenFileState | undefined,
  absolutePathForOpenFile: (file: OpenFileState) => string | null,
): candidate is OpenFileState {
  if (!candidate || candidate.saving) return false;
  if (candidate.loading !== baseline.loading) return false;
  if (baseline.openInstanceId !== undefined || candidate.openInstanceId !== undefined) {
    if (candidate.openInstanceId !== baseline.openInstanceId) return false;
  }
  const candidatePath = absolutePathForOpenFile(candidate) ?? candidate.path;
  if (fsPathComparisonKey(candidatePath) !== baseline.absolutePathKey) return false;
  return (
    candidate.hash === baseline.hash
    && candidate.mtime === baseline.mtime
    && candidate.savedText === baseline.savedText
  );
}

function isPermissionOrAccessError(error: unknown): boolean {
  const msg = errorMessage(error).toLowerCase();
  return (
    msg.includes("permission")
    || msg.includes("eacces")
    || msg.includes("eperm")
    || msg.includes("access denied")
    || msg.includes("access is denied")
    || msg.includes("forbidden")
  );
}

function isMissingFileError(error: unknown): boolean {
  if (isPermissionOrAccessError(error)) return false;
  const msg = errorMessage(error).toLowerCase();
  return (
    msg.includes("not found")
    || msg.includes("not_found")
    || msg.includes("enoent")
    || msg.includes("no such file")
    || msg.includes("does not exist")
    || msg.includes("cannot find")
    || msg.includes("os error 2")
    || msg.includes("os error 3")
  );
}

function clearDeletionWarningIfOwned(error: string | null): string | null {
  if (error === DELETED_MESSAGE || (typeof error === "string" && error.startsWith(READ_ERROR_PREFIX))) {
    return null;
  }
  return error;
}

export function createHandleExternalFileChange(
  controllerContext: HandleExternalFileChangeContext,
): ExternalFileChangeHandler {
  const checkSeqByKey = new Map<string, number>();
  const pendingDuringSave = new Map<string, LspExternalFileChange>();
  const retryDelayMs = controllerContext.deleteRetryDelayMs ?? DEFAULT_DELETE_RETRY_DELAY_MS;

  const isLatestCheck = (key: string, seq: number): boolean => checkSeqByKey.get(key) === seq;

  const getCurrentMatchingBuffer = (
    baseline: AcceptedDiskBaseline,
    seq: number,
  ): OpenFileState | null => {
    if (!isLatestCheck(baseline.key, seq)) return null;
    const candidate = controllerContext.openFilesRef.current[baseline.key];
    return matchesBaseline(baseline, candidate, controllerContext.absolutePathForOpenFile)
      ? candidate
      : null;
  };

  const handle = async (change: LspExternalFileChange): Promise<void> => {
    const normalizedPath = normalizeFsPath(change.path);
    if (normalizedPath.endsWith(".editorconfig")) {
      controllerContext.workspaceStyleControllerRef.current.invalidate(normalizedPath);
    }
    const invalidateSemantics = () =>
      controllerContext.semanticIndex.invalidate("external-file-change", [normalizedPath]);
    const file = Object.values(controllerContext.openFilesRef.current).find((candidate) => {
      const absolute = controllerContext.absolutePathForOpenFile(candidate);
      return absolute !== null && fsPathEquals(absolute, normalizedPath);
    });
    controllerContext.refreshTree(normalizedPath);
    if (controllerContext.restoreEchoSuppressorRef.current.shouldSuppress(fsPathComparisonKey(normalizedPath))) {
      return;
    }
    if (!file) {
      invalidateSemantics();
      return;
    }
    if (file.library) {
      invalidateSemantics();
      return;
    }
    if (file.saving) {
      pendingDuringSave.set(file.key, change);
      return;
    }
    pendingDuringSave.delete(file.key);

    const baseline = captureBaseline(file, controllerContext.absolutePathForOpenFile);
    const seq = (checkSeqByKey.get(file.key) ?? 0) + 1;
    checkSeqByKey.set(file.key, seq);

    let disk: ExternalDiskSnapshot;
    try {
      try {
        disk = await controllerContext.readDiskSnapshot(file);
      } catch (firstError) {
        if (change.type !== 3 || !isMissingFileError(firstError)) throw firstError;
        if (!getCurrentMatchingBuffer(baseline, seq)) return;
        // A create/replace can briefly remove the directory entry. Wait briefly
        // and re-read using the latest matching buffer instance (allowing edits
        // to the in-memory text without aborting the delete check).
        await new Promise((resolve) => setTimeout(resolve, retryDelayMs));
        const afterDelay = getCurrentMatchingBuffer(baseline, seq);
        if (!afterDelay) return;
        disk = await controllerContext.readDiskSnapshot(afterDelay);
      }
    } catch (error) {
      const latest = getCurrentMatchingBuffer(baseline, seq);
      if (!latest) return;
      invalidateSemantics();
      const missingConfirmed = change.type === 3 && isMissingFileError(error);
      if (!missingConfirmed) {
        const detail = errorMessage(error);
        controllerContext.setOpenFiles((current) => {
          const cur = current[latest.key];
          if (!matchesBaseline(baseline, cur, controllerContext.absolutePathForOpenFile)) return current;
          return {
            ...current,
            [latest.key]: {
              ...cur,
              error: `${READ_ERROR_PREFIX}${detail}`,
            },
          };
        });
        controllerContext.setStatusMessage(`Cannot read external change for ${latest.subtitle}: ${detail}`);
      } else if (latest.dirty) {
        controllerContext.enqueueExternalFileConflict(latest, null);
        controllerContext.setStatusMessage(`${latest.subtitle} was deleted on disk; choose how to recover the local buffer`);
      } else {
        controllerContext.setOpenFiles((current) => {
          const cur = current[latest.key];
          if (!matchesBaseline(baseline, cur, controllerContext.absolutePathForOpenFile)) return current;
          return {
            ...current,
            [latest.key]: {
              ...cur,
              error: DELETED_MESSAGE,
            },
          };
        });
        controllerContext.setStatusMessage(`${latest.subtitle} was deleted on disk`);
      }
      return;
    }

    const latest = getCurrentMatchingBuffer(baseline, seq);
    if (!latest) return;

    if (disk.hash === latest.hash) {
      controllerContext.setOpenFiles((current) => {
        const cur = current[latest.key];
        if (!matchesBaseline(baseline, cur, controllerContext.absolutePathForOpenFile)) return current;
        return {
          ...current,
          [latest.key]: {
            ...cur,
            mtime: disk.mtime,
            size: disk.size,
            error: clearDeletionWarningIfOwned(cur.error),
          },
        };
      });
      return;
    }

    const preservePolicy = latest.dirty && (
      latest.eol !== disk.eol
      || latest.encoding !== disk.encoding
      || latest.bom !== disk.bom
    );
    if (disk.text !== latest.text && disk.text !== latest.savedText) invalidateSemantics();
    if (disk.text === latest.text) {
      controllerContext.setOpenFiles((current) => {
        const cur = current[latest.key];
        if (!matchesBaseline(baseline, cur, controllerContext.absolutePathForOpenFile)) return current;
        return {
          ...current,
          [latest.key]: {
            ...cur,
            savedText: disk.text,
            ...(preservePolicy ? {} : { eol: disk.eol, encoding: disk.encoding, bom: disk.bom }),
            hash: disk.hash,
            mtime: disk.mtime,
            size: disk.size,
            dirty: preservePolicy,
            error: clearDeletionWarningIfOwned(cur.error),
          },
        };
      });
      return;
    }
    if (disk.text === latest.savedText) {
      controllerContext.setOpenFiles((current) => {
        const cur = current[latest.key];
        if (!matchesBaseline(baseline, cur, controllerContext.absolutePathForOpenFile)) return current;
        return {
          ...current,
          [latest.key]: {
            ...cur,
            ...(preservePolicy ? {} : { eol: disk.eol, encoding: disk.encoding, bom: disk.bom }),
            hash: disk.hash,
            mtime: disk.mtime,
            size: disk.size,
            error: clearDeletionWarningIfOwned(cur.error),
          },
        };
      });
      return;
    }
    if (!latest.dirty) {
      controllerContext.applyDiskSnapshot(latest, disk);
      controllerContext.setStatusMessage(`Reloaded ${latest.subtitle} from disk`);
      return;
    }
    controllerContext.setOpenFiles((current) => {
      const cur = current[latest.key];
      if (!matchesBaseline(baseline, cur, controllerContext.absolutePathForOpenFile)) return current;
      const nextError = clearDeletionWarningIfOwned(cur.error);
      if (nextError === cur.error) return current;
      return {
        ...current,
        [latest.key]: {
          ...cur,
          error: nextError,
        },
      };
    });
    controllerContext.enqueueExternalFileConflict(latest, disk);
    controllerContext.setStatusMessage(`${latest.subtitle} changed on disk; choose Keep Local, Load Disk, or Merge`);
  };

  handle.flushPendingAfterSave = async (key: string): Promise<void> => {
    const deferred = pendingDuringSave.get(key);
    if (!deferred) return;
    const current = controllerContext.openFilesRef.current[key];
    if (!current || current.saving) return;
    pendingDuringSave.delete(key);
    await handle(deferred);
  };

  return handle;
}
