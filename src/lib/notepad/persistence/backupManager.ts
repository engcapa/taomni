export {
  NotepadBackupManager,
  getCoreNotepadBackupManager,
  listPendingBackups,
  loadPendingBackupContent,
  resetCoreNotepadBackupForTests,
  setBackupDigestOverrideForTests,
  type BackupDocumentSnapshot,
  type BackupFingerprint,
  type DocumentBackupState,
  type FlushSnapshotOptions,
} from "./backupQueue";
