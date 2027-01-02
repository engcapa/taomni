import { invoke } from "@tauri-apps/api/core";
import { fields } from "./workerOperation";

export type RaceComparison = {
  subscriptionId: string;
  raceId: string;
  taskId: string;
  dispatchId: string;
  revision: string;
  eventSeq: string;
};

export type RaceChanges = {
  added: number;
  deleted: number;
  modified: number;
  modeOnly: number;
  typeChanged: number;
  special: number;
};

export async function compareArtifact(generation: string, runId: string, target: RaceComparison): Promise<RaceChanges> {
  const response = await invoke<RaceComparison & {
    generation: string; runId: string; status: string; changes: RaceChanges;
  }>("orchestration_artifact_retirement", { request: { generation, runId, command: { type: "compareWinner", target } } });
  if (!fields(response, 10) || response.status !== "compared" || response.runId !== runId || response.generation !== generation
    || response.subscriptionId !== target.subscriptionId || response.taskId !== target.taskId
    || response.dispatchId !== target.dispatchId || response.raceId !== target.raceId || response.revision !== target.revision
    || response.eventSeq !== target.eventSeq || !fields(response.changes, 6)) throw new Error("unverified");
  const { added, deleted, modified, modeOnly, typeChanged, special } = response.changes;
  const counts = [added, deleted, modified, modeOnly, typeChanged];
  if (![...counts, special].every((n) => Number.isSafeInteger(n) && n >= 0 && n <= 4096)) throw new Error("invalid counts");
  const total = counts.reduce((sum, n) => sum + n, 0);
  if (total > 4096 || special > total || special < typeChanged) throw new Error("invalid counts");
  return { added, deleted, modified, modeOnly, typeChanged, special };
}
