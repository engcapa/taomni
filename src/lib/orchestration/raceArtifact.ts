import type { OrchestrationSubscriptionSnapshot as Snapshot, OrchestrationTask } from "./ipc";
import { historyForSnapshot, type RaceWinner } from "./raceHistory";
import { identifier } from "./raceSelection";

export interface RaceArtifactRecord {
  generation: string;
  runId: string;
  taskId: string;
  raceId: string;
  dispatchId: string;
  eventSeq: string;
  status: "complete" | "partial" | "missing" | "conflict";
}

export interface RaceArtifacts {
  generation: string;
  subscriptionId: string;
  watermark: string;
  winners: ReadonlyMap<string, RaceArtifactRecord>;
}

export function withoutRaceArtifact(task: OrchestrationTask) {
  if (!("raceArtifact" in task)) return task;
  const { raceArtifact: _, ...rest } = task;
  return rest;
}

function matches(record: RaceArtifactRecord, winner: RaceWinner, runId: string, generation: string) {
  return record.runId === runId && record.generation === generation && record.taskId === winner.winnerTaskId
    && record.raceId === winner.raceId && record.dispatchId === winner.dispatchId && record.eventSeq === winner.eventSeq;
}

// Missing metadata may be an older Core, a quarantined checkout or a
// withheld record. Only an explicit "missing" status means no registration.
export function raceArtifacts(snap: Snapshot): RaceArtifacts | null {
  const { generation, subscriptionId, watermarkSeq: watermark, tasks, capabilities } = snap;
  if (snap.windowLabel !== "main" || !identifier(generation) || typeof subscriptionId !== "string"
    || !/^sub-[a-f0-9]{32}$/.test(subscriptionId)
    || !Array.isArray(capabilities) || !capabilities.includes("run.tools") || !capabilities.includes("race.select")
    || !tasks.some((task) => task.raceArtifact)) return null;
  const runs = new Map<string, boolean>();
  for (const run of snap.runs) {
    runs.set(run.id, !runs.has(run.id) && !!run.projectId && (run.state === "active" || run.state === "settled"));
  }
  const history = historyForSnapshot(tasks, watermark);
  const winners = new Map<string, RaceArtifactRecord>();
  for (const task of tasks) {
    const item = task.raceArtifact;
    const winner = history.get(task.id);
    if (!runs.get(task.runId) || !winner || !item || typeof item !== "object" || Array.isArray(item) || Object.keys(item).length !== 7
      || !matches(item, winner, task.runId, generation)) continue;
    const { status } = item;
    if (status !== "complete" && status !== "partial" && status !== "missing" && status !== "conflict") continue;
    winners.set(task.id, {
      generation, runId: task.runId, taskId: task.id, raceId: winner.raceId,
      dispatchId: winner.dispatchId, eventSeq: winner.eventSeq, status,
    });
  }
  return winners.size ? { generation, subscriptionId, watermark, winners } : null;
}

export function artifactStatus(index: RaceArtifacts | null, winner: RaceWinner, runId: string) {
  const record = index?.winners.get(winner.winnerTaskId);
  return index && record && matches(record, winner, runId, index.generation) ? record.status : null;
}
