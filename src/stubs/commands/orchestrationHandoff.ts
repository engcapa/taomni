// Browser-only owner rehearsal. No consumer exists here, so an acknowledgment
// must never be synthesized even when a pending delivery ID is known.
import {
  handoffDecision, handoffSelection, isReadIssue, type HandoffCode, type HandoffField, type HandoffItem,
  type HandoffPreview, type HandoffPurpose,
} from "../../lib/orchestration/taskHandoff";
import type { OrchestrationResponse } from "../../lib/orchestration/ipc";
import type { StubState } from "./orchestrationSeed";

export function subscribeReadHandoff(state: Pick<StubState, "tasks" | "fixtureApplied">, fixture: string | null) {
  const mismatched = fixture === "read-handoff-mismatch";
  if ((!mismatched && fixture !== "read-handoff" && fixture !== "mysql-read-handoff") || state.fixtureApplied === fixture) return;
  const mysql = fixture === "mysql-read-handoff";
  state.fixtureApplied = fixture;
  state.tasks = state.tasks.map((task) => task.id === "T-145" ? {
    ...task, state: "running", dispatchState: "active", slotHeld: true,
    requestedScope: ["worktree:read", mysql ? "db.mysql.describe" : "db.postgres.describe"],
    // A contradictory subscription after reopening, with no receiver.
    ...(mismatched && { handoff: {
      sourceTaskId: task.id, recipient: "T-147", fields: ["mysqlReadIssue"],
      deliveryState: "pending", handoffId: "ho-" + "b".repeat(32), deliveryId: "del-" + "d".repeat(32),
    } }),
    summary: mysql ? "Example MySQL column check for an independent worker."
      : "Example PostgreSQL column check for an independent worker.",
  } : task);
}

export type StubHandoff = {
  preview: HandoffPreview;
  deliveryState: "awaiting_confirmation" | "pending" | "rejected";
};

function matches(input: Record<string, unknown>, expected: Record<string, unknown>) {
  return Object.keys(input).length === Object.keys(expected).length &&
    Object.entries(expected).every(([name, item]) => JSON.stringify(item) === JSON.stringify(input[name]));
}

export function handoffFixture(s: StubState, cmd: string, params: Record<string, unknown>, requestId: string):
  OrchestrationResponse<unknown> {
  const fail = { ok: false, requestId, error: { code: "PREVIEW_STALE", retryable: false, messageKey: "orch.error.previewStale" } };
  const success = (result: unknown) => ({ ok: true, requestId, seq: String(s.seq), result });
  const token = s.seq.toString(16).padStart(32, "0");
  const target = s.tasks.find((task) => task.id === params.targetThread);
  if (!target || !s.runs.some((run) => run.id === params.runId && run.state === "active")) return fail;
  if (cmd === "handoff.prepare") {
    const source = s.tasks.find((task) => task.id === params.sourceTaskId);
    if (!source || !Array.isArray(params.fields)) return fail;
    const selection = handoffSelection(source, target, params.purpose as HandoffPurpose, params.fields as HandoffField[]);
    if (!selection || !matches(params, selection)) return fail;
    const now = Date.now();
    const diagnostic = selection.fields.find(isReadIssue);
    if (diagnostic === "readIssue" && s.fixtureApplied !== "read-handoff") return fail;
    if (diagnostic === "mysqlReadIssue" && s.fixtureApplied !== "mysql-read-handoff") return fail;
    const examples: Record<HandoffField, HandoffCode> = {
      readIssue: "postgresRoute",
      mysqlReadIssue: "mysqlPermissions",
      operation: source.id === "T-145" ? "database" : "other",
      errorCategory: source.failureReason ? "uncertain" : "noneRecorded",
      durationBucket: "oneToTenMinutes",
      taskState: source.state,
    };
    if (new URLSearchParams(location.search).has("handoffFactDrift")) examples.operation = "connection";
    const selectedItems: HandoffItem[] = selection.fields.map((itemId) => ({
      itemId, kind: isReadIssue(itemId) ? "read_receipt" : "task_fact", content: examples[itemId], label: "internal", priority: 1,
    }));
    const preview: HandoffPreview = {
      handoffId: "ho-" + token, selection, targetThread: target.id, targetAgent: target.agentId,
      sourceRevision: Number(source.revision), sourceTaskId: source.id, previewHash: token.repeat(2),
      budgetBytes: 256, totalBytes: selectedItems.reduce((sum, row) => sum + row.content.length, 0),
      omittedRanges: [], selectedItems, deliveryState: "awaiting_confirmation", expiresAtMs: now + (diagnostic ? 75_000 : 120_000),
      ...(diagnostic ? { sourceRead: {
        operationId: "ba7e8d7a-5cb1-4a61-b6b3-3bd119daf080", dispatchId: source.activeDispatchId!,
        startedAtMs: now - 15_000, finishedAtMs: now - 5_000,
      } } : {}),
    };
    for (const prior of s.handoffs) {
      if (prior.preview.sourceTaskId === source.id && prior.deliveryState === "awaiting_confirmation") {
        prior.deliveryState = "rejected";
      }
    }
    s.handoffs.push({ preview: structuredClone(preview), deliveryState: "awaiting_confirmation" });
    source.handoff = { recipient: target.id, fields: selection.fields, deliveryState: preview.deliveryState,
      handoffId: preview.handoffId, sourceTaskId: source.id };
    return success(preview);
  }
  if (cmd !== "handoff.confirm" || (params.deliveryMode !== "native" && params.deliveryMode !== "revoke")) return fail;
  const entry = s.handoffs.find((item) => item.preview.handoffId === params.handoffId);
  if (!entry || entry.deliveryState !== "awaiting_confirmation") return fail;
  const { preview } = entry;
  const source = s.tasks.find((task) => task.id === preview.sourceTaskId);
  if (!source?.handoff || source.handoff.handoffId !== preview.handoffId || preview.expiresAtMs <= Date.now() ||
    !matches(params, handoffDecision(preview, params.deliveryMode)) || target.agentId !== preview.targetAgent) return fail;
  const selection = handoffSelection(source, target, preview.selection.purpose, preview.selection.fields);
  if (!selection || !matches(selection, preview.selection) ||
    (preview.sourceRead && preview.sourceRead.dispatchId !== source.activeDispatchId)) return fail;
  const deliveryState = params.deliveryMode === "native" ? "pending" : "rejected";
  const deliveryId = deliveryState === "pending" ? "del-" + token : "";
  entry.deliveryState = deliveryState;
  source.handoff = { ...source.handoff, deliveryId, deliveryState };
  return success({ handoffId: preview.handoffId, deliveryId, deliveryState });
}
