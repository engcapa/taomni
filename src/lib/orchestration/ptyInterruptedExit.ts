import type { OrchestrationTask } from "./ipc";

/** Display-only metadata from a recovered, already fenced dispatch. */
export interface PtyInterruptedExit {
  generation: string;
  runId: string;
  taskId: string;
  dispatchId: string;
  agentId: string;
  attempt: number;
  exitCode: number;
  bytes: number;
  writtenCount: number;
  observedAtMs: number;
  recoveredAtMs: number;
  report: "pending" | "accepted" | "failed";
}

function validInt(value: number, max: number) {
  return Number.isSafeInteger(value) && value >= 0 && value <= max;
}

/** Only identifies the kind of interrupted review. It cannot establish exit. */
export function interruptedTarget(task: OrchestrationTask) {
  const scope = task.requestedScope;
  return task.failureReason === "PTY_REVIEW_INTERRUPTED" && task.state === "failed"
    && task.dispatchState === "fenced" && task.slotHeld === false && task.retryBlocked === true
    && !task.planOnly && task.operationId == null && Array.isArray(scope) && scope.length === 2
    && scope.includes("worktree:read") && scope.includes("pty.review")
    && typeof task.id === "string" && !!task.id.trim() && typeof task.runId === "string" && !!task.runId.trim()
    && typeof task.agentId === "string" && /^pty:[a-z0-9._-]+$/.test(task.agentId)
    && typeof task.activeDispatchId === "string" && !!task.activeDispatchId.trim()
    && Number.isSafeInteger(task.attemptCount) && task.attemptCount > 0
    && task.acpResident === undefined && task.codexResident === undefined && task.claudeResident === undefined
    && task.acpInterruption === undefined && task.acpRecovery === undefined && task.acpBackground == null;
}

/** Never infer exit from a terminal screen, OSC, a stopped badge or PID. */
export function interruptedExit(task: OrchestrationTask, generation: string, v = task.ptyInterruptedExit) {
  if (!interruptedTarget(task) || !v || typeof v !== "object" || Array.isArray(v) || Object.keys(v).length !== 12
    || typeof generation !== "string" || !generation.trim() || generation !== v.generation
    || !v.runId || v.runId !== task.runId || !v.taskId || v.taskId !== task.id
    || v.dispatchId !== task.activeDispatchId || v.agentId !== task.agentId || v.attempt !== task.attemptCount
    || !validInt(v.exitCode, 255) || !validInt(v.bytes, 16 * 1024 * 1024) || !validInt(v.writtenCount, 8)
    || !validInt(task.createdAtMs, v.observedAtMs) || !validInt(v.observedAtMs, v.recoveredAtMs)
    || !v.observedAtMs || !validInt(v.recoveredAtMs, 8_640_000_000_000_000)
    || task.updatedAtMs !== v.recoveredAtMs || !["pending", "accepted", "failed"].includes(v.report)
    || (v.report === "accepted" && (v.exitCode !== 0 || !v.writtenCount))) return null;
  return v;
}
