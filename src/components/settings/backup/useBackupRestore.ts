import { useLayoutEffect, useRef, useState } from "react";
import { agentRestoreError, changedReview, matchesAgentReceipt, validRestorePreview, withdrawAgentReview } from "../../../lib/backupAgentReview";
import type { BackupInspection } from "../../../lib/backup";
import { hasReviewableFiles, restoreKind, restoreOutcome } from "../../../lib/backupRestore";
import { basename } from "../../../lib/filePaths";
import { selectFilePath } from "../../../lib/ipc";
import { isTauriRuntime } from "../../../lib/runtime";
import { relaunchApp } from "../../../lib/updateService";
import { currentWindowLabel } from "../../../lib/windowLabel";
import { useBackupStore } from "../../../stores/backupStore";
import { useVaultStore } from "../../../stores/vaultStore";

type Phase = "inspecting" | "password" | "invalid" | "ready" | "submitting" |
  "stale" | "verified" | "staged" | "restarting" | "restart-failed";

interface Review {
  id: number;
  epoch: number;
  agentOwner?: string;
  path: string;
  phase: Phase;
  manifest: BackupInspection | null;
  error: string | null;
  archivePassword: string;
  vaultPassword: string;
}

// Core checks the writer, instance and profile. The renderer must also
// retire the decision when this particular review loses its visible owner.
function agentOwner() {
  const state = useVaultStore.getState();
  if (state.state === "locked" || state.transitionPending || state.requiresUnlock || document.hidden) return null;
  const label = currentWindowLabel();
  if (label !== "main" && (label !== null || isTauriRuntime())) return null;
  return JSON.stringify([label, state.securityEpoch, state.state]);
}

const cleared = { archivePassword: "", vaultPassword: "" };
const message = (error: unknown) => error instanceof Error ? error.message : String(error);

/** Keep each picker, inspection, approval and restart with the same panel and
 * Vault session. The ref also prevents double submission before React renders. */
