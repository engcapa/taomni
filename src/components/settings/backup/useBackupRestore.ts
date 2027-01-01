import { useLayoutEffect, useRef, useState } from "react";
import { agentRestoreError, changedReview, matchesAgentReceipt, validRestorePreview, withdrawAgentReview } from "../../../lib/backupAgentReview";
import type { BackupInspection } from "../../../lib/backup";
import { hasReviewableFiles, restoreKind, restoreOutcome } from "../../../lib/backupRestore";
import { basename } from "../../../lib/filePaths";
import { selectFilePath } from "../../../lib/ipc";
import { relaunchApp } from "../../../lib/updateService";
import { useBackupStore } from "../../../stores/backupStore";
import { useVaultStore } from "../../../stores/vaultStore";

type Phase = "inspecting" | "password" | "invalid" | "ready" | "submitting" |
  "stale" | "verified" | "staged" | "restarting" | "restart-failed";

interface Review {
  id: number;
  epoch: number;
  path: string;
  phase: Phase;
  manifest: BackupInspection | null;
  error: string | null;
  archivePassword: string;
  vaultPassword: string;
}

function available(epoch: number) {
  const state = useVaultStore.getState();
  return epoch === state.securityEpoch && state.state !== "locked" && !state.transitionPending && !state.requiresUnlock;
}

const cleared = { archivePassword: "", vaultPassword: "" };
const message = (error: unknown) => error instanceof Error ? error.message : String(error);

/** Keep each picker, inspection, approval and restart with the same panel and
 * Vault session. The ref also prevents double submission before React renders. */
