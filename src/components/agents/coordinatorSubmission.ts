import type { SubCoordinator } from "../../lib/orchestration/subCoordinator";
import { useOrchestrationStore as fleet, type OrchestrationUiState } from "../../stores/orchestrationStore";

// A task.create sent to Core outlives its detail panel. Keep only the
// identity of the proposed branch slot, never its objective or approval.
type Slot = Pick<SubCoordinator, "parentTaskId" | "dispatchId" | "runId"> & {
  generation: string;
  index: number;
};

export interface AssignmentWrite extends Slot {
  key: string;
  pending: boolean;
}

const slots = new Map<string, AssignmentWrite>();
const listeners = new Set<() => void>();
let unsubscribe: (() => void) | undefined;

export function assignmentSlot(generation: string, view: SubCoordinator) {
  const { runId, parentTaskId, dispatchId } = view;
  const index = view.siblings?.length ?? 0;
  const key = JSON.stringify([generation, runId, parentTaskId, dispatchId, index]);
  return { generation, runId, parentTaskId, dispatchId, index, key };
}

export function watchAssignments(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

export function assignmentWrite(key: string) {
  return slots.get(key);
}

function notify() {
  if (!slots.size) {
    unsubscribe?.();
    unsubscribe = undefined;
  }
  for (const listener of listeners) listener();
}

function retired(slot: Slot, state: OrchestrationUiState) {
  if (slot.generation !== state.generation) return true;
  if (!state.connected || state.loading || !state.subscriptionId || state.windowLabel !== "main") return false;
  return !state.tasks.some((row) => row.id === slot.parentTaskId && row.runId === slot.runId
    && row.activeDispatchId === slot.dispatchId && row.dispatchState === "active"
    && (row.additionalCoordinator?.siblings?.length ?? 0) <= slot.index);
}

function prune(state: OrchestrationUiState) {
  const size = slots.size;
  for (const [key, entry] of slots) {
    if (!entry.pending && retired(entry, state)) slots.delete(key);
  }
  if (size !== slots.size) notify();
}

export function beginAssignment(slot: ReturnType<typeof assignmentSlot>) {
  if (slots.has(slot.key)) return;
  const entry = { ...slot, pending: true };
  slots.set(entry.key, entry);
  unsubscribe ??= fleet.subscribe(prune);
  notify();
  return entry;
}

export function finishAssignment(entry: AssignmentWrite, acknowledged: boolean) {
  if (slots.get(entry.key) !== entry) return;
  if (acknowledged || retired(entry, fleet.getState())) slots.delete(entry.key);
  else slots.set(entry.key, { ...entry, pending: false });
  notify();
}

export function recheckAssignment(entry: AssignmentWrite) {
  if (!entry.pending && slots.get(entry.key) === entry) {
    slots.delete(entry.key);
    notify();
  }
}
