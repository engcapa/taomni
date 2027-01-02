import type { OrchestrationTask as Task, OrchestrationSubscriptionSnapshot as Snapshot } from "./ipc";
import { handoffRecipientIdentity, handoffSourceFields, isReadIssue } from "./taskHandoff";

// Only the receiving attempt and its disposition are useful to the reader.
// Bind them to the exact acknowledged handoff before discarding the wire data.
export interface HandoffSettlement {
  attempt: number;
  outcome: "succeeded" | "failed" | "cancelled";
  receivedAtMs: number;
  settledAtMs: number;
}

const keys = ["generation", "runId", "sourceTaskId", "handoffId", "deliveryId", "recipient", "field",
  "attempt", "outcome", "receivedAtMs", "settledAtMs", "receivedSeq", "settledSeq"];

function sequence(value: unknown): value is string {
  return typeof value === "string" && /^[1-9]\d{0,18}$/.test(value) && BigInt(value) <= 9223372036854775807n;
}

function time(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value > 0 && value <= 8640000000000000;
}

function checked(source: Task, target: Task, snapshot: Snapshot, now: number): HandoffSettlement | null {
  const summary = source.handoff;
  const raw = "handoffSettlement" in source ? source.handoffSettlement : null;
  if (!summary || !raw || typeof raw !== "object" || Array.isArray(raw) || Object.keys(raw).length !== keys.length ||
    !keys.every((key) => Object.prototype.hasOwnProperty.call(raw, key))) return null;
  const row = raw as Record<string, unknown>;
  if (!snapshot.generation || row.generation !== snapshot.generation || row.runId !== source.runId ||
    row.sourceTaskId !== source.id || summary.sourceTaskId !== source.id || summary.deliveryState !== "injected" ||
    summary.recipient !== target.id || row.recipient !== target.id || !handoffRecipientIdentity(source, target) ||
    typeof summary.handoffId !== "string" || !/^ho-[a-f0-9]{32}$/.test(summary.handoffId) || row.handoffId !== summary.handoffId ||
    typeof summary.deliveryId !== "string" || !/^del-[a-f0-9]{32}$/.test(summary.deliveryId) || row.deliveryId !== summary.deliveryId ||
    summary.omittedCount !== 0 || !Array.isArray(summary.fields)) return null;
  const allowed = handoffSourceFields(source);
  const selected = allowed.filter((field) => summary.fields.includes(field));
  if (selected.length !== summary.fields.length || !selected.every((field, i) => summary.fields[i] === field) ||
    !selected.some((field) => isReadIssue(field) && field === row.field)) return null;

  const { attempt, outcome, receivedAtMs, settledAtMs, receivedSeq, settledSeq } = row;
  if (!sequence(receivedSeq) || !sequence(settledSeq) || !sequence(snapshot.watermarkSeq) ||
    BigInt(receivedSeq) >= BigInt(settledSeq) || BigInt(settledSeq) > BigInt(snapshot.watermarkSeq) ||
    !time(receivedAtMs) || !time(settledAtMs) || !time(target.createdAtMs) || !time(source.createdAtMs) ||
    !time(target.updatedAtMs) || receivedAtMs < Math.max(target.createdAtMs, source.createdAtMs) ||
    settledAtMs < receivedAtMs || settledAtMs > target.updatedAtMs || target.updatedAtMs > now ||
    typeof attempt !== "number" || !Number.isSafeInteger(attempt) || attempt <= 0 ||
    !Number.isSafeInteger(target.attemptCount) || attempt > target.attemptCount ||
    (outcome !== "succeeded" && outcome !== "failed" && outcome !== "cancelled")) return null;
  // A newer attempt may have a different outcome. Never substitute its task state.
  if (attempt === target.attemptCount &&
    (target.activeDispatchId || target.state !== (outcome === "succeeded" ? "completed" : outcome))) return null;
  return { attempt, outcome, receivedAtMs, settledAtMs };
}

export function handoffSettlements(snapshot: Snapshot, now: number): ReadonlyMap<string, HandoffSettlement> {
  const records = new Map<string, HandoffSettlement>();
  const tasks = new Map<string, Task | null>();
  const runs = new Map<string, boolean>();
  for (const run of snapshot.runs) runs.set(run.id, !runs.has(run.id) && !!run.projectId && run.state === "active");
  for (const task of snapshot.tasks) tasks.set(task.id, tasks.has(task.id) ? null : task);
  for (const source of tasks.values()) {
    if (!source?.handoff || !runs.get(source.runId) || !("handoffSettlement" in source)) continue;
    const target = tasks.get(source.handoff.recipient);
    const value = target && checked(source, target, snapshot, now);
    if (value) records.set(source.id, value);
  }
  return records;
}