export function useBackupRestore(directory: string) {
  const [review, setReview] = useState<Review | null>(null);
  const active = useRef<Review | null>(null);
  const sequence = useRef(0);
  const ownerRevision = useRef(0);
  const selected = useRef<(() => void) | null>(null);
  const restartTimer = useRef<number | undefined>(undefined);
  const vaultState = useVaultStore(s => s.state);
  const epoch = useVaultStore(s => s.securityEpoch);
  const restoring = useBackupStore(s => s.restoring);

  function invalidate() {
    sequence.current++;
    selected.current = null;
    if (active.current?.phase === "ready" || active.current?.phase === "submitting") {
      withdrawAgentReview(active.current.path, active.current.manifest?.agentRestoreReview);
    }
    active.current = null;
    window.clearTimeout(restartTimer.current);
    restartTimer.current = undefined;
  }

  function interruptAgent(task: Review) {
    const error = task.phase === "restarting" ? "orchestration.agentRestoreRestartIssued"
      : task.phase === "staged" || task.phase === "restart-failed" ? "orchestration.agentRestoreStagedInterrupted"
      : task.phase === "submitting" ? "orchestration.agentRestoreUnconfirmed" : changedReview;
    invalidate();
    publish({ ...task, ...cleared, epoch: useVaultStore.getState().securityEpoch, agentOwner: undefined,
      manifest: null, phase: "invalid", error });
  }

  useLayoutEffect(() => invalidate, []);
  useLayoutEffect(() => {
    let previous = agentOwner();
    const changed = () => {
      const next = agentOwner();
      if (previous !== next) ownerRevision.current++;
      previous = next;
      const task = active.current;
      if (task?.agentOwner && task.agentOwner !== next) {
        interruptAgent(task);
      } else if (task && task.epoch !== useVaultStore.getState().securityEpoch) {
        invalidate();
        setReview(null);
      }
      if (!document.hidden && selected.current) {
        const start = selected.current;
        selected.current = null;
        start();
      }
    };
    const stop = useVaultStore.subscribe(changed);
    document.addEventListener("visibilitychange", changed);
    return () => {
      stop();
      document.removeEventListener("visibilitychange", changed);
    };
  }, []);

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
    // The member list is unknown until inspection returns. Record even
    // transient loss, but only apply this restriction to an Agent archive.
    const origin = agentOwner();
    const revision = ownerRevision.current;
    const retained = () => origin !== null && revision === ownerRevision.current && origin === agentOwner();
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
      if (!validRestorePreview(manifest) || (hasAgentReview && (!retained() || !hasReviewableFiles(manifest)))) {
        withdrawAgentReview(task.path, manifest?.agentRestoreReview);
        return stale(task, changedReview);
      }
      publish({ ...task, agentOwner: hasAgentReview ? origin ?? undefined : undefined, manifest, phase: "ready", error: null });
    } catch (error) {
      if (!current(task)) return;
      const reason = message(error);
      const refusal = agentRestoreError(reason);
      if (refusal) {
        if (!retained() && reason !== "AGENT_RESTORE_MAIN_REQUIRED") return stale(task, changedReview);
        return stale({ ...task, agentOwner: origin ?? undefined }, refusal);
      }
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
    selected.current = null;
    try {
      const path = await selectFilePath(directory);
      if (ticket !== sequence.current || !path) return;
      // The system picker can return before the desktop webview is shown.
      // Start the review only on return, and only for this exact selection.
      if (document.hidden) {
        selected.current = () => {
          if (ticket === sequence.current) void openRestoreModal(path);
        };
      } else await openRestoreModal(path);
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
    if (target.agentOwner && target.agentOwner !== agentOwner()) return interruptAgent(target);
    let task = publish({ ...target, phase: target.agentOwner ? "staged" : "restarting", error: null });
    let reviewing = false;
    // The first request can be refused before shutdown while documents are
    // reviewed. Each dispatch and the intervening review need the same owner.
    const guard = (step: "dispatch" | "review") => {
      if (!current(task) || task.agentOwner !== agentOwner()) return false;
      reviewing = step === "review";
      task = publish({ ...task, phase: reviewing ? "staged" : "restarting" });
      return true;
    };
    try {
      if (task.agentOwner) await relaunchApp(guard);
      else await relaunchApp();
    } catch (error) {
      if (!current(task)) return;
      if (!task.agentOwner) {
        publish({ ...task, phase: "restart-failed", error: message(error) });
        return;
      }
      // Finalization and release may fail after a successful restart request.
      // Only a document decision cancelled before dispatch permits a retry.
      if (!reviewing || task.agentOwner !== agentOwner() || !(error instanceof Error)
        || error.message !== "browser-exit-cancelled") return interruptAgent(task);
      publish({ ...task, manifest: null, phase: "restart-failed", error: "orchestration.agentRestoreStagedInterrupted" });
    }
  }

  function stale(task: Review, error = "coreDocuments.restoreChanged") {
    if (error.startsWith("orchestration.")) {
      withdrawAgentReview(task.path, task.manifest?.agentRestoreReview);
      const guide = error === "orchestration.windowsStagingReview" || error === "orchestration.windowsSafetyCopyReview";
      publish({ ...task, ...cleared, agentOwner: guide ? task.agentOwner : undefined, manifest: null, phase: "invalid", error });
    } else {
      publish({ ...task, ...cleared, phase: "stale", error });
    }
  }

  async function confirm(confirmation: string, recoveryId?: string) {
    if (review?.phase !== "ready" || !current(review) || !review.manifest ||
        !confirmation || confirmation !== basename(review.path)) return;
    const { manifest } = review;
    const agent = manifest.agentRestoreReview;
    if (agent && (review.agentOwner !== agentOwner() || !validRestorePreview(manifest))) return stale(review, changedReview);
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
        ? task.agentOwner === agentOwner() && matchesAgentReceipt(inventory, response) ? "staged" : "uncertain"
        : restoreOutcome(manifest, response);
      if (agent && phase === "uncertain") return stale(task, "orchestration.agentRestoreUnconfirmed");
      if (phase === "uncertain") return stale(task, "backupReview.uncertain");
      const receipt = publish({ ...task, ...cleared, phase });
      if (phase === "staged") {
        restartTimer.current = window.setTimeout(() => void restart(receipt), 1500);
      }
    } catch (error) {
      if (!current(task)) return;
      if (agent && task.agentOwner !== agentOwner()) return interruptAgent(task);
      if (agent && typeof error !== "string" && !(error instanceof Error)) {
        return stale(task, "orchestration.agentRestoreUnconfirmed");
      }
      const reason = message(error);
      const refusal = agentRestoreError(reason);
      if (refusal) return stale(task, refusal);
      if (agent && reason !== "VAULT_BAD_PASSWORD" && reason !== "VAULT_PASSWORD_REQUIRED") {
        // Only exact password refusals precede ticket consumption. An
        // unknown transport failure can follow publication of the intent.
        if (reason === "BACKUP_REVIEW_CHANGED" || reason === "BACKUP_RESTORE_BUSY") return stale(task, changedReview);
        return stale(task, "orchestration.agentRestoreUnconfirmed");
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
