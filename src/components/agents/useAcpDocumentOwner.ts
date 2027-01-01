import { useLayoutEffect, useMemo, useRef } from "react";
import { textApproval, workspaceAvailable, workspacePeer } from "../../lib/orchestration/acpPeer";
import type { OrchestrationUiState } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";
import { useObservedOwner } from "./useObservedOwner";

// These are the visible fields of the one pending, offline root. The pinned
// checkout, file handles and release gate remain exclusively in Core.
function original(state: OrchestrationUiState, taskId: string) {
  const security = vault.getState();
  // Native initialize_vault_authority permits Empty and Unlocked for this
  // offline command. A change between them still invalidates the review.
  if (!state.connected || state.loading || state.error !== null || !state.subscriptionId || !state.generation
    || state.windowLabel !== "main" || state.selectedTaskId !== taskId || state.page !== "feed"
    || state.newRunOpen || state.settingsOpen || typeof document === "undefined" || document.hidden
    || (security.state !== "empty" && security.state !== "unlocked") || security.transitionPending || security.requiresUnlock
    || !state.capabilities.includes("run.approve") || !state.capabilities.includes("acp.document")) return null;
  const matching = state.tasks.filter((task) => task.id === taskId);
  const task = matching[0];
  if (matching.length !== 1 || !task || task.planOnly !== true || task.parentTaskId != null
    || (task.state !== "ready" && task.state !== "pending") || task.attemptCount !== 0 || task.activeDispatchId != null
    || state.tasks.some((row) => row.id !== taskId && row.runId === task.runId)) return null;
  const peer = textApproval(task, state.acpV2Peer);
  if (!peer || !workspaceAvailable(peer, state.capabilities)
    || (workspacePeer(peer) && !state.capabilities.includes("acp.workspaceSnapshot"))) return null;
  const rows = state.runs.filter((run) => run.id === task.runId);
  const run = rows[0];
  if (rows.length !== 1 || !run || run.state !== "active" || run.leadAgent !== task.agentId) return null;
  return JSON.stringify([state.generation, state.subscriptionId, security.state, security.securityEpoch,
    run.id, run.createdAtMs, run.projectId, run.baseRef, run.objective, run.policyVersion,
    task.id, task.createdAtMs, task.revision, task.baseCommit, task.state, task.title, task.branch, peer.peerRef,
    peer.name, peer.version, peer.isolation]);
}

export function useAcpDocumentOwner(taskId: string | undefined) {
  return useObservedOwner(taskId, original);
}

// Keep a local approval usable only while that exact set of checkmarks is
// displayed. The callback handed to the submitter retains no file contents.
export function useDocumentConsent(review: object | undefined, current: () => boolean) {
  const marker = useMemo(() => Symbol(), [review]);
  const shown = useRef<symbol | undefined>(undefined);
  useLayoutEffect(() => {
    shown.current = marker;
    return () => { shown.current = undefined; };
  }, [marker]);
  return {
    current: () => shown.current === marker && current(),
    revoke: () => { if (shown.current === marker) shown.current = undefined; },
  };
}
