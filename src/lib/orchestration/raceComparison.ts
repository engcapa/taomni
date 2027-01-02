import { invoke } from "@tauri-apps/api/core";
import { checkedCandidate, sameFiles } from "./raceCandidate";
import { checkedFiles, type RaceFile } from "./raceFiles";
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

export type BranchReview = {
  atBase: boolean;
  branchPaths: number;
  overlappingWinnerPaths: number;
};

export function eligibleBranch(base: string) {
  if (typeof base !== "string") return false;
  const name = base.replace(/^refs\/heads\//, "");
  const parts = name.split("/");
  return name.length <= 255 && parts.length <= 32 && !/^(?:refs|remotes|tags|race|taomni)\//.test(name)
    && !/^(?:HEAD|FETCH_HEAD|ORIG_HEAD|MERGE_HEAD|[0-9a-fA-F]{40}|[0-9a-fA-F]{64})$/.test(name)
    && parts.every((part) => /^[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}$/.test(part)
      && !part.includes("..") && !/(?:\.|\.lock)$/i.test(part));
}

async function read(generation: string, runId: string, target: RaceComparison, base?: string, mode: "counts" | "files" | "candidate" = "counts") {
  const files = mode !== "counts";
  const preview = mode === "candidate";
  const branch = base !== undefined;
  if (branch && !eligibleBranch(base)) throw new Error("invalid branch");
  const command = { type: files ? "inspectWinnerFiles" : "compareWinner", target, ...(branch && { againstRunBase: base }), ...(preview && { previewCommit: true }) };
  const response = await invoke<RaceComparison & {
    generation: string; runId: string; status: string; changes: RaceChanges; againstRunBase?: string; branchReview?: BranchReview; files?: unknown; candidate?: unknown;
  }>("orchestration_artifact_retirement", { request: { generation, runId, command } });
  if (!fields(response, preview ? 14 : files ? 13 : branch ? 12 : 10)
    || response.status !== (preview ? "planned" : files ? "inspected" : "compared") || response.runId !== runId || response.generation !== generation
    || response.subscriptionId !== target.subscriptionId || response.taskId !== target.taskId
    || response.dispatchId !== target.dispatchId || response.raceId !== target.raceId || response.revision !== target.revision
    || response.eventSeq !== target.eventSeq || !fields(response.changes, 6)) throw new Error("unverified");
  const { added, deleted, modified, modeOnly, typeChanged, special } = response.changes;
  const counts = [added, deleted, modified, modeOnly, typeChanged];
  if (![...counts, special].every((n) => Number.isSafeInteger(n) && n >= 0 && n <= 4096)) throw new Error("invalid counts");
  const total = counts.reduce((sum, n) => sum + n, 0);
  if (total > 4096 || special > total || special < typeChanged) throw new Error("invalid counts");
  const changes = { added, deleted, modified, modeOnly, typeChanged, special };
  if (!branch) return { changes };
  const review = response.branchReview;
  if (!review || response.againstRunBase !== base || !fields(review, 3)) throw new Error("unverified");
  const { atBase, branchPaths, overlappingWinnerPaths } = review;
  if (typeof atBase !== "boolean" || ![branchPaths, overlappingWinnerPaths].every(
    (n) => Number.isSafeInteger(n) && n >= 0 && n <= 4096,
  ) || overlappingWinnerPaths > total || (branchPaths === 0 && overlappingWinnerPaths !== 0)
    || (atBase && branchPaths !== 0)) throw new Error("invalid branch counts");
  return { changes, review: { atBase, branchPaths, overlappingWinnerPaths }, files: response.files, candidate: response.candidate };
}

export async function compareArtifact(generation: string, runId: string, target: RaceComparison): Promise<RaceChanges> {
  return (await read(generation, runId, target)).changes;
}

function matchCounts(changes: RaceChanges, prior: RaceChanges) {
  return (Object.keys(changes) as (keyof RaceChanges)[]).every((key) => changes[key] === prior[key]);
}

export async function inspectRaceFiles(
  generation: string, runId: string, target: RaceComparison, base: string, prior: RaceChanges,
) {
  const { changes, review, files } = await read(generation, runId, target, base, "files");
  if (!review?.atBase || !matchCounts(changes, prior)) throw new Error("unverified");
  return checkedFiles(files, changes);
}

export async function previewRaceCommit(
  generation: string, runId: string, target: RaceComparison, base: string, prior: RaceChanges, viewed: RaceFile[],
) {
  const { changes, review, files, candidate } = await read(generation, runId, target, base, "candidate");
  if (!review?.atBase || !matchCounts(changes, prior) || !sameFiles(checkedFiles(files, changes), viewed)) throw new Error("unverified");
  return checkedCandidate(candidate, target);
}

export async function reviewRaceBranch(
  generation: string, runId: string, target: RaceComparison, base: string, prior: RaceChanges,
): Promise<BranchReview> {
  const { changes, review } = await read(generation, runId, target, base);
  if (!review || !matchCounts(changes, prior)) {
    throw new Error("unverified");
  }
  return review;
}
