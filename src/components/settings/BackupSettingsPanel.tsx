import { confirmAppDialog } from "../../lib/appDialogs";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useEffect, useRef, useState } from "react";
import { useT } from "../../lib/i18n";
import { selectSaveDirectory, selectSaveFilePath } from "../../lib/ipc";
import { useBackupRestore } from "./backup/useBackupRestore";
import { useBackupSettingsStore } from "../../stores/backupSettingsStore";
import { observeBackupControl } from "../../stores/backupControlStore";
import type { DestinationResult, ManualDestination } from "../../lib/backupSettings";
import { useBackupStore } from "../../stores/backupStore";
import { useVaultStore } from "../../stores/vaultStore";
import { BackupSettingsView } from "./backup/BackupSettingsView";

export function BackupSettingsPanel() {
  const t = useT();
  const refreshVault = useVaultStore((s) => s.refresh);

  const {
    defaultBackupDir,
    history,
    error,
    loadAll,
    refreshHistory,
    deleteBackup,
    clearError,
  } = useBackupStore();

  const { draft, editPolicy, flush, runManual, refresh: refreshSettings } = useBackupSettingsStore();
  const policy = draft?.policy ?? null;
  const updatePolicy = async (patch: Partial<import("../../lib/backup").BackupPolicy>) => { editPolicy(patch); await flush(); };
  const [creating, setCreating] = useState(false);
  const [manualResults, setManualResults] = useState<DestinationResult[]>([]);
  const [usePassword, setUsePassword] = useState(false);
  const [password, setPassword] = useState("");
  const [actionSuccess, setActionSuccess] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [vaultIssue, setVaultIssue] = useState<"timeout" | "unavailable" | null>(null);
  const retryVault = useRef<(() => Promise<void>) | null>(null);

  useEffect(() => {
    void loadAll();
    void refreshSettings();
    return observeBackupControl();
  }, [loadAll, refreshSettings]);

  useEffect(() => {
    let disposed = false;
    let unlisten: UnlistenFn | undefined;
    let checking = false;
    let retryEpoch: number | undefined;

    // A startup snapshot can temporarily pause Vault reads while the user
    // opens Settings. Retry only this read, never the backup or a saved edit.
    async function readStatus(allowRetry: boolean) {
      if (disposed || checking) return;
      const epoch = useVaultStore.getState().securityEpoch;
      checking = true;
      retryEpoch = undefined;
      try {
        await refreshVault();
        if (!disposed) setVaultIssue(null);
      } catch (error) {
        if (disposed || epoch !== useVaultStore.getState().securityEpoch) return;
        const timeout = (error instanceof Error ? error.message : error) === "REQUEST_TIMEOUT";
        if (timeout && allowRetry) retryEpoch = epoch;
        setVaultIssue(timeout ? "timeout" : "unavailable");
      } finally {
        checking = false;
      }
    }

    retryVault.current = () => readStatus(true);
    // Skip a discarded mount before dispatching another native status call.
    queueMicrotask(() => { void readStatus(true); });

    // Tauri events stay within one process. Read shared history and policy
    // while this panel is open to observe backups made by another instance.
    const reread = () => {
      if (disposed) return;
      void refreshHistory();
      if (retryEpoch !== undefined && retryEpoch === useVaultStore.getState().securityEpoch) {
        void readStatus(false);
      }
    };
    const refreshTimer = window.setInterval(reread, 15_000);
    void listen("backup-completed", reread).then((stop) => {
      if (disposed) {
        stop();
      } else {
        unlisten = stop;
        // Close the gap between the initial load and listener registration.
        void refreshHistory();
      }
    }).catch((error) => {
      console.error("Failed to listen for backup completion", error);
    });
    return () => {
      disposed = true;
      retryVault.current = null;
      window.clearInterval(refreshTimer);
      unlisten?.();
    };
  }, [refreshHistory, refreshVault]);

  const effectiveBackupDir = policy?.customBackupDir?.trim() || defaultBackupDir;
  const isCustomDir = Boolean(policy?.customBackupDir?.trim());

  // Handle changing custom directory
  const handleChangeDirectory = async () => {
    try {
      const selected = await selectSaveDirectory(effectiveBackupDir);
      if (selected && selected.trim()) {
        await updatePolicy({ customBackupDir: selected.trim() });
        await refreshHistory();
      }
    } catch (e) {
      console.error("Failed to select backup directory", e);
    }
  };

  // Handle reset to default directory
  const handleResetDefaultDirectory = async () => {
    try {
      await updatePolicy({ customBackupDir: null });
      await refreshHistory();
    } catch (e) {
      console.error("Failed to reset backup directory", e);
    }
  };

  const executeManual = async (destination: ManualDestination) => {
    setCreating(true); setActionSuccess(null); setActionError(null); setManualResults([]); clearError();
    try {
      const results = await runManual(destination);
      setManualResults(results);
      await refreshHistory();
      if (results.every((result) => !result.error)) setActionSuccess(results.some((result) => result.jobId) ? "remoteBackup.started" : "backupSettings.createSuccess");
    } catch (e) { setActionError(e instanceof Error ? e.message : String(e)); }
    finally { setCreating(false); }
  };
  const handleBackupNow = async () => executeManual({ kind: "selected", localPassword: usePassword ? password : undefined });
  const handleExportBackup = async () => {
    setActionError(null);
    try {
      await flush();
      const nowStr = new Date().toISOString().replace(/[-:T]/g, "").slice(0, 14);
      const target = await selectSaveFilePath(`taomni_backup_${nowStr}.taobak`, effectiveBackupDir);
      if (target) await executeManual({ kind: "file", path: target, password: usePassword ? password : undefined });
    } catch (e) { setActionError(String(e)); }
  };

  const { openRestoreModal, handleSelectRestoreFile, restore } = useBackupRestore(effectiveBackupDir);

  const handleDeleteItem = async (fileName: string) => {
    if (await confirmAppDialog({ message: t("backupSettings.confirmDelete"), danger: true })) {
      try {
        await deleteBackup(fileName);
      } catch (e) {
        console.error("Failed to delete backup", e);
      }
    }
  };

  return <BackupSettingsView
    t={t}
    error={error}
    actionSuccess={actionSuccess}
    manualResults={manualResults}
    openRestoreModal={openRestoreModal}
    isCustomDir={isCustomDir}
    effectiveBackupDir={effectiveBackupDir}
    handleChangeDirectory={handleChangeDirectory}
    handleResetDefaultDirectory={handleResetDefaultDirectory}
    usePassword={usePassword}
    setUsePassword={setUsePassword}
    password={password}
    setPassword={setPassword}
    actionError={actionError}
    creating={creating}
    handleExportBackup={handleExportBackup}
    handleBackupNow={handleBackupNow}
    handleSelectRestoreFile={handleSelectRestoreFile}
    history={history}
    vaultIssue={vaultIssue}
    refreshHistory={async () => {
      await Promise.all([refreshHistory(), vaultIssue ? retryVault.current?.() : undefined]);
    }}
    handleDeleteItem={handleDeleteItem}
    restore={restore}
  />;
}
