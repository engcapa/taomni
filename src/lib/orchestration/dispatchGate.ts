import type { OrchestrationResponse, OrchestrationTask as Task } from "./ipc";
import { singleResult } from "./singleResult";

export interface DispatchGate {
  writer: string;
  generation: string;
  vaultEpoch: string;
  runId: string;
  taskId: string;
  taskRevision: string;
  gateId: string | null;
  revision: string | null;
}

const maxRevision = 9223372036854775807n;
const positive = (value: unknown, max: bigint): value is string =>
  typeof value === "string" && /^[1-9][0-9]{0,19}$/.test(value) && BigInt(value) <= max;
const identifier = (value: unknown): value is string =>
  typeof value === "string" && /^[a-zA-Z0-9][a-zA-Z0-9:._-]{0,127}$/.test(value);
const gateId = (value: unknown): value is string => typeof value === "string" && /^gate-main-[0-9a-f]{32}$/.test(value);

export function dispatchOffer(task: Task, generation: string): DispatchGate | undefined {
  const source = task.dispatchGate;
  if (!source || typeof source !== "object" || Array.isArray(source) || Object.keys(source).length !== 8
    || typeof source.writer !== "string" || !/^inst-[0-9a-f]{32}$/.test(source.writer)
    || !generation || source.generation !== generation || !positive(source.vaultEpoch, 18446744073709551615n)
    || !identifier(task.id) || !identifier(task.runId) || source.taskId !== task.id || source.runId !== task.runId
    || !positive(source.taskRevision, maxRevision - 1n) || task.revision !== source.taskRevision
    || task.planOnly !== false || task.attemptCount !== 0 || task.activeDispatchId != null || task.dispatchState != null
    || (task.slotHeld != null && task.slotHeld !== false) || task.operationId != null
    || task.uiKind === "unknown" || task.failureReason === "EFFECT_UNKNOWN") return;
  const existing = gateId(source.gateId) && source.revision === "1";
  // A new hold must leave one task revision available for its later release.
  if (!existing && (source.gateId !== null || source.revision !== null || BigInt(task.revision) >= maxRevision - 1n)) return;
  if (task.state !== "pending" && task.state !== "ready" && !(existing && task.state === "blocked_dependency")) return;
  return {
    writer: source.writer, generation, vaultEpoch: source.vaultEpoch, runId: task.runId, taskId: task.id,
    taskRevision: task.revision, gateId: source.gateId, revision: source.revision,
  };
}

export function confirmedGate(reply: OrchestrationResponse, requestId: string, expected: DispatchGate): string | undefined {
  const result = reply?.result;
  if (!singleResult(reply, requestId) || !reply.seq || reply.seq === "0"
    || !result || typeof result !== "object" || Array.isArray(result) || Object.keys(result).length !== 5
    || result.runId !== expected.runId || result.taskId !== expected.taskId || !gateId(result.gateId)) return;
  if (expected.gateId === null) {
    if (result.state === "open" && result.revision === "1") return result.gateId;
  } else if (result.gateId === expected.gateId && result.state === "approved" && result.revision === "2") {
    return result.gateId;
  }
}

// The receipt identifies the one hold. A release can race with the first claim
// or leave the task blocked by an upstream dependency. Never infer permission to
// perform an operation from a dispatch hold or from the absence of an offer.
export function gateApplied(task: Task, expected: DispatchGate, id: string): boolean {
  if (!gateId(id) || (expected.gateId !== null && expected.gateId !== id) || task.uiKind === "unknown"
    || task.id !== expected.taskId || task.runId !== expected.runId || task.planOnly !== false
    || !positive(task.revision, maxRevision) || task.operationId != null || task.failureReason === "EFFECT_UNKNOWN") return false;
  const next = BigInt(expected.taskRevision) + 1n;
  const offer = dispatchOffer(task, expected.generation);
  if (offer) return BigInt(task.revision) === next && offer.writer === expected.writer && offer.vaultEpoch === expected.vaultEpoch
    && offer.gateId === (expected.gateId === null ? id : null);
  if (!expected.gateId || id !== expected.gateId || task.dispatchGate != null) return false;
  if (task.state === "blocked_dependency") return BigInt(task.revision) === next && task.attemptCount === 0
    && task.activeDispatchId == null && task.dispatchState == null && !task.slotHeld;
  return BigInt(task.revision) > next && task.attemptCount === 1 && identifier(task.activeDispatchId)
    && task.slotHeld === true && (task.state === "running" || task.state === "waiting_input")
    && (task.dispatchState === "active" || task.dispatchState === "starting");
}
