import type { RestoreDialogState } from "./useBackupRestore";
import type { useT } from "../../../lib/i18n";
export interface BackupSettingsViewProps {
  t: ReturnType<typeof useT>;
  error: string | null;
  actionSuccess: string | null;
  manualResults: import("../../../lib/backupSettings").DestinationResult[];
  openRestoreModal: (filePath: string) => Promise<void>;
  isCustomDir: boolean;
  effectiveBackupDir: string;
  handleChangeDirectory: () => Promise<void>;
  handleResetDefaultDirectory: () => Promise<void>;
  usePassword: boolean;
  setUsePassword: import("react").Dispatch<import("react").SetStateAction<boolean>>;
  password: string;
  setPassword: import("react").Dispatch<import("react").SetStateAction<string>>;
  actionError: string | null;
  creating: boolean;
  handleExportBackup: () => Promise<void>;
  handleBackupNow: () => Promise<void>;
  handleSelectRestoreFile: () => Promise<void>;
  history: import("../../../lib/backup").BackupEntryInfo[];
  vaultIssue: "timeout" | "unavailable" | null;
  refreshHistory: () => Promise<void>;
  handleDeleteItem: (fileName: string) => Promise<void>;
  restore: RestoreDialogState | null;
}
