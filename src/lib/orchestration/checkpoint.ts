import { fields, time, uuid } from "./workerOperation";

interface Reference {
  refName: string;
  treeOid: string;
}
export interface CheckpointTarget {
  threadId: string;
  turnId: string;
}
export interface QuotaReview extends CheckpointTarget, Reference {
  status: "quotaReview";
  quota: number;
  repoQuota: number;
  review: string;
  expiresAtMs: number;
  candidates: (Reference & { createdAtMs: number })[];
}
export interface Checkpoint extends CheckpointTarget, Reference {
  completeness: "partial" | "complete";
  includedFiles: number;
  skippedFiles: string[];
  prunedRefs: string[];
}

function segment(value: string) {
  return typeof value === "string" && /^[A-Za-z0-9][A-Za-z0-9._-]{0,127}$/.test(value)
    && !value.includes("..") && !/\.$|\.lock$/i.test(value);
}

function tree(id: string) {
  return typeof id === "string" && /^(?:[a-f0-9]{40}|[a-f0-9]{64})$/.test(id) && !/^0+$/.test(id);
}

function matches(data: Reference & CheckpointTarget, target: CheckpointTarget) {
  return data.threadId === target.threadId && data.turnId === target.turnId && tree(data.treeOid)
    && segment(target.threadId) && !target.threadId.toLowerCase().startsWith("artifacts-") && segment(target.turnId)
    && data.refName === "refs/taomni/checkpoints/" + target.threadId + "/" + target.turnId;
}

export function quotaReview(data: QuotaReview, target: CheckpointTarget): boolean {
  const prefix = "refs/taomni/checkpoints/" + target.threadId + "/";
  return fields(data, 10) && data.status === "quotaReview" && matches(data, target) && uuid(data.review)
    && time(data.expiresAtMs) && data.expiresAtMs > Date.now() && data.expiresAtMs <= Date.now() + 60000
    && data.quota === 50 && data.repoQuota === 500 && Array.isArray(data.candidates)
    && data.candidates.length > 0 && data.candidates.length <= 16 && data.candidates.every((row, index) =>
      fields(row, 3) && typeof row.refName === "string" && row.refName.startsWith(prefix)
      && segment(row.refName.slice(prefix.length)) && row.refName !== data.refName
      && tree(row.treeOid) && row.treeOid.length === data.treeOid.length && time(row.createdAtMs)
      && (!index || row.createdAtMs >= data.candidates[index - 1].createdAtMs))
    && new Set(data.candidates.map((row) => row.refName)).size === data.candidates.length;
}

export function validCapture(data: Checkpoint, target: CheckpointTarget, approved?: QuotaReview) {
  const old = approved?.candidates.map((row) => row.refName) ?? [];
  return fields(data, 8) && matches(data, target) && (!approved || approved.treeOid === data.treeOid)
    && Number.isSafeInteger(data.includedFiles) && data.includedFiles >= 0
    && Array.isArray(data.skippedFiles) && data.skippedFiles.every((entry) => typeof entry === "string")
    && data.completeness === (data.skippedFiles.length === 0 ? "complete" : "partial")
    && Array.isArray(data.prunedRefs) && data.prunedRefs.length === old.length
    && data.prunedRefs.every((name, i) => old[i] === name);
}

export function captureError(key?: string) {
  if (key === "orch.error.checkpointChanged") return "orchestration.checkpointChanged";
  if (key === "orch.error.checkpointProtected") return "orchestration.checkpointProtected";
  if (key === "orch.error.checkpointInvalid") return "orchestration.checkpointInvalid";
  return "orchestration.checkpointUnknown";
}
