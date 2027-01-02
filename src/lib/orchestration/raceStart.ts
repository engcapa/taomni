import type { OrchestrationResponse, OrchestrationRun as Run, OrchestrationTask as Task } from "./ipc";
import { nanoUsd } from "./nanoUsd";
import { singleResult } from "./singleResult";

function hasKeys(value: unknown, keys: string[]): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value) && Object.keys(value).length === keys.length
    && keys.every((key) => Object.hasOwn(value, key));
}

const nonempty = (value: unknown): value is string => typeof value === "string" && !!value.trim() && !value.includes("\0");
const sequence = (value: unknown): value is string => typeof value === "string"
  && /^(0|[1-9][0-9]{0,18})$/.test(value) && BigInt(value) <= 9223372036854775807n;

export function raceSource(run: Run, task: Task) {
  const baseRef = task.baseCommit ?? run.baseRef;
  if (!nonempty(task.id) || !nonempty(run.id) || run.id !== task.runId || run.state !== "active"
    || !nonempty(run.leadAgent) || run.leadAgent.trim().toLowerCase() === "taomni built-in"
    || !nonempty(run.projectId) || !nonempty(baseRef) || !nonempty(run.objective)
    || baseRef.startsWith("-") || baseRef.trim() !== baseRef || /\p{Cc}/u.test(baseRef)
    || !sequence(task.revision) || task.planOnly !== false || !Array.isArray(task.requestedScope)
    || !task.requestedScope.includes("worktree:write")) return;
  return {
    runId: run.id, repoRoot: run.projectId, objective: run.objective, baseRef,
    sourceTaskId: task.id, sourceRevision: task.revision,
  };
}

// Core resolves aliases and provider defaults. Keep custom names and their
// original spelling, but never allow a model to split or reorder the review.
export function raceModels(text: string) {
  const models = text.split("\n").map((row) => row.trim()).filter(Boolean);
  if (models.length < 2 || models.length > 3) return;
  const utf8 = new TextEncoder();
  if (models.some((name) => /[\p{Cc}\p{Cs}\u200b-\u200f\u2028-\u202e\u2066-\u2069]/u.test(name)
    || utf8.encode(name).length > 200)) return;
  const folded = models.map((name) => name.replace(/[A-Z]/g, (letter) => letter.toLowerCase()));
  if (new Set(folded).size === models.length) return models;
}

export function raceDraft(text: string, limit: string) {
  const models = raceModels(text);
  const perModelBudgetNano = nanoUsd(limit);
  if (models && perModelBudgetNano) return { models, perModelBudgetNano };
}

type Target = NonNullable<ReturnType<typeof raceSource>> & NonNullable<ReturnType<typeof raceDraft>>;
export type RaceRegistration = { raceId: string; taskIds: string[]; seq: string };

export function raceRegistration(
  reply: OrchestrationResponse<unknown>, id: string, target: Target, tasks: Task[], watermark: string,
): RaceRegistration | undefined {
  if (!singleResult(reply, id) || !sequence(reply.seq) || !sequence(watermark)
    || BigInt(reply.seq) <= BigInt(watermark)) return;
  const result = reply.result;
  if (!hasKeys(result, ["raceId", "runId", "sourceTaskId", "sourceRevision", "contestants"])
    || result.runId !== target.runId || result.sourceTaskId !== target.sourceTaskId
    || result.sourceRevision !== target.sourceRevision || typeof result.raceId !== "string"
    || !/^race-[0-9a-f]{32}$/.test(result.raceId) || !Array.isArray(result.contestants)
    || result.contestants.length !== target.models.length) return;
  const taskIds: string[] = [];
  for (const [index, row] of result.contestants.entries()) {
    if (!hasKeys(row, ["taskId", "inputModel", "budgetLimitNano"]) || row.inputModel !== target.models[index]
      || row.budgetLimitNano !== target.perModelBudgetNano || typeof row.taskId !== "string"
      || !/^task-[0-9a-f]{32}$/.test(row.taskId) || row.taskId === target.sourceTaskId
      || taskIds.includes(row.taskId)) return;
    taskIds.push(row.taskId);
  }
  if (tasks.some((task) => taskIds.includes(task.id) || task.openRaceId === result.raceId
    || task.raceSelection?.raceId === result.raceId)) return;
  return { raceId: result.raceId, taskIds, seq: reply.seq };
}

export function raceListed(receipt: RaceRegistration, runId: string, tasks: Task[], watermark: string) {
  if (!sequence(watermark) || BigInt(watermark) < BigInt(receipt.seq)) return false;
  const group = tasks.filter((row) => row.openRaceId === receipt.raceId || receipt.taskIds.includes(row.id));
  return group.length === receipt.taskIds.length && new Set(group.map((row) => row.id)).size === group.length
    && group.every((row) => row.runId === runId && row.openRaceId === receipt.raceId
      && receipt.taskIds.includes(row.id) && row.parentTaskId == null && row.planOnly === false
      && Array.isArray(row.requestedScope) && row.requestedScope.includes("worktree:read")
      && row.requestedScope.includes("worktree:write"));
}

// Only known, definitive Core refusals can permit another review immediately.
// A lost IPC reply or diagnostics from the host are never shown to the user.
export function raceRefusal(reply: OrchestrationResponse<unknown>, id: string) {
  if (!hasKeys(reply, ["ok", "requestId", "error"]) || reply.ok !== false || reply.requestId !== id
    || !hasKeys(reply.error, ["code", "messageKey", "retryable"]) || typeof reply.error.retryable !== "boolean"
    || typeof reply.error.code !== "string" || typeof reply.error.messageKey !== "string") return;
  switch (reply.error.code + "/" + reply.error.messageKey) {
    case "TOOL_UNAVAILABLE/orch.error.previewOnly": return "raceStartPreviewOnly";
    case "UNAUTHORIZED/orch.error.roleDenied":
    case "SCOPE_DENIED/orch.error.scopeDenied":
    case "HUMAN_REQUIRED/orch.error.humanRequired": return "raceStartDenied";
    case "PREVIEW_STALE/orch.error.previewStale":
    case "CONFLICT/orch.error.previewStale": return "raceStartStale";
    case "INVALID_INPUT/orch.error.raceNeedsMultipleModels":
    case "INVALID_INPUT/orch.error.unsupportedAgent":
    case "TOOL_UNAVAILABLE/orch.error.unsupportedAgent": return "raceStartAliases";
    case "INVALID_INPUT/orch.error.invalidBudget": return "raceStartInvalidLimit";
    case "INVALID_INPUT/orch.error.invalidRepoRoot": return "raceStartInvalidRoot";
    case "INVALID_INPUT/orch.error.invalidRunInput": return "raceStartInvalidSource";
  }
}
