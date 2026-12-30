// Disposable renderer fixture only. Native Git, identity and private
// destination evidence come exclusively from the hosted Core scenario.
import type { RecoveryAction, RecoveryOwner } from "../../lib/orchestration/stageRecovery";

interface Ticket extends RecoveryOwner {
  review: string;
  worktreeId: string;
  position: number;
  format: number;
  expiresAtMs: number;
  operationId?: string;
}

const completed = new Map<string, { operationId: string; storedAtMs: number }>();
let pending: Ticket | undefined;
export function resetStageRecovery() {
  pending = undefined;
  completed.clear();
}
export function interruptStageRecovery() { pending = undefined; }

export function stageFixture(owner: RecoveryOwner, action: RecoveryAction) {
  const params = new URLSearchParams(location.search);
  if (!owner.subscriptionId || params.get("stageRecovery") !== "1") throw new Error();
  const now = Date.now();
  if (action.type === "inspect") {
    pending = undefined;
    const { worktreeId } = action;
    const n = Number(worktreeId.slice(-2));
    if (![5, 7, 8].includes(n)) return { ...owner, worktreeId, status: "unavailable" };
    const stored = completed.get(owner.generation + worktreeId)?.operationId ?? null;
    if (params.get("stagePending") === "1") return { ...owner, worktreeId, status: "uncertain",
      operationId: "d662e58d-0467-4bb5-bf7d-20a490669dcc" };
    pending = { ...owner, worktreeId, review: crypto.randomUUID(), expiresAtMs: now + 60000,
      position: n === 7 ? 2 : 1, format: n === 5 ? 4 : n === 7 ? 3 : 2 };
    return { ...pending, taskId: "T-" + (140 + n), dispatchId: worktreeId.slice(3),
      status: "scope", limitBytes: 8192, quarantined: true, preservedAtMs: 1700000004000, stored };
  }
  const previous = pending;
  if (!previous || action.review !== previous.review || previous.generation !== owner.generation
    || previous.runId !== owner.runId || previous.subscriptionId !== owner.subscriptionId) throw new Error();
  pending = undefined;
  if (action.type === "dismiss") return { ...owner, status: "dismissed", review: previous.review };
  if (!action.confirmed || previous.worktreeId !== action.worktreeId || previous.position !== action.position
    || previous.expiresAtMs <= now) throw new Error();
  const { format, position, worktreeId, expiresAtMs } = previous;
  const key = owner.generation + worktreeId;
  const text = "Public paragraph in the staged version.\nPreserve the separate draft.";
  const source = { ...owner, position, format, worktreeId, onlyStaged: format === 3,
    quarantined: true, bytes: new TextEncoder().encode(text).length };
  if (action.type === "review") {
    if (previous.operationId || params.get("stageChanged") === "1") throw new Error();
    const saved = completed.get(key);
    const operationId = saved?.operationId ?? crypto.randomUUID();
    const review = saved ? null : crypto.randomUUID();
    if (review) pending = { ...previous, review, operationId };
    return { ...source, status: saved ? "opened" : "preview", inspection: action.review, operationId, expiresAtMs,
      review, storedAtMs: saved?.storedAtMs ?? null, text };
  }
  if (!action.acknowledgePrivateCopy || !action.acknowledgePublic || !previous.operationId
    || action.operationId !== previous.operationId || completed.has(key)) throw new Error();
  const receipt = { operationId: previous.operationId, storedAtMs: now };
  completed.set(key, receipt);
  if (params.get("stageLost") === "1") throw new Error();
  return { ...source, ...receipt, status: "saved", review: previous.review, sourceChanged: false };
}
