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
  items: readonly ArtifactItem[];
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

// The renderer must keep a review on the page where it was issued. The
// command accepts only the identifiers. Core independently verifies its seal,
// the actual checkout removal time and the current Git object.
type Slot = { ticket?: ArtifactReview };
const pages = new WeakMap<ArtifactPage, Slot>();
const lifetime = 60_000;
const day = 86_400_000;

function sameOwner(target: ArchiveTarget, reply: ArchiveTarget) {
  return reply.runId === target.runId && reply.generation === target.generation;
}

async function request<T>({ runId, generation }: ArchiveTarget, command: Record<string, unknown>) {
  if (!validId(runId) || typeof generation !== "string" || !generation) throw new Error();
  const reply = await invoke<T & ArchiveTarget>(operation, { request: { runId, generation, command } });
  if (!reply || !sameOwner({ runId, generation }, reply)) throw new Error();
  return reply;
}

function validItem(row: ArtifactItem) {
  return !!row && validId(row.worktreeId) && row.worktreeId.startsWith("wt-") && validId(row.worktreeId.slice(3))
    && validId(row.taskId) && time(row.preservedAtMs) && typeof row.dirty === "boolean" && typeof row.pending === "boolean";
}

function checkPage(target: ArchiveTarget, data: ArtifactPage, after = "") {
  if (!fields(data, 8) || !sameOwner(target, data) || data.status !== "list"
    || !Array.isArray(data.items) || data.items.length > 10 || data.backupsChanged !== false
    || !time(data.archivedAtMs) || data.archivedAtMs > Date.now()
    || !Number.isInteger(data.contentDays) || data.contentDays < 30 || data.contentDays > 3650
    || typeof data.more !== "boolean" || (data.more && data.items.length !== 10)) throw new Error();
  let previous = after;
  for (const item of data.items) {
    if (!fields(item, 5) || !validItem(item) || item.worktreeId <= previous) throw new Error();
    previous = item.worktreeId;
  }
}

function slotFor(target: ArchiveTarget, page: ArtifactPage) {
  const slot = pages.get(page);
  if (!slot || !sameOwner(target, page)) throw new Error();
  return slot;
}

export async function listArtifacts(target: ArchiveTarget, page?: ArtifactPage): Promise<ArtifactPage> {
  if (page) {
    if (slotFor(target, page).ticket || !page.more) throw new Error();
    pages.delete(page);
  }
  const after = page?.items.at(-1)?.worktreeId;
  const data = await request<ArtifactPage>(target, { type: "list", ...(after && { after }) });
  checkPage(target, data, after);
  if (page && (page.archivedAtMs !== data.archivedAtMs || page.contentDays !== data.contentDays)) throw new Error();
  const items = data.items.map((item) => Object.freeze({ ...item }));
  const result = Object.freeze({ ...data, items: Object.freeze(items) });
  pages.set(result, {});
  return result;
}

function validReview(row: ArtifactReview, page: ArtifactPage, item: ArtifactItem) {
  // A delayed IPC reply cannot make an early decision eligible. The checkout
  // was removed no earlier than preservation. Its actual timestamp is private.
  const now = Date.now();
  const issued = row.expiresAtMs - lifetime;
  const cutoff = issued - page.contentDays * day;
  return fields(row, 15) && validItem(row) && sameOwner(page, row) && row.status === "review"
    && row.worktreeId === item.worktreeId && row.taskId === item.taskId && row.dirty === item.dirty
    && row.pending === item.pending && row.preservedAtMs === item.preservedAtMs
    && typeof row.decision === "string" && Object.hasOwn(decisionStatus, row.decision)
    && row.backupsChanged === false && token(row.review)
    && time(row.expiresAtMs) && row.expiresAtMs > now && issued <= now
    && Math.max(page.archivedAtMs, row.preservedAtMs) <= cutoff
    && safePath(row.repoRoot) && row.reference === "refs/taomni/artifacts/" + row.taskId + "/" + row.worktreeId.slice(3)
    && typeof row.treeOid === "string" && /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(row.treeOid) && !/^0+$/.test(row.treeOid)
    && (row.decision !== "register" || !row.pending) && (row.decision !== "recordAbsence" || row.pending);
}

export async function inspectArtifact(target: ArchiveTarget, item: ArtifactItem, page: ArtifactPage) {
  slotFor(target, page);
  if (!page.items.includes(item)) throw new Error();
  // Core replaces the old ticket even if the next inspection fails. A late
  // response cannot overwrite a new choice or restore a retired page.
  const slot: Slot = {};
  pages.set(page, slot);
  const row = await request<ArtifactReview | Refusal>(target, { type: "inspect", worktreeId: item.worktreeId });
  if (slotFor(target, page) !== slot || row.worktreeId !== item.worktreeId) throw new Error();
  if (row.status === "protected" || row.status === "unverified") {
    if (!fields(row, 4)) throw new Error();
    return row.status;
  }
  if (row.status !== "review" || !validReview(row, page, item)) throw new Error();
  slot.ticket = Object.freeze({ ...row });
  return slot.ticket;
}

export async function dismissArtifact(target: ArchiveTarget, row: ArtifactReview, page: ArtifactPage) {
  const slot = slotFor(target, page);
  // Only the original review can be withdrawn, including after its deadline.
  if (slot.ticket !== row || !row) throw new Error();
  delete slot.ticket;
  const reply = await request<{ review: string; status: string }>(target, { type: "dismiss", review: row.review });
  if (!fields(reply, 4) || reply.status !== "dismissed" || reply.review !== row.review) throw new Error();
}

export async function applyRetirement(target: ArchiveTarget, row: ArtifactReview, page: ArtifactPage, item: ArtifactItem) {
  const slot = slotFor(target, page);
  if (slot.ticket !== row || !page.items.includes(item) || !validReview(row, page, item)) throw new Error();
  // An unknown outcome still consumes this decision. Reopen the inventory
  // before considering registration, deletion or recording an absence.
  pages.delete(page);
  const reply = await request<Receipt>(target, {
    type: "apply", worktreeId: row.worktreeId, decision: row.decision, review: row.review, confirmed: true,
  });
  if (!fields(reply, 9) || reply.status !== decisionStatus[row.decision] || reply.review !== row.review || !token(reply.operationId)
    || reply.worktreeId !== row.worktreeId || reply.reference !== row.reference || reply.treeOid !== row.treeOid
    || reply.backupsChanged !== false) throw new Error();
  return reply.status;
}
