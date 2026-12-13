import { useDocumentStore } from "../../../stores/documentStore";
import { useNotepadStore } from "../../../stores/notepadStore";
import { isUntitledKey } from "../../openFile/pathIdentity";
import { NotepadBackupManager, type BackupDocumentSnapshot } from "./backupManager";

let sharedManager: NotepadBackupManager | null = null;
let periodicRefCount = 0;
let activeIntervalSec: number | null = null;
let stopPeriodic: (() => void) | null = null;

/**
 * Shared singleton NotepadBackupManager so debounced writes and the single
 * periodic safety-net timer share content deduplication state across all
 * mounted NotepadEditor tabs.
 */
export function getSharedNotepadBackupManager(): NotepadBackupManager {
  if (!sharedManager) {
    sharedManager = new NotepadBackupManager((targetDocId, backupState) => {
      useNotepadStore.getState().patchDoc(targetDocId, {
        backupState,
        lastBackupAt: backupState === "saved" ? Date.now() : undefined,
      });
    });
  }
  return sharedManager;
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
  sharedManager?.dispose();
  sharedManager = null;
}
