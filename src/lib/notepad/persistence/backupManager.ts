import {
  notepadBackupList,
  notepadBackupPrune,
  notepadBackupRead,
  notepadBackupWrite,
  notepadSaveBackupCopy,
  type NotepadBackupContent,
  type NotepadBackupEntry,
} from "../ipc";
import type { NotepadBackupMode } from "../../../stores/notepadPreferences";

export type DocumentBackupState = "idle" | "saving" | "saved" | "error";

export interface BackupDocumentSnapshot {
  docId: string;
  path: string | null;
  name: string;
  content: string;
  encoding: string;
  bom: boolean;
  eol: string;
  savedHash: string;
  dirty: boolean;
}

export class NotepadBackupManager {
  private readonly timers = new Map<string, ReturnType<typeof setTimeout>>();
  private readonly lastFlushed = new Map<string, Omit<BackupDocumentSnapshot, "dirty">>();
  private readonly inFlight = new Map<string, Omit<BackupDocumentSnapshot, "dirty">>();
  private periodicTimer: ReturnType<typeof setInterval> | null = null;
  private onBackupState?: (docId: string, state: DocumentBackupState, error?: string) => void;

  constructor(onBackupState?: (docId: string, state: DocumentBackupState, error?: string) => void) {
    this.onBackupState = onBackupState;
  }

  scheduleDebouncedBackup(snapshot: BackupDocumentSnapshot, delayMs = 300): void {
    const existing = this.timers.get(snapshot.docId);
    if (existing) clearTimeout(existing);
    if (!snapshot.dirty) return;
    const handle = setTimeout(() => {
      this.timers.delete(snapshot.docId);
      void this.flushSnapshot(snapshot);
    }, delayMs);
    this.timers.set(snapshot.docId, handle);
  }

  async flushSnapshot(
    snapshot: BackupDocumentSnapshot,
    options?: { force?: boolean },
  ): Promise<NotepadBackupEntry | null> {
    if (!snapshot.dirty) return null;
    if (!options?.force) {
      const previous = this.lastFlushed.get(snapshot.docId);
      if (previous && sameBackupSnapshot(previous, snapshot)) return null;
      const pending = this.inFlight.get(snapshot.docId);
      if (pending && sameBackupSnapshot(pending, snapshot)) return null;
    }
    const recorded: Omit<BackupDocumentSnapshot, "dirty"> = {
      docId: snapshot.docId,
      path: snapshot.path,
      name: snapshot.name,
      content: snapshot.content,
      encoding: snapshot.encoding,
      bom: snapshot.bom,
      eol: snapshot.eol,
      savedHash: snapshot.savedHash,
    };
    this.inFlight.set(snapshot.docId, recorded);
    this.onBackupState?.(snapshot.docId, "saving");
    try {
      const entry = await notepadBackupWrite({
        docId: snapshot.docId,
        path: snapshot.path,
        name: snapshot.name,
        content: snapshot.content,
        encoding: snapshot.encoding,
        bom: snapshot.bom,
        eol: snapshot.eol,
        savedHash: snapshot.savedHash,
      });
      if (this.inFlight.get(snapshot.docId) === recorded) {
        this.inFlight.delete(snapshot.docId);
      }
      this.lastFlushed.set(snapshot.docId, recorded);
      this.onBackupState?.(snapshot.docId, "saved");
      return entry;
    } catch (err) {
      if (this.inFlight.get(snapshot.docId) === recorded) {
        this.inFlight.delete(snapshot.docId);
      }
      this.lastFlushed.delete(snapshot.docId);
      const msg = err instanceof Error ? err.message : String(err);
      this.onBackupState?.(snapshot.docId, "error", msg);
      return null;
    }
  }

  cancelDoc(docId: string): void {
    const existing = this.timers.get(docId);
    if (existing) {
      clearTimeout(existing);
      this.timers.delete(docId);
    }
  }

  async pruneDoc(docId: string): Promise<void> {
    this.cancelDoc(docId);
    this.lastFlushed.delete(docId);
    this.inFlight.delete(docId);
    try {
      await notepadBackupPrune(docId);
      this.onBackupState?.(docId, "idle");
    } catch {
      // Ignore cleanup errors
    }
  }

  async createSaveBackupCopy(
    sourcePath: string,
    mode: NotepadBackupMode,
    customDir: string,
  ): Promise<string | null> {
    if (mode === "none") return null;
    return notepadSaveBackupCopy({
      sourcePath,
      mode,
      customDir: customDir.trim() || null,
    });
  }

  startPeriodicBackup(
    intervalSec: number,
    collectDirty: () => BackupDocumentSnapshot[],
  ): () => void {
    this.stopPeriodicBackup();
    const ms = Math.max(5, intervalSec) * 1000;
    this.periodicTimer = setInterval(() => {
      for (const snap of collectDirty()) {
        if (snap.dirty) void this.flushSnapshot(snap);
      }
    }, ms);
    return () => this.stopPeriodicBackup();
  }

  stopPeriodicBackup(): void {
    if (this.periodicTimer) {
      clearInterval(this.periodicTimer);
      this.periodicTimer = null;
    }
  }

  dispose(): void {
    this.stopPeriodicBackup();
    for (const timer of this.timers.values()) clearTimeout(timer);
    this.timers.clear();
    this.lastFlushed.clear();
    this.inFlight.clear();
  }
}

function sameBackupSnapshot(
  a: Omit<BackupDocumentSnapshot, "dirty">,
  b: Omit<BackupDocumentSnapshot, "dirty">,
): boolean {
  return (
    a.docId === b.docId
    && a.path === b.path
    && a.name === b.name
    && a.content === b.content
    && a.encoding === b.encoding
    && a.bom === b.bom
    && a.eol === b.eol
    && a.savedHash === b.savedHash
  );
}

export async function listPendingBackups(): Promise<NotepadBackupEntry[]> {
  return notepadBackupList();
}

export async function loadPendingBackupContent(id: string): Promise<NotepadBackupContent> {
  return notepadBackupRead(id);
}
