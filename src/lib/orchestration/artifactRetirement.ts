import { invoke } from "@tauri-apps/api/core";
import { fields } from "./workerOperation";

export interface ArchiveTarget {
  runId: string;
  generation: string;
}

export interface ArtifactItem {
  worktreeId: string;
  taskId: string;
  preservedAtMs: number;
  pending: boolean;
  dirty: boolean;
}

export interface ArtifactPage extends ArchiveTarget {
  status: "list";
  items: ArtifactItem[];
  more: boolean;
  archivedAtMs: number;
  contentDays: number;
  backupsChanged: false;
}

export type Decision = "remove" | "register" | "recordAbsence";
export interface ArtifactReview extends ArtifactItem, ArchiveTarget {
  status: "review";
  decision: Decision;
  reference: string;
  treeOid: string;
  repoRoot: string;
  review: string;
  expiresAtMs: number;
  backupsChanged: false;
}

type Refusal = { status: "protected" | "unverified"; worktreeId: string };
type Receipt = Pick<ArtifactReview, "worktreeId" | "reference" | "treeOid" | "review" | "backupsChanged"> & {
  operationId: string;
  status: "registered" | "removed" | "absenceRecorded";
};

const operation = "orchestration_artifact_retirement";
export const validId = (s: unknown): s is string => typeof s === "string" && /^[a-zA-Z0-9][a-zA-Z0-9._-]{0,127}$/.test(s)
  && !s.includes("..") && !/(\.lock|\.)$/i.test(s);
const time = (n: number) => Number.isSafeInteger(n) && n >= 0 && n <= 8_640_000_000_000_000;
const token = (v: string) => typeof v === "string" && /^[0-9a-f]{8}(?:-[0-9a-f]{4})-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(v);
export const safePath = (path: string) => typeof path === "string" && path.length <= 4096
  && /^(?:\/|[A-Za-z]:\\|\\\\)/.test(path)
  && !/[\u0000-\u001f\u007f-\u009f\u200b-\u200f\u2028-\u202e\u2066-\u2069\ufeff]/.test(path);
const decisionStatus = {
  register: "registered",
  recordAbsence: "absenceRecorded",
  remove: "removed",
} as const;

async function request<T>(target: ArchiveTarget, command: Record<string, unknown>) {
  const reply = await invoke<T & ArchiveTarget>(operation, { request: { ...target, command } });
  if (!reply || reply.generation !== target.generation || reply.runId !== target.runId) throw new Error();
  return reply;
}

function validItem(row: ArtifactItem) {
  return !!row && validId(row.worktreeId) && row.worktreeId.startsWith("wt-") && validId(row.worktreeId.slice(3))
    && validId(row.taskId) && time(row.preservedAtMs) && typeof row.dirty === "boolean" && typeof row.pending === "boolean";
}

export async function listArtifacts(target: ArchiveTarget, page?: ArtifactPage) {
  const after = page?.items.at(-1)?.worktreeId;
  if (page && (!fields(page, 8) || page.runId !== target.runId || page.generation !== target.generation
    || !page.more || !after || !validId(after))) throw new Error();
  const data = await request<ArtifactPage>(target, { type: "list", ...(after && { after }) });
  if (!fields(data, 8) || data.status !== "list" || !Array.isArray(data.items) || data.items.length > 10 || data.backupsChanged !== false
    || !time(data.archivedAtMs) || !Number.isInteger(data.contentDays) || data.contentDays < 30 || data.contentDays > 3650
    || typeof data.more !== "boolean" || (data.more && data.items.length !== 10)
    || (page && (page.archivedAtMs !== data.archivedAtMs || page.contentDays !== data.contentDays))) throw new Error();
  let previous = after || "";
  for (const item of data.items) {
    if (!fields(item, 5) || !validItem(item) || item.worktreeId <= previous) throw new Error();
    previous = item.worktreeId;
  }
  return data;
}

function validReview(row: ArtifactReview) {
  return fields(row, 15) && validItem(row) && row.status === "review" && Object.hasOwn(decisionStatus, row.decision)
    && typeof row.decision === "string" && row.backupsChanged === false && token(row.review)
    && time(row.expiresAtMs) && row.expiresAtMs > Date.now() && row.expiresAtMs <= Date.now() + 60_000
    && safePath(row.repoRoot) && row.reference === "refs/taomni/artifacts/" + row.taskId + "/" + row.worktreeId.slice(3)
    && typeof row.treeOid === "string" && /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(row.treeOid) && !/^0+$/.test(row.treeOid)
    && (row.decision !== "register" || !row.pending) && (row.decision !== "recordAbsence" || row.pending);
}

export async function inspectArtifact(target: ArchiveTarget, item: ArtifactItem) {
  if (!fields(item, 5) || !validItem(item)) throw new Error();
  const row = await request<ArtifactReview | Refusal>(target, { type: "inspect", worktreeId: item.worktreeId });
  if (row.worktreeId !== item.worktreeId) throw new Error();
  if (row.status === "protected" || row.status === "unverified") {
    if (!fields(row, 4)) throw new Error();
    return row.status;
  }
  if (row.status !== "review" || !validReview(row) || row.taskId !== item.taskId
    || row.preservedAtMs !== item.preservedAtMs || row.dirty !== item.dirty || row.pending !== item.pending) throw new Error();
  return row;
}

export async function dismissArtifact(target: ArchiveTarget, review: string) {
  if (!token(review)) throw new Error();
  const reply = await request<{ review: string; status: string }>(target, { type: "dismiss", review });
  if (!fields(reply, 4) || reply.status !== "dismissed" || reply.review !== review) throw new Error();
}

export async function applyRetirement(target: ArchiveTarget, row: ArtifactReview) {
  if (!validReview(row) || row.runId !== target.runId || row.generation !== target.generation) throw new Error();
  const reply = await request<Receipt>(target, {
    type: "apply", worktreeId: row.worktreeId, decision: row.decision, review: row.review, confirmed: true,
  });
  if (!fields(reply, 9) || reply.status !== decisionStatus[row.decision] || reply.review !== row.review || !token(reply.operationId)
    || reply.worktreeId !== row.worktreeId || reply.reference !== row.reference || reply.treeOid !== row.treeOid
    || reply.backupsChanged !== false) throw new Error();
  return reply.status;
}
