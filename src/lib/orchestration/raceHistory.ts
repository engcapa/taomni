import type { OrchestrationTask as Task } from "./ipc";
import { completed, identifier, type RaceChoice } from "./raceSelection";

export interface RaceSelectionRecord {
  raceId: string;
  dispatchId: string;
  selectedAtMs: number;
  eventSeq: string;
  contestantCount: number;
  preservedLosingWorktreeCount: number;
}

function cursor(raw: unknown): raw is string {
  return typeof raw === "string" && /^[1-9]\d{0,18}$/.test(raw) && BigInt(raw) <= 9223372036854775807n;
}

export type RaceWinner = RaceSelectionRecord & { winnerTaskId: string };

export function raceHistory(tasks: Task[], runId: string, watermark: string): RaceWinner[] {
  if (!identifier(runId)) return [];
  return confirmed(tasks, watermark, runId).sort((a, b) => BigInt(a.eventSeq) > BigInt(b.eventSeq) ? -1 : 1);
}

// Build one index for a private subscription, without a full table scan per Run.
export function historyForSnapshot(tasks: Task[], watermark: string) {
  return new Map(confirmed(tasks, watermark).map((item) => [item.winnerTaskId, item]));
}

// Count collisions across the entire snapshot, including rows that will
// otherwise be rejected. A stale duplicate must not identify a winner.
function confirmed(tasks: Task[], watermark: string, runId?: string): RaceWinner[] {
  if (!cursor(watermark)) return [];
  const seen = new Set<string>();
  const duplicates = new Set<string>();
  function mark(kind: string, id: unknown) {
    if (!identifier(id)) return;
    const key = kind + id;
    if (seen.has(key)) duplicates.add(key);
    seen.add(key);
  }
  for (const task of tasks) {
    mark("task:", task.id);
    mark("race:", task.openRaceId);
    mark("dispatch:", task.raceDispatchId);
    mark("race:", task.raceSelection?.raceId);
    mark("dispatch:", task.raceSelection?.dispatchId);
    mark("event:", task.raceSelection?.eventSeq);
  }
  const history: RaceWinner[] = [];
  for (const task of tasks) {
    const item = task.raceSelection;
    if (!item || typeof item !== "object" || Array.isArray(item) || Object.keys(item).length !== 6
      || (runId === undefined ? !identifier(task.runId) : task.runId !== runId)
      || !identifier(task.id) || !completed(task) || task.parentTaskId != null
      || task.openRaceId !== null || task.raceDispatchId != null || task.planOnly !== false
      || !Array.isArray(task.requestedScope) || task.requestedScope.length !== 2
      || !task.requestedScope.includes("worktree:read") || !task.requestedScope.includes("worktree:write")) continue;
    const { raceId, dispatchId, selectedAtMs, eventSeq, contestantCount, preservedLosingWorktreeCount: count } = item;
    if (!identifier(raceId) || !identifier(dispatchId) || !cursor(eventSeq) || BigInt(eventSeq) > BigInt(watermark)
      || !Number.isSafeInteger(selectedAtMs) || selectedAtMs <= 0 || selectedAtMs >= 8.64e15
      || !Number.isSafeInteger(task.createdAtMs) || selectedAtMs < task.createdAtMs
      || (contestantCount !== 2 && contestantCount !== 3)
      || !Number.isSafeInteger(count) || count < 0 || count >= contestantCount
      || duplicates.has("task:" + task.id) || duplicates.has("dispatch:" + dispatchId)
      || duplicates.has("race:" + raceId) || duplicates.has("event:" + eventSeq)) continue;
    history.push({ raceId, winnerTaskId: task.id, dispatchId, selectedAtMs, eventSeq, contestantCount, preservedLosingWorktreeCount: count });
  }
  return history;
}

export function agreesWithHistory(
  tasks: Task[], runId: string, watermark: string, choice: RaceChoice, size: number,
  sequence: string | undefined, count: number | undefined,
): boolean {
  // Earlier Cores expose only the closed group. If the new projection is
  // present it is additional evidence and must agree with the direct reply.
  if (!tasks.some((task) => task.raceSelection?.raceId === choice.raceId
    || (task.id === choice.winnerTaskId && task.raceSelection !== undefined))) return true;
  return raceHistory(tasks, runId, watermark).some((item) =>
    item.raceId === choice.raceId && item.winnerTaskId === choice.winnerTaskId
    && item.dispatchId === choice.expectedDispatchId && item.eventSeq === sequence
    && item.contestantCount === size && item.preservedLosingWorktreeCount === count);
}
