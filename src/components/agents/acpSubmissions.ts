import type { AcpTarget } from "../../lib/orchestration/acpControl";
import { useOrchestrationStore as fleet, type OrchestrationUiState } from "../../stores/orchestrationStore";

export type AcpAction = "acp.interrupt" | "acp.cancel";

export function activeAcpTask(state: OrchestrationUiState, taskId: string, action: AcpAction) {
  if (state.page !== "feed" || state.selectedTaskId !== taskId || state.acpV2Peer?.isolation) return false;
  const tasks = state.tasks.filter((row) => row.id === taskId);
  const task = tasks[0];
  if (tasks.length !== 1 || !task || task.planOnly || !task.activeDispatchId
    || state.tasks.some((row) => row.id !== taskId && row.activeDispatchId === task.activeDispatchId)) return false;
  const runs = state.runs.filter((row) => row.id === task.runId);
  if (runs.length !== 1 || runs[0]?.state !== "active") return false;
  // Only foreground interruption requires a prompt free of open decisions.
  // Core additionally checks unconsumed grants and private peer state.
  return action === "acp.cancel"
    || (!state.approvals.some((item) => item.dispatchId === task.activeDispatchId && item.state === "open")
      && !state.questions.some((item) => item.dispatchId === task.activeDispatchId && item.status === "open"));
}

// A task panel is discarded on navigation and during subscription refresh.
// Keep only a window-local guard. Never retain an approval token, reply,
// selected ordinal or any part of the provider's prompt.
export interface Submission extends AcpTarget {
  key: string;
  pending: boolean;
}
const writes = new Map<string, Submission>();
const listeners = new Set<() => void>();
let stop: (() => void) | undefined;

export function watchSubmissions(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

function notify() {
  if (!writes.size) {
    stop?.();
    stop = undefined;
  }
  for (const listener of listeners) listener();
}

function retired(entry: Submission, state: OrchestrationUiState) {
  // Leaving a generation doesn't cancel the IPC. A return before settlement
  // must find the original guard, without blocking a different generation.
  if (entry.pending) return false;
  return entry.generation !== state.generation || (state.connected && !state.loading
    && !!state.subscriptionId && !state.tasks.some((row) =>
      row.id === entry.taskId && row.activeDispatchId === entry.dispatchId && row.dispatchState === "active"));
}

function prune(state: OrchestrationUiState) {
  const size = writes.size;
  for (const [key, entry] of writes) if (retired(entry, state)) writes.delete(key);
  if (size !== writes.size) notify();
}

export function submission(key: string) {
  return writes.get(key);
}

export function startSubmission(key: string, target: AcpTarget) {
  if (writes.has(key)) return;
  const entry = { key, generation: target.generation, taskId: target.taskId, dispatchId: target.dispatchId, pending: true };
  writes.set(key, entry);
  stop ??= fleet.subscribe(prune);
  notify();
  return entry;
}

// Only the holder can finish this write. An unresolved outcome requires
// an explicit new inspection after the original IPC has returned.
export function finishSubmission(entry: Submission, resolved: boolean) {
  if (writes.get(entry.key) !== entry) return;
  const settled = { ...entry, pending: false };
  if (resolved || retired(settled, fleet.getState())) writes.delete(entry.key);
  else writes.set(entry.key, settled);
  notify();
}
