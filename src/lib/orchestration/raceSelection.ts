import type { OrchestrationResponse, OrchestrationTask as Task } from "./ipc";
import { singleResult } from "./singleResult";

export const identifier = (value: unknown): value is string =>
  typeof value === "string" && /^[a-zA-Z0-9][a-zA-Z0-9:._-]{0,127}$/.test(value);

export function completed(task: Task) {
  return task.state === "completed" && Number.isSafeInteger(task.attemptCount) && task.attemptCount > 0
    && task.activeDispatchId == null && task.dispatchState == null && task.slotHeld !== true
    && task.operationId == null && task.failureReason !== "EFFECT_UNKNOWN" && task.uiKind !== "unknown";
}

function member(task: Task, verified: boolean) {
  // The model hint is only for display. Never copy the objective, branch or checkout path.
  const model = /^\[Race ([a-zA-Z0-9][a-zA-Z0-9:._-]{0,127})\]/.exec(task.title)?.[1] ?? "";
  return {
    id: task.id, model, agentId: task.agentId, created: task.createdAtMs,
    revision: task.revision, attempt: task.attemptCount, state: task.state,
    dispatch: verified && completed(task) ? task.raceDispatchId : null,
  };
}

export interface Contest {
  id: string;
  members: ReturnType<typeof member>[];
}

export function raceGroups(tasks: Task[], runId: string): Contest[] {
  if (!identifier(runId)) return [];
  const contests = new Map<string, Task[]>();
  const ids = new Set<string>();
  const dispatches = new Set<string>();
  const duplicates = new Set<string>();
  for (const row of tasks) {
    if (ids.has(row.id)) duplicates.add(row.id);
    ids.add(row.id);
    if (identifier(row.raceDispatchId)) {
      if (dispatches.has(row.raceDispatchId)) duplicates.add(row.raceDispatchId);
      dispatches.add(row.raceDispatchId);
    }
    if (!identifier(row.openRaceId)) continue;
    const group = contests.get(row.openRaceId) ?? [];
    group.push(row);
    contests.set(row.openRaceId, group);
  }
  const groups: Contest[] = [];
  for (const [id, rows] of contests) {
    if (rows.length < 2 || rows.length > 3 || !rows.every((row) =>
      row.runId === runId && identifier(row.id) && !duplicates.has(row.id)
      && row.parentTaskId == null && row.planOnly === false && Array.isArray(row.requestedScope)
      && row.requestedScope.includes("worktree:read") && row.requestedScope.includes("worktree:write"))) continue;
    groups.push({ id, members: rows.map((row) => member(row,
      identifier(row.raceDispatchId) && !duplicates.has(row.raceDispatchId))) });
  }
  return groups;
}

export type RaceChoice = { raceId: string; winnerTaskId: string; expectedDispatchId: string };

export function preservedCount(
  reply: OrchestrationResponse<unknown>, id: string, choice: RaceChoice, members: number,
): number | undefined {
  if (!singleResult(reply, id)) return;
  const result = reply.result as Record<string, unknown>;
  if (typeof result !== "object" || Array.isArray(result) || Object.keys(result).length !== 4
    || result.raceId !== choice.raceId || result.winnerTaskId !== choice.winnerTaskId
    || result.winnerDispatchId !== choice.expectedDispatchId) return;
  const paths = result.preservedLosingWorktrees;
  if (Array.isArray(paths) && paths.length < members && new Set(paths).size === paths.length
    && Array.from(paths).every((path) => typeof path === "string" && path.trim() && !path.includes("\0"))) return paths.length;
}

// The command identifies the winner. The renewed subscription must independently
// show that this group has closed, without substituting another task or attempt.
export function raceClosed(tasks: Task[], runId: string, group: Contest, winner: string) {
  return !tasks.some((row) => row.openRaceId === group.id) && group.members.every((prior) => {
    const matches = tasks.filter((row) => row.id === prior.id);
    const row = matches[0];
    return matches.length === 1 && row && row.runId === runId && row.createdAtMs === prior.created
      && row.agentId === prior.agentId && row.openRaceId === null && row.raceDispatchId == null
      && (row.id !== winner || (completed(row) && row.attemptCount === prior.attempt && row.revision === prior.revision));
  });
}
