// Disposable renderer fixture only. Native Git, identity and private
// destination evidence come exclusively from the hosted Core scenario.
import {
  copyReceiptDigest, isConflictSide, type ConflictSide, type ReceiptPreview, type ReceiptScope,
  type RecoveryAction, type RecoveryOwner,
} from "../../lib/orchestration/stageRecovery";
type Reconcile = Extract<RecoveryAction, { type: "reconcile" }>;
type Ordinary = Exclude<RecoveryAction, Reconcile>;
interface Proof {
  scope: ReceiptScope;
  side?: ConflictSide;
  preview?: ReceiptPreview;
  release?: () => void;
}

interface Ticket extends RecoveryOwner {
  review: string;
  worktreeId: string;
  position: number;
  format: number;
  expiresAtMs: number;
  operationId?: string;
  side?: ConflictSide;
}

const completed = new Map<string, { operationId: string; storedAtMs: number }>();
let pending: Ticket | undefined;
let proof: Proof | undefined;
const pendingIds = new Map<string, string>();
const interrupted = new Map<string, number>();
function retire() {
  proof?.release?.();
  proof = undefined;
}
export function resetStageRecovery() {
  pending = undefined;
  retire();
  pendingIds.clear();
  interrupted.clear();
  completed.clear();
}
export function interruptStageRecovery() { pending = undefined; retire(); }

const stageTexts = {
  base: "Public common paragraph.\nThe original base version.",
  ours: "Public working paragraph.\nThe current side of the index.",
  theirs: "Public alternative paragraph.\nThe incoming side of the index.",
} as const;

// Synthetic packed originals never grant an ordinary staged-copy receipt.
export function packedConflictSample(worktreeId: string, params = new URLSearchParams(location.search)) {
  return params.get("retainedPackedConflicts") === "1" && ["wt-d-05", "wt-d-07", "wt-d-08", "wt-d-10"].includes(worktreeId);
}

// Separate synthetic original: it cannot be reinterpreted as a direct
// packed or loose original even if every fixture capability is present.
export function ofsConflictSample(worktreeId: string, params = new URLSearchParams(location.search)) {
  return params.get("retainedPackedOfsConflicts") === "1" && worktreeId === "wt-d-09";
}

// Separate REF original exists only in the explicitly enabled fixture.
export function refConflictSample(worktreeId: string, params = new URLSearchParams(location.search)) {
  return params.get("retainedPackedRefConflicts") === "1" && worktreeId === "wt-d-06";
}

export function packBackedConflictSample(worktreeId: string, params = new URLSearchParams(location.search)) {
  return packedConflictSample(worktreeId, params) || ofsConflictSample(worktreeId, params) || refConflictSample(worktreeId, params);
}

export function stageFixture(owner: RecoveryOwner, action: Ordinary, side?: ConflictSide) {
  const params = new URLSearchParams(location.search);
  if (!owner.subscriptionId || params.get("stageRecovery") !== "1") throw new Error();
  const conflicts = params.get("conflictRecovery") === "1" && params.get("retainedConflicts") === "1";
  if (side !== undefined && (!conflicts || !isConflictSide(side))) throw new Error();
  const entry = (id: string) => JSON.stringify([owner.generation, owner.runId, id, side ?? "ordinary"]);
  const now = Date.now();
  if (action.type === "inspect") {
    pending = undefined;
    retire();
    const { worktreeId } = action;
    const n = Number(worktreeId.slice(-2));
    const packed = packBackedConflictSample(worktreeId, params);
    const available = !packed && (side ? [5, 9, 11].includes(n) && !(n === 9 && side === "ours") && !(n === 11 && side === "base")
      : [5, 7, 8].includes(n) && !(conflicts && n === 5));
    if (!available) return { ...owner, worktreeId, status: "unavailable" };
    const recorded = completed.get(entry(worktreeId))?.operationId ?? null;
    const stored = recorded && params.has("stageOtherCopy") ? crypto.randomUUID() : recorded;
    if (!stored && (params.get("stagePending") === "1" || interrupted.has(entry(worktreeId)))) {
      const operationId = pendingIds.get(entry(worktreeId)) ?? (params.get("copyReconciliation") === "1"
        ? crypto.randomUUID() : "d662e58d-0467-4bb5-bf7d-20a490669dcc");
      pendingIds.set(entry(worktreeId), operationId);
      return { ...owner, worktreeId, status: "uncertain", operationId };
    }
    pending = { ...owner, worktreeId, review: crypto.randomUUID(), expiresAtMs: now + 60000,
      ...(side ? { side, position: n === 9 ? 3 : n === 11 ? 2 : 1, format: n === 5 ? 4 : n === 9 ? 3 : 2 }
        : { position: n === 7 ? 2 : 1, format: n === 5 ? 4 : n === 7 ? 3 : 2 }) };
    return { ...pending, taskId: "T-" + (140 + n), dispatchId: worktreeId.slice(3),
      status: "scope", limitBytes: 8192, quarantined: true, preservedAtMs: side ? 1699999990000 : 1700000004000, stored };
  }
  const previous = pending;
  if (!previous || previous.side !== side || action.review !== previous.review || previous.generation !== owner.generation
    || previous.runId !== owner.runId || previous.subscriptionId !== owner.subscriptionId) throw new Error();
  pending = undefined;
  if (action.type === "dismiss") return { ...owner, status: "dismissed", review: previous.review };
  if (!action.confirmed || previous.worktreeId !== action.worktreeId || previous.position !== action.position
    || previous.expiresAtMs <= now) throw new Error();
  const { format, position, worktreeId, expiresAtMs } = previous;
  const key = entry(worktreeId);
  const text = side ? stageTexts[side] : "Public paragraph in the staged version.\nPreserve the separate draft.";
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
  if (params.has("stageInterrupted")) {
    pendingIds.set(key, previous.operationId);
    interrupted.set(key, now);
    throw new Error();
  }
  const receipt = { operationId: previous.operationId, storedAtMs: now };
  completed.set(key, receipt);
  if (params.get("stageLost") === "1") throw new Error();
  return { ...source, ...receipt, status: "saved", review: previous.review, sourceChanged: false };
}