export function useBackupRestore(directory: string) {
  const [review, setReview] = useState<Review | null>(null);
  const active = useRef<Review | null>(null);
  const sequence = useRef(0);
  const restartTimer = useRef<number | undefined>(undefined);
  const vaultState = useVaultStore(s => s.state);
  const epoch = useVaultStore(s => s.securityEpoch);
  const restoring = useBackupStore(s => s.restoring);

  function invalidate() {
    sequence.current++;
    if (active.current?.phase === "ready") {
      withdrawAgentReview(active.current.path, active.current.manifest?.agentRestoreReview);
    }
    active.current = null;
    window.clearTimeout(restartTimer.current);
    restartTimer.current = undefined;
  }

  useLayoutEffect(() => invalidate, []);
  useLayoutEffect(() => useVaultStore.subscribe(state => {
    const task = active.current;
    if (!task) return;
    if (task.manifest?.agentRestoreReview && !available(task.epoch)) {
      const pending = task.phase === "ready";
      invalidate();
      publish({ ...task, ...cleared, epoch: state.securityEpoch, manifest: null, phase: "invalid",
        error: pending ? changedReview : "orchestration.agentRestoreUnconfirmed" });
    } else if (task.epoch !== state.securityEpoch) {
      invalidate();
      setReview(null);
    }
  }), []);

  function current(target: Review) {
    return active.current === target && target.epoch === useVaultStore.getState().securityEpoch;
  }

  function publish(next: Review) {
    active.current = next;
    setReview(next);
    return next;
  }

  function dismiss() {
    if (!review || !current(review) || ["submitting", "staged", "restarting"].includes(review.phase)) return;
    invalidate();
    setReview(null);
  }

  async function inspect(task: Review) {
    try {
      const manifest = await useBackupStore.getState().inspectArchive(task.path, task.archivePassword || undefined);
      if (!current(task)) {
        withdrawAgentReview(task.path, manifest?.agentRestoreReview);
        return;
      }
      const hasAgentReview = manifest?.agentRestoreReview !== undefined || manifest?.agentStagingRecovery !== undefined;
      if (manifest && !hasAgentReview && !hasReviewableFiles(manifest)) {
        publish({ ...task, ...cleared, phase: "invalid", error: "backupReview.verifyFailed" });
        return;
      }
      if (!validRestorePreview(manifest) || (hasAgentReview && (!available(task.epoch) || !hasReviewableFiles(manifest)))) {
        withdrawAgentReview(task.path, manifest?.agentRestoreReview);
        return stale(task, changedReview);
      }
      publish({ ...task, manifest, phase: "ready", error: null });
    } catch (error) {
      if (!current(task)) return;
      const reason = message(error);
      const refusal = agentRestoreError(reason);
      if (refusal) return stale(task, refusal);
      const password = reason.includes("BACKUP_PASSWORD_REQUIRED") || reason.includes("BACKUP_BAD_PASSWORD");
      const detail = reason.includes("BACKUP_BAD_PASSWORD") ? "backupSettings.badArchivePassword" : null;
      publish({ ...task, ...cleared, phase: password ? "password" : "invalid", error: password ? detail : reason });
    }
  }

  async function openRestoreModal(path: string) {
    if (active.current || !path || epoch !== useVaultStore.getState().securityEpoch) return;
    await inspect(publish({
      id: ++sequence.current, epoch, path, phase: "inspecting", error: null, manifest: null, ...cleared,
    }));
  }

  async function handleSelectRestoreFile() {
    if (active.current) return;
    const ticket = ++sequence.current;
    try {
      const path = await selectFilePath(directory);
      if (ticket === sequence.current && path) await openRestoreModal(path);
    } catch {
      console.error("Failed to pick restore file");
    }
  }

  function setArchivePassword(value: string) {
    if (review?.phase !== "password" || !current(review)) return;
    publish({ ...review, archivePassword: value, error: null });
  }

  function setVaultPassword(value: string) {
    if (review?.phase !== "ready" || !current(review)) return;
    publish({ ...review, vaultPassword: value, error: null });
  }

  async function unlock() {
    if (review?.phase !== "password" || !current(review) || !review.archivePassword) return;
    await inspect(publish({ ...review, phase: "inspecting", error: null }));
  }

  async function restart(target: Review) {
    if (!current(target) || (target.phase !== "staged" && target.phase !== "restart-failed")) return;
    const task = publish({ ...target, phase: "restarting", error: null });
    try {
      await relaunchApp();
    } catch (error) {
      if (current(task)) publish({ ...task, phase: "restart-failed", error: message(error) });
    }
  }

  function stale(task: Review, error = "coreDocuments.restoreChanged") {
    if (error.startsWith("orchestration.")) {
      withdrawAgentReview(task.path, task.manifest?.agentRestoreReview);
      publish({ ...task, ...cleared, manifest: null, phase: "invalid", error });
    } else {
      publish({ ...task, ...cleared, phase: "stale", error });
    }
  }

  async function confirm(confirmation: string, recoveryId?: string) {
    if (review?.phase !== "ready" || !current(review) || !review.manifest ||
        !confirmation || confirmation !== basename(review.path)) return;
    const { manifest } = review;
    const agent = manifest.agentRestoreReview;
    if (agent && (!available(review.epoch) || !validRestorePreview(manifest))) return stale(review, changedReview);
    if (recoveryId !== manifest.agentStagingRecovery?.id) return;
    if (typeof manifest.reviewId !== "string" || !manifest.reviewId.trim()) {
      return stale(review, agent ? changedReview : undefined);
    }
    const vaultRequired = useVaultStore.getState().state !== "empty";
    if (vaultRequired && !review.vaultPassword.trim()) {
      publish({ ...review, error: "backupSettings.vaultPasswordRequired" });
      return;
    }
    const task = publish({ ...review, phase: "submitting", error: null });
    try {
      const response = await useBackupStore.getState().performStageRestore(
        task.path, task.archivePassword || undefined, vaultRequired ? task.vaultPassword : undefined,
        manifest.reviewId, agent, recoveryId,
      );
      if (!current(task)) return;
      const { reviewId: _reviewId, ...inventory } = manifest;
      const phase = agent
        ? available(task.epoch) && matchesAgentReceipt(inventory, response) ? "staged" : "uncertain"
        : restoreOutcome(manifest, response);
      if (agent && phase === "uncertain") return stale(task, "orchestration.agentRestoreUnconfirmed");
      if (phase === "uncertain") return stale(task, "backupReview.uncertain");
      const receipt = publish({ ...task, ...cleared, phase });
      if (phase === "staged") {
        restartTimer.current = window.setTimeout(() => void restart(receipt), 1500);
      }
    } catch (error) {
      if (!current(task)) return;
      const reason = message(error);
      const refusal = agentRestoreError(reason);
      if (refusal) return stale(task, refusal);
      if (agent && !reason.includes("VAULT_BAD_PASSWORD") && !reason.includes("VAULT_PASSWORD_REQUIRED")) {
        return stale(task, changedReview);
      }
      if (reason.includes("BACKUP_REVIEW_CHANGED") || reason.includes("BACKUP_BAD_PASSWORD")) return stale(task);
      const detail = reason.includes("VAULT_BAD_PASSWORD") ? "backupSettings.vaultBadPassword" :
        reason.includes("VAULT_PASSWORD_REQUIRED") ? "backupSettings.vaultPasswordRequired" :
        reason.includes("BACKUP_RESTORE_BUSY") ? "backupReview.busy" :
        restoreKind(manifest) === "verify" ? "backupReview.verifyFailed" : "backupReview.stageFailed";
      publish({ ...task, vaultPassword: "", phase: "ready", error: detail });
    }
  }

  return {
    openRestoreModal, handleSelectRestoreFile,
    restore: review && {
      review, vaultState, restoring, dismiss, setArchivePassword, setVaultPassword, unlock, confirm,
      retryRestart: () => restart(review),
    },
  };
}

export type RestoreDialogState = NonNullable<ReturnType<typeof useBackupRestore>["restore"]>;
