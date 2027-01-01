import type { DiffAnnotation } from "../../stores/orchestrationStore";
import type { OrchestrationResponse, OrchestrationSubscriptionSnapshot, OrchestrationTask } from "./ipc";
import { singleResult } from "./singleResult";

export type Review = NonNullable<OrchestrationTask["review"]>;
export type ReviewNote = DiffAnnotation & { revision?: string; side?: string };
export type Line = Review["lines"][number];
export type Range = { startLine: number; endLine: number };

// The compatibility defaults for older snapshots cannot establish either
// the issuing window or a fresh list of annotations.
export function reviewCapabilities(snapshot: OrchestrationSubscriptionSnapshot, grants = snapshot.capabilities ?? []) {
  return snapshot.windowLabel === "main" && Array.isArray(snapshot.annotations)
    ? grants : grants.filter((grant) => grant !== "diff.reanchor");
}

function blob(value: unknown, base = false) {
  return typeof value === "string" && /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(value)
    && (base || /[^0]/.test(value));
}

function validRange(start: number, end: number) {
  return Number.isSafeInteger(start) && start > 0 && Number.isSafeInteger(end) && end >= start;
}

export function canResolveOutdated(note: ReviewNote, review: Review) {
  return note.status === "outdated" && !!note.id && !!note.taskId && !!review.id && !!note.snapshotId
    && note.snapshotId !== review.id && typeof note.revision === "string"
    && /^[1-9][0-9]{0,18}$/.test(note.revision) && BigInt(note.revision) < 9223372036854775807n;
}

export function sameFile(note: ReviewNote, review: Review) {
  return !!note.filePath && !!review.path && (note.filePath === review.path || note.filePath === review.oldPath);
}

export function canReanchor(note: ReviewNote, review: Review) {
  return canResolveOutdated(note, review) && sameFile(note, review) && note.side === "modified"
    && blob(note.baseBlob, true) && blob(note.reviewedBlob)
    && blob(review.baseBlob, true) && blob(review.reviewedBlob)
    && validRange(note.startLine, note.endLine) && typeof note.originalSnippet === "string"
    && note.originalSnippet.split("\n").length === note.endLine - note.startLine + 1
    && typeof note.body === "string" && !!note.body.trim() && new TextEncoder().encode(note.body).length <= 8192;
}

// A deletion can share its line number with an addition. Only a single
// modified-side row is usable, regardless of whether its text is unique.
export function targetLines(review: Review): Line[] {
  const rows: Line[] = [];
  for (const row of review.lines) {
    if (row.kind === "del") continue;
    if (row.line !== rows.length + 1 || !["add", "ctx"].includes(row.kind)
      || typeof row.text !== "string" || row.text.includes("\n")) return [];
    rows.push(row);
  }
  return rows;
}

export function excerpt(rows: Line[], range: Range): string | null {
  if (!validRange(range.startLine, range.endLine)) return null;
  const selected = rows.slice(range.startLine - 1, range.endLine);
  return selected.length === range.endLine - range.startLine + 1
    ? selected.map((row) => row.text).join("\n") : null;
}

export function reviewChange(generation: string, note: ReviewNote, review: Review, range?: Range) {
  if (!generation || !canResolveOutdated(note, review)) return null;
  const { id, taskId, snapshotId, revision } = note;
  if (!range) return {
    command: "review.resolve", params: { generation, taskId, id, snapshotId, revision, currentSnapshotId: review.id },
  };
  if (!canReanchor(note, review) || excerpt(targetLines(review), range) === null) return null;
  const draftId = crypto.randomUUID();
  return {
    command: "review.annotate", draftId,
    params: {
      generation, taskId, id: draftId, snapshotId: review.id, filePath: review.path,
      baseBlob: review.baseBlob, reviewedBlob: review.reviewedBlob, startLine: range.startLine, endLine: range.endLine,
      reanchor: {
        id, snapshotId, revision, filePath: note.filePath, baseBlob: note.baseBlob,
        reviewedBlob: note.reviewedBlob, startLine: note.startLine, endLine: note.endLine, body: note.body,
      },
    },
  };
}

export function acceptedReview(reply: OrchestrationResponse<{ taskId: string }>, id: string, taskId: string) {
  return singleResult(reply, id) && reply.result?.taskId === taskId && Object.keys(reply.result).length === 1;
}

export function reviewedChange(notes: ReviewNote[], note: ReviewNote, review: Review, draftId?: string, range?: Range) {
  if (!canResolveOutdated(note, review)) return false;
  const old = notes.filter((item) => item.id === note.id);
  const previous = old[0];
  if (old.length !== 1 || previous.status !== "resolved" || previous.snapshotId !== note.snapshotId
    || previous.taskId !== note.taskId || previous.filePath !== note.filePath || previous.body !== note.body
    || previous.startLine !== note.startLine || previous.endLine !== note.endLine || previous.side !== note.side
    || previous.baseBlob !== note.baseBlob || previous.reviewedBlob !== note.reviewedBlob
    || !note.revision || previous.revision !== String(BigInt(note.revision) + 1n)) return false;
  if (!range) return !draftId;
  const added = notes.filter((item) => item.id === draftId);
  const draft = added[0];
  return !!draftId && added.length === 1 && draft.status === "draft" && draft.revision === "1"
    && draft.taskId === note.taskId && draft.snapshotId === review.id && draft.filePath === review.path
    && draft.baseBlob === review.baseBlob && draft.reviewedBlob === review.reviewedBlob
    && draft.side === "modified" && draft.body === note.body
    && draft.startLine === range.startLine && draft.endLine === range.endLine;
}