// Browser-only receipt transitions. A completed example remains visible in
// the ordinary read path for the same stage, never for a different stage.
export async function receiptFixture(owner: RecoveryOwner, action: Reconcile, side?: ConflictSide) {
  const query = new URLSearchParams(location.search);
  const { decision, operationId, worktreeId } = action;
  const key = JSON.stringify([owner.generation, owner.runId, worktreeId, side ?? "ordinary"]);
  const now = Date.now();
  if (packBackedConflictSample(worktreeId, query) || !owner.subscriptionId || query.get("stageRecovery") !== "1" || query.get("copyReconciliation") !== "1"
    || (query.get("stagePending") !== "1" && !interrupted.has(key)) || pendingIds.get(key) !== operationId || completed.has(key)
    || (side && (query.get("conflictRecovery") !== "1" || query.get("retainedConflicts") !== "1"))) throw new Error();
  const source = { ...owner, operationId, worktreeId };
  if (decision.type === "inspect") {
    retire();
    pending = undefined;
    if (query.has("receiptUnproven")) return { ...source, status: "unproven", quarantined: true };
    const n = Number(worktreeId.slice(-2));
    const scope: ReceiptScope = {
      ...source, status: "receiptScope", authorizedAtMs: interrupted.get(key) ?? now - 50000,
      flushedAtMs: interrupted.get(key) ?? now - 49000,
      expiresAtMs: now + 60000, review: crypto.randomUUID(), limitBytes: 8192, quarantined: true,
      taskId: "T-" + (140 + n), dispatchId: worktreeId.slice(3), preservedAtMs: side ? 1699999990000 : 1700000004000,
      position: side ? (n === 9 ? 3 : n === 11 ? 2 : 1) : n === 7 ? 2 : 1,
      format: n === 5 ? 4 : (n === 7 || n === 9) ? 3 : 2,
    };
    proof = { scope, side };
    return { ...scope };
  }
  const current = proof;
  if (!current || current.side !== side || current.scope.subscriptionId !== owner.subscriptionId
    || current.scope.operationId !== operationId || current.scope.worktreeId !== worktreeId
    || decision.review !== (current.preview ?? current.scope).review) throw new Error();
  const { scope } = current;
  if (decision.type === "dismiss") {
    retire();
    return { ...source, status: "dismissed", review: decision.review };
  }
  if (!decision.confirmed || decision.position !== scope.position || now >= scope.expiresAtMs) throw new Error();
  const fields = {
    ...source, format: scope.format, position: scope.position, onlyStaged: scope.format === 3,
    authorizedAtMs: scope.authorizedAtMs, flushedAtMs: scope.flushedAtMs, quarantined: true as const,
  };
  if (decision.type === "review") {
    if (!decision.acknowledgeExisting || current.preview) throw new Error();
    if (query.has("receiptDelayed")) {
      await new Promise<void>((resolve) => {
        const timer = window.setTimeout(resolve, 8000);
        current.release = () => { window.clearTimeout(timer); resolve(); };
      });
    }
    if (proof !== current || query.has("receiptChanged")) throw new Error();
    const text = side ? stageTexts[side] : "Public paragraph in the staged version.\nPreserve the separate draft.";
    const preview: ReceiptPreview = {
      ...fields, text, bytes: new TextEncoder().encode(text).length, status: "receiptPreview",
      review: crypto.randomUUID(), inspection: decision.review, expiresAtMs: scope.expiresAtMs,
    };
    current.preview = preview;
    return { ...preview };
  }
  if (!current.preview || !decision.acknowledgeReceiptOnly || !decision.acknowledgePublic
    || decision.displayDigest !== await copyReceiptDigest(scope, current.preview, side)
    || proof !== current || query.has("receiptReplaced") || scope.expiresAtMs <= Date.now()) throw new Error();
  retire();
  completed.set(key, { operationId, storedAtMs: now });
  if (query.has("receiptLost")) throw new Error();
  return { ...fields, status: "registered", registeredAtMs: now, review: decision.review,
    filesChanged: false, bytes: current.preview.bytes };
}
