// Owner and live-slot checks are identical for local read-only disclosures.
// Each caller must name its own action. Neither route can inherit the other.
import type { OrchestrationTask } from "../../lib/orchestration/ipc";
import { canApproveLocal, type includeGraph, type selectedDirectory, type publicArchive, type publicDirectory, type publicProfile, type publicProfiles, type publicWordTable } from "../../lib/orchestration/localPlan";
import { useOrchestrationStore as fleet } from "../../stores/orchestrationStore";
import { useVaultStore as vault } from "../../stores/vaultStore";

type Action = typeof publicProfile | typeof publicProfiles | typeof includeGraph | typeof selectedDirectory | typeof publicArchive | typeof publicDirectory | typeof publicWordTable;
export interface DisclosureTask {
  generation: string;
  epoch: number;
  task: OrchestrationTask;
  readOnly: boolean;
}

export function security(s: ReturnType<typeof vault.getState>, epoch: number) {
  return s.state === "unlocked" && !s.transitionPending && !s.requiresUnlock && s.securityEpoch === epoch;
}

export function owned(s: ReturnType<typeof fleet.getState>, { generation, task }: DisclosureTask, action: Action) {
  const same = s.tasks.filter((t) => t.id === task.id);
  const original = same[0];
  return s.connected && !s.loading && !s.error && s.windowLabel === "main" && s.generation === generation
    && !!s.subscriptionId && s.selectedTaskId === task.id && same.length === 1 && !!original
    && !original.planOnly && original.agentId === task.agentId && original.runId === task.runId
    && original.activeDispatchId === task.activeDispatchId && original.revision === task.revision
    && original.operationId === task.operationId && original.state === task.state && original.dispatchState === task.dispatchState && original.slotHeld === task.slotHeld
    && canApproveLocal(original, s.capabilities, action);
}

export function active(s: ReturnType<typeof fleet.getState>, { task, readOnly }: DisclosureTask) {
  return !readOnly && task.state === "running" && task.dispatchState === "active" && task.slotHeld === true
    && !!task.activeDispatchId && !task.operationId && s.runs.filter((r) => r.id === task.runId).length === 1
    && s.runs.some((r) => r.id === task.runId && r.state === "active")
    && !s.tasks.some((t) => t.id !== task.id && t.activeDispatchId === task.activeDispatchId);
}

export function useDisclosureOwner(props: DisclosureTask, action: Action) {
  const unlocked = vault((s) => security(s, props.epoch));
  const id = fleet((s) => owned(s, props, action) ? s.subscriptionId : null);
  const live = fleet((s) => active(s, props));
  return { subscriptionId: unlocked ? id : null, live };
}
