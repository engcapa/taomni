import { confirmAppDialog } from "../../lib/appDialogs";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import { agentRestoreError, changedReview, matchesAgentReceipt, validRestorePreview, withdrawAgentReview } from "../../lib/backupAgentReview";
import { basename } from "../../lib/filePaths";
import type { BackupManifest } from "../../lib/backup";
import { useT } from "../../lib/i18n";
import { selectFilePath, selectSaveDirectory, selectSaveFilePath } from "../../lib/ipc";
import { relaunchApp } from "../../lib/updateService";
import { useBackupSettingsStore } from "../../stores/backupSettingsStore";
import { observeBackupControl } from "../../stores/backupControlStore";
import type { DestinationResult, ManualDestination } from "../../lib/backupSettings";
import { useBackupStore } from "../../stores/backupStore";
import { useVaultStore } from "../../stores/vaultStore";
import { BackupSettingsView } from "./backup/BackupSettingsView";

function vaultAvailable(epoch: number) {
  const state = useVaultStore.getState();
  return epoch === state.securityEpoch && state.state !== "locked" && !state.transitionPending && !state.requiresUnlock;
}

export function BackupSettingsPanel() {
  const t = useT();
  const vaultState = useVaultStore((s) => s.state);
  const vaultEpoch = useVaultStore((s) => s.securityEpoch);
  const vaultBlocked = useVaultStore((s) => s.state === "locked" || s.transitionPending || s.requiresUnlock);
  const refreshVault = useVaultStore((s) => s.refresh);

  const {
    defaultBackupDir,
    history,
    restoring,
    error,
    loadAll,
    refreshHistory,
    inspectArchive,
    performStageRestore,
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

  // Restore inspection dialog state
  const [restoreModalOpen, setRestoreModalOpen] = useState(false);
  const restoreRequest = useRef(0);
  const staging = useRef(false);
  const pendingRestart = useRef<{ request: number; epoch: number; timer: number } | null>(null);
  const review = useRef<{ path: string; token: string; epoch: number } | null>(null);
  const [selectedRestorePath, setSelectedRestorePath] = useState<string | null>(null);
  const [inspecting, setInspecting] = useState(false);
  const [manifest, setManifest] = useState<BackupManifest | null>(null);
  const [restorePassword, setRestorePassword] = useState("");
  const [restoreVaultPassword, setRestoreVaultPassword] = useState("");
  const [inspectError, setInspectError] = useState<string | null>(null);
  const [relaunchError, setRelaunchError] = useState<string | null>(null);
  const [restoreStaged, setRestoreStaged] = useState(false);

  useEffect(() => {
    void loadAll();
    void refreshVault();
    void refreshSettings();
    return observeBackupControl();
  }, [loadAll, refreshVault, refreshSettings]);

  useEffect(() => {
    let disposed = false;
    let unlisten: UnlistenFn | undefined;
    // Tauri events stay within one process. Read shared history and policy
    // while this panel is open to observe backups made by another instance.
    const refreshTimer = window.setInterval(() => {
      if (!disposed) void refreshHistory();
    }, 15_000);
    void listen("backup-completed", () => {
      if (!disposed) void refreshHistory();
    }).then((stop) => {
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
      window.clearInterval(refreshTimer);
      unlisten?.();
    };
  }, [refreshHistory]);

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

  // Trigger file selection for restore
  const handleSelectRestoreFile = async () => {
    try {
      const file = await selectFilePath(effectiveBackupDir);
      if (file) {
        openRestoreModal(file);
      }
    } catch (e) {
      console.error("Failed to pick restore file", e);
    }
  };

  const discardReview = useCallback(() => {
    const prior = review.current;
    review.current = null;
    if (prior) withdrawAgentReview(prior.path, prior.token);
  }, []);

  const withdrawPreview = useCallback((key: string) => {
    discardReview();
    clearError();
    setManifest(null);
    setRestorePassword("");
    setRestoreVaultPassword("");
    setInspectError(key);
  }, [clearError, discardReview]);

  const stopRestart = useCallback(() => {
    if (pendingRestart.current) window.clearTimeout(pendingRestart.current.timer);
    pendingRestart.current = null;
    staging.current = false;
    setRestoreStaged(false);
    setRelaunchError(null);
    withdrawPreview("orchestration.agentRestoreUnconfirmed");
  }, [withdrawPreview]);

  useEffect(() => () => {
    if (pendingRestart.current) window.clearTimeout(pendingRestart.current.timer);
    pendingRestart.current = null;
    ++restoreRequest.current;
    if (!staging.current) discardReview();
  }, [discardReview]);

  useEffect(() => {
    if (pendingRestart.current && (pendingRestart.current.epoch !== vaultEpoch || vaultBlocked)) {
      stopRestart();
    } else if (!staging.current && review.current && (review.current.epoch !== vaultEpoch || vaultBlocked)) {
      withdrawPreview(changedReview);
    }
  }, [vaultBlocked, vaultEpoch, withdrawPreview, stopRestart]);

  const dismissRestore = () => {
    if (staging.current || (restoreStaged && relaunchError === null)) return;
    ++restoreRequest.current;
    pendingRestart.current = null;
    discardReview();
    setManifest(null);
    setRestoreModalOpen(false);
    setSelectedRestorePath(null);
    setRestorePassword("");
    setRestoreVaultPassword("");
  };

  const inspect = async (filePath: string, archivePassword?: string) => {
    const request = ++restoreRequest.current;
    setInspecting(true);
    setInspectError(null);
    try {
      const meta = await inspectArchive(filePath, archivePassword);
      if (request !== restoreRequest.current) {
        withdrawAgentReview(filePath, meta?.agentRestoreReview);
        return;
      }
      if (!validRestorePreview(meta) || (meta.agentRestoreReview && !vaultAvailable(vaultEpoch))) {
        withdrawAgentReview(filePath, meta?.agentRestoreReview);
        withdrawPreview(changedReview);
        return;
      }
      if (meta.agentRestoreReview) review.current = { path: filePath, token: meta.agentRestoreReview, epoch: vaultEpoch };
      setManifest(meta);
    } catch (error) {
      if (request !== restoreRequest.current) return;
      const message = error instanceof Error ? error.message : String(error);
      const refusal = agentRestoreError(message);
      if (refusal) withdrawPreview(refusal);
      else if (message.includes("BACKUP_PASSWORD_REQUIRED")) setInspectError("backupSettings.inputPasswordForDecrypt");
      else if (message.includes("BACKUP_BAD_PASSWORD")) setInspectError("backupSettings.badArchivePassword");
      else setInspectError(message);
    } finally {
      if (request === restoreRequest.current) setInspecting(false);
    }
  };

  const openRestoreModal = async (filePath: string) => {
    if (staging.current || pendingRestart.current) return;
    discardReview();
    setSelectedRestorePath(filePath);
    setRestoreModalOpen(true);
    setManifest(null);
    setRestorePassword("");
    setRestoreVaultPassword("");
    setRestoreStaged(false);
    setRelaunchError(null);
    await inspect(filePath);
  };

  const handleRetryInspectWithPassword = async () => {
    if (selectedRestorePath) await inspect(selectedRestorePath, restorePassword);
  };

  const restartAfterRestore = async () => {
    const pending = pendingRestart.current;
    if (pending && (pending.request !== restoreRequest.current || !vaultAvailable(pending.epoch))) {
      stopRestart();
      return;
    }
    staging.current = true;
    setRelaunchError(null);
    try {
      await relaunchApp();
    } catch (error) {
      if (pending && pendingRestart.current !== pending) return;
      staging.current = false;
      setRelaunchError(error instanceof Error ? error.message : String(error));
    }
  };

  // Execute restore and relaunch
  const handleConfirmRestore = async (confirmation: string, recoveryId?: string) => {
    if (!manifest || !selectedRestorePath || confirmation !== basename(selectedRestorePath) ||
        staging.current || restoreStaged) return;
    setInspectError(null);

    if (manifest.agentStagingRecovery?.id !== recoveryId) return;
    if (manifest.agentRestoreReview && (!review.current || review.current.token !== manifest.agentRestoreReview
      || review.current.path !== selectedRestorePath || review.current.epoch !== vaultEpoch || !vaultAvailable(vaultEpoch))) {
      withdrawPreview(changedReview);
      return;
    }

    if (vaultState !== "empty" && !restoreVaultPassword.trim()) {
      setInspectError("backupSettings.vaultPasswordRequired");
      return;
    }

    staging.current = true;
    const request = restoreRequest.current;
    try {
      const result = await performStageRestore(
        selectedRestorePath,
        restorePassword.trim() ? restorePassword.trim() : undefined,
        vaultState !== "empty" ? restoreVaultPassword.trim() : undefined,
        manifest.agentRestoreReview,
        recoveryId,
      );
      review.current = null;
      if (request !== restoreRequest.current) return;
      if (manifest.agentRestoreReview && (!vaultAvailable(vaultEpoch) || !matchesAgentReceipt(manifest, result))) {
        stopRestart();
        return;
      }
      setRestorePassword("");
      setRestoreVaultPassword("");
      setRestoreStaged(true);
      const timer = window.setTimeout(() => void restartAfterRestore(), 1500);
      if (manifest.agentRestoreReview) pendingRestart.current = { request, epoch: vaultEpoch, timer };
    } catch (e) {
      staging.current = false;
      if (request !== restoreRequest.current) {
        discardReview();
        return;
      }
      if (manifest.agentRestoreReview && !vaultAvailable(vaultEpoch)) {
        stopRestart();
        return;
      }
      const msg = e instanceof Error ? e.message : String(e);
      const refusal = agentRestoreError(msg);
      if (refusal) {
        withdrawPreview(refusal);
      } else if (msg.includes("VAULT_BAD_PASSWORD")) {
        setInspectError("backupSettings.vaultBadPassword");
      } else if (msg.includes("VAULT_PASSWORD_REQUIRED")) {
        setInspectError("backupSettings.vaultPasswordRequired");
      } else if (manifest.agentRestoreReview) {
        withdrawPreview(changedReview);
      } else {
        console.error("Failed to stage restore", e);
        setInspectError(e instanceof Error ? e.message : String(e));
      }
    }
  };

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
    refreshHistory={refreshHistory}
    handleDeleteItem={handleDeleteItem}
    restoreModalOpen={restoreModalOpen}
    archiveName={basename(selectedRestorePath ?? "")}
    dismissRestore={dismissRestore}
    inspecting={inspecting}
    manifest={manifest}
    vaultState={vaultState}
    restoreVaultPassword={restoreVaultPassword}
    setRestoreVaultPassword={setRestoreVaultPassword}
    setInspectError={setInspectError}
    inspectError={inspectError}
    restorePassword={restorePassword}
    setRestorePassword={setRestorePassword}
    handleRetryInspectWithPassword={handleRetryInspectWithPassword}
    relaunchError={relaunchError}
    restartAfterRestore={restartAfterRestore}
    restoreStaged={restoreStaged}
    restoring={restoring}
    handleConfirmRestore={handleConfirmRestore}
  />;
}
