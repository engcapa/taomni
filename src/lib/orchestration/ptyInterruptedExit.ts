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

/** Never infer exit from a terminal screen, OSC, a stopped badge or PID. */
export function interruptedExit(task: OrchestrationTask, generation: string) {
  const v = task.ptyInterruptedExit;
  const scope = task.requestedScope;
  if (!v || typeof v !== "object" || Array.isArray(v) || Object.keys(v).length !== 12
    || typeof generation !== "string" || !generation.trim() || generation !== v.generation
    || !v.runId || v.runId !== task.runId || !v.taskId || v.taskId !== task.id
    || typeof v.dispatchId !== "string" || !v.dispatchId.trim() || v.dispatchId !== task.activeDispatchId
    || typeof v.agentId !== "string" || !/^pty:[a-z0-9._-]+$/.test(v.agentId) || task.agentId !== v.agentId
    || task.state !== "failed" || task.dispatchState !== "fenced" || task.slotHeld !== false
    || task.retryBlocked !== true || task.planOnly || task.operationId != null
    || task.failureReason !== "PTY_REVIEW_INTERRUPTED" || !Array.isArray(scope) || scope.length !== 2
    || !scope.includes("worktree:read") || !scope.includes("pty.review")
    || task.acpResident !== undefined || task.codexResident !== undefined || task.claudeResident !== undefined
    || task.acpInterruption !== undefined || task.acpRecovery !== undefined || task.acpBackground != null
    || !Number.isSafeInteger(v.attempt) || v.attempt < 1 || v.attempt !== task.attemptCount
    || !validInt(v.exitCode, 255) || !validInt(v.bytes, 16 * 1024 * 1024) || !validInt(v.writtenCount, 8)
    || !validInt(task.createdAtMs, v.observedAtMs) || !validInt(v.observedAtMs, v.recoveredAtMs)
    || !v.observedAtMs || !validInt(v.recoveredAtMs, 8_640_000_000_000_000)
    || task.updatedAtMs !== v.recoveredAtMs || !["pending", "accepted", "failed"].includes(v.report)
    || (v.report === "accepted" && (v.exitCode !== 0 || !v.writtenCount))) return null;
  return v;
}
