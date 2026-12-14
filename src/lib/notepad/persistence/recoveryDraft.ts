import type { NotepadBackupEntry } from "../ipc";
import { isUntitledKey } from "../../openFile/pathIdentity";
import type { ViewerDocument } from "../../viewer";
import { getCoreNotepadBackupManager } from "./backupQueue";

/** Name Notepad's recovery surfaces use for a document snapshot. */
export function recoveryDraftName(document: ViewerDocument, titleHint?: string): string {
  if (titleHint) return titleHint;
  if (isUntitledKey(document.path)) return "Untitled";
  return document.path.split(/[\\/]/).pop() || document.path;
}

/**
 * Persist the exact unsaved buffer as a native Notepad recovery snapshot
 * through the shared serialized backup coordinator so explicit "keep draft"
 * waits for the real disk write and stays ordered with debounced/prune actions.
 */
export async function writeRecoveryDraft(document: ViewerDocument, name: string): Promise<NotepadBackupEntry> {
  const entry = await getCoreNotepadBackupManager().flushSnapshot(
    {
      docId: document.key,
      path: isUntitledKey(document.path) ? null : document.path,
      name,
      content: document.content,
      encoding: document.encoding,
      bom: document.bom,
      eol: document.eol,
      savedHash: document.savedHash,
      dirty: true,
    },
    { force: true, throwOnError: true },
  );
  if (!entry) {
    throw new Error("io: Recovery draft write produced no backup entry");
  }
  return entry;
}
