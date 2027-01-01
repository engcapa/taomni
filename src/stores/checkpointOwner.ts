import { validCapture, type Checkpoint, type CheckpointTarget, type QuotaReview } from "../lib/orchestration/checkpoint";
import type { OrchestrationResponse } from "../lib/orchestration/ipc";
import { fields, time } from "../lib/orchestration/workerOperation";
import type { OrchestrationUiState } from "./orchestrationStore";
import { useVaultStore } from "./vaultStore";

// Core permits a local Git checkpoint on an empty profile. Initializing a
// Vault still changes who is reviewing the candidate refs and the new tree.
export function checkpointTaskOwner(state: OrchestrationUiState, taskId: string) {
  const user = useVaultStore.getState();
  if (typeof document === "undefined" || document.hidden || !state.generation || !state.subscriptionId
    || !state.connected || state.loading || state.windowLabel !== "main" || state.page !== "feed"
    || state.newRunOpen || state.settingsOpen || state.selectedTaskId !== taskId
    || !state.capabilities.includes("run.tools") || user.requiresUnlock || user.transitionPending
    || (user.state !== "empty" && user.state !== "unlocked")) return null;

  const tasks = state.tasks.filter((row) => row.id === taskId);
  const task = tasks[0];
  if (tasks.length !== 1 || !task) return null;
  const runs = state.runs.filter((row) => row.id === task.runId);
  const run = runs[0];
  if (runs.length !== 1 || !run || !run.projectId || (run.state !== "active" && run.state !== "settled")) return null;
  return JSON.stringify([
    state.generation, state.subscriptionId, user.state, user.securityEpoch,
    run.id, run.createdAtMs, run.projectId, run.baseRef, run.policyVersion, run.state,
    task.id, task.createdAtMs, task.revision, task.state, task.branch, task.activeDispatchId, task.dispatchState,
  ]);
}

// The main tools modal may have one active capture. Its notification can
// reach events.since on either side of the command reply. An event never
// enables restore. Only a verified command reply can do so.
interface Publication {
  target: CheckpointTarget;
  current: () => boolean;
  matches: (data: Checkpoint) => boolean;
  notified: boolean;
}
let active: Publication | undefined;

export function watchCheckpoint(target: CheckpointTarget, approved: QuotaReview | undefined, current: () => boolean) {
  let seen: Checkpoint | undefined;
  const entry: Publication = {
    target, current, notified: false,
    matches(data) {
      if (active !== entry || !current() || !validCapture(data, target, approved)) return false;
      const first = seen ??= data;
      return first.treeOid === data.treeOid && first.includedFiles === data.includedFiles
        && first.skippedFiles.length === data.skippedFiles.length
        && first.skippedFiles.every((file, index) => file === data.skippedFiles[index]);
    },
  };
  active = entry;
  return {
    confirm: entry.matches,
    notified: () => entry.notified,
    close: () => { if (active === entry) active = undefined; },
  };
}

type EventBatch = OrchestrationResponse<{ events?: unknown[] }>;

export function checkpointCursor(
  before: OrchestrationUiState, latest: OrchestrationUiState, reply: EventBatch, id: string,
) {
  const watched = active;
  if (!watched || watched.notified || before !== latest || before.error || !watched.current()
    || before.selectedTaskId !== watched.target.threadId || !checkpointTaskOwner(before, watched.target.threadId)
    || reply.ok !== true || reply.requestId !== id || !fields(reply, 4) || !fields(reply.result, 1)
    || !Array.isArray(reply.result?.events) || reply.result.events.length !== 1
    || !/^(0|[1-9][0-9]{0,18})$/.test(before.watermarkSeq) || BigInt(before.watermarkSeq) >= 9223372036854775807n
    || reply.seq !== String(BigInt(before.watermarkSeq) + 1n)) return;

  const event = reply.result.events[0] as Record<string, unknown>;
  if (!fields(event, 8) || event.seq !== reply.seq || event.generation !== before.generation
    || event.eventType !== "checkpoint.captured" || event.revision !== "1" || event.runId !== null
    || event.entityId !== watched.target.threadId || typeof event.createdAtMs !== "number" || !time(event.createdAtMs)
    || !watched.matches(event.projection as Checkpoint)) return;
  watched.notified = true;
  return reply.seq;
}
