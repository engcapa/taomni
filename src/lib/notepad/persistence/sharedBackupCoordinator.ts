import { useDocumentStore } from "../../../stores/documentStore";
import { useNotepadStore } from "../../../stores/notepadStore";
import { isUntitledKey } from "../../openFile/pathIdentity";
import {
  getCoreNotepadBackupManager,
  resetCoreNotepadBackupForTests,
  type BackupDocumentSnapshot,
  type NotepadBackupManager,
} from "./backupQueue";

let listenerInstalled = false;
let periodicRefCount = 0;
let activeIntervalSec: number | null = null;
let stopPeriodic: (() => void) | null = null;

/**
 * Shared singleton NotepadBackupManager so debounced writes, store actions,
 * and the single periodic safety-net timer share serialized queues and
 * fingerprint deduplication state across all mounted NotepadEditor tabs.
 */
export function getSharedNotepadBackupManager(): NotepadBackupManager {
  const manager = getCoreNotepadBackupManager();
  if (!listenerInstalled) {
    listenerInstalled = true;
    manager.setStateListener((targetDocId, backupState) => {
      useNotepadStore.getState().patchDoc(targetDocId, {
        backupState,
        lastBackupAt: backupState === "saved" ? Date.now() : undefined,
      });
    });
  }
  return manager;
}

export function collectDirtyNotepadSnapshots(): BackupDocumentSnapshot[] {
  const all = Object.values(useDocumentStore.getState().documents);
  const notepadDocs = useNotepadStore.getState().docs;
  return all
    .filter((d) => d.dirty && d.kind === "text")
    .map((d) => ({
      docId: d.key,
      path: isUntitledKey(d.path) ? null : d.path,
      name: notepadDocs[d.key]?.titleHint || d.path.split(/[\\/]/).pop() || "Untitled",
      content: d.content,
      encoding: d.encoding,
      bom: d.bom,
      eol: d.eol,
      savedHash: d.savedHash,
      dirty: d.dirty,
    }));
}

/**
 * Reference-counted periodic backup registration: no matter how many
 * NotepadEditor tabs are mounted simultaneously, only one periodic interval
 * runs for the application.
 */
export function acquireSharedPeriodicBackup(
  intervalSec: number,
  collectDirty: () => BackupDocumentSnapshot[] = collectDirtyNotepadSnapshots,
): () => void {
  const manager = getSharedNotepadBackupManager();
  periodicRefCount += 1;
  if (!stopPeriodic || activeIntervalSec !== intervalSec) {
    stopPeriodic?.();
    activeIntervalSec = intervalSec;
    stopPeriodic = manager.startPeriodicBackup(intervalSec, collectDirty);
  }
  let released = false;
  return () => {
    if (released) return;
    released = true;
    periodicRefCount = Math.max(0, periodicRefCount - 1);
    if (periodicRefCount === 0) {
      stopPeriodic?.();
      stopPeriodic = null;
      activeIntervalSec = null;
    }
  };
}

export function resetSharedNotepadBackupForTests(): void {
  stopPeriodic?.();
  stopPeriodic = null;
  activeIntervalSec = null;
  periodicRefCount = 0;
  listenerInstalled = false;
  resetCoreNotepadBackupForTests();
}
