// Browser-only owner rehearsal. No consumer exists here, so an acknowledgment
// must never be synthesized even when a pending delivery ID is known.
import {
  handoffDecision, handoffSelection, isReadIssue, type HandoffCode, type HandoffField, type HandoffItem,
  type HandoffPreview, type HandoffPurpose,
} from "../../lib/orchestration/taskHandoff";
import { portableSelection, type TransferPreview } from "../../lib/orchestration/portableHandoff";
import { portableExample, portableFixture } from "./orchestrationPortableHandoff";
import type { OrchestrationResponse, OrchestrationSubscriptionSnapshot } from "../../lib/orchestration/ipc";
import type { DatabaseRecord } from "../../lib/orchestration/databaseSession";
import type { StubState } from "./orchestrationSeed";

const issuedReads = new WeakMap<object, { original: DatabaseRecord; seen: boolean; newer?: DatabaseRecord }>();

export function handoffHistory(args: Record<string, unknown>, state: { generation: string }) {
  const query = new URLSearchParams(window.location.search);
  const fixture = query.get("fleetFixture");
  if (fixture !== "read-handoff" && fixture !== "mysql-read-handoff" && fixture !== "mariadb-read-handoff") return;
  const { generation, taskId, dispatchId, command } = args.request as {
    generation: string; taskId: string; dispatchId: string; command: { type: string };
  };
  if (generation !== state.generation || taskId !== "T-145" || dispatchId !== "disp-145" || command.type !== "history") return;
  const issued = issuedReads.get(state);
  const items: DatabaseRecord[] = [];
  if (issued) {
    const row = { ...issued.original };
    if (query.get("handoffRead") === "category") row.state = row.state === "route" ? "permissions" : "route";
    if (query.get("handoffRead") === "newer" && issued.seen) {
      const now = Date.now();
      issued.newer ??= { ...row, operationId: "e9719053-1122-493f-be92-ed290de03df9",
        startedAtMs: now - 1500, updatedAtMs: now - 500, expiresAtMs: now + 45000, state: "revoked" };
      items.push(issued.newer);
    }
    items.push(row);
    issued.seen = true;
  }
  return { generation, taskId, dispatchId, status: "history", items };
}

const mariaOwners = new WeakMap<object, string>();

function omittedMode() {
  const query = new URLSearchParams(location.search);
  return query.get("fleetFixture") === "portable-handoff" ? query.get("inspectOmitted") : null;
}

// Independent historical snapshot only. No pending handoff or command can
// create this acknowledgment. The failed first attempt has a later retry.
function historicalSettlement(snapshot: OrchestrationSubscriptionSnapshot, query: URLSearchParams) {
  const scenario = query.get("settled");
  const outcome = scenario === "failed" || scenario === "cancelled" ? scenario : "succeeded";
  const handoffId = "ho-" + "f".repeat(32);
  const deliveryId = "del-" + "c".repeat(32);
  const recipient = "T-147";
  const now = Date.now();
  snapshot.windowLabel = "main";
  snapshot.subscriptionId = "sub-" + crypto.randomUUID().replaceAll("-", "");
  snapshot.watermarkSeq = "120";
  snapshot.tasks = snapshot.tasks.map((task) => {
    if (task.id === recipient) return { ...task, revision: "7", attemptCount: outcome === "failed" ? 2 : 1,
      updatedAtMs: now - 1000, handoffTarget: false, state: outcome === "cancelled" ? "cancelled" : "completed" };
    if (task.id !== "T-145") return task;
    const receivedAtMs = task.createdAtMs + 120000;
    return { ...task, requestedScope: ["worktree:read", "db.postgres.describe"],
      handoff: { handoffId, deliveryId, recipient, fields: ["readIssue"], omittedCount: 0,
        sourceTaskId: task.id, deliveryState: "injected" },
      ...(scenario === "unknown" ? {} : { handoffSettlement: {
        generation: snapshot.generation, runId: task.runId, sourceTaskId: task.id,
        handoffId, deliveryId, recipient, field: "readIssue", outcome, attempt: 1,
        receivedAtMs, settledAtMs: receivedAtMs + 2000, receivedSeq: "70",
        settledSeq: scenario === "conflict" ? "69" : "80",
      } }),
    };
  });
}

export function subscribeOmittedHandoff(snapshot: OrchestrationSubscriptionSnapshot) {
  const query = new URLSearchParams(location.search);
  if (query.get("fleetFixture") === "handoff-outcome") return historicalSettlement(snapshot, query);
  const mode = omittedMode();
  if (mode !== "on" && mode !== "denied") return;
  snapshot.windowLabel = "main";
  snapshot.subscriptionId = "sub-" + crypto.randomUUID().replaceAll("-", "");
  snapshot.capabilities = [...(snapshot.capabilities ?? []), "handoff.omitted"];
}

export function subscribeReadHandoff(state: Pick<StubState, "tasks" | "fixtureApplied">, fixture: string | null, subscriptionId: string) {
  if (fixture === "portable-handoff") return portableFixture(state);
  const mismatched = fixture === "read-handoff-mismatch";
  if ((!mismatched && fixture !== "read-handoff" && fixture !== "mysql-read-handoff" && fixture !== "mariadb-read-handoff") || state.fixtureApplied === fixture) return;
  const mysql = fixture === "mysql-read-handoff";
  const maria = fixture === "mariadb-read-handoff";
  if (maria) mariaOwners.set(state, subscriptionId);
  state.fixtureApplied = fixture;
  state.tasks = state.tasks.map((task) => task.id === "T-145" ? {
    ...task, state: "running", dispatchState: "active", slotHeld: true,
    requestedScope: ["worktree:read", maria ? "db.mariadb.describe" : mysql ? "db.mysql.describe" : "db.postgres.describe"],
    // A contradictory subscription after reopening, with no receiver.
    ...(mismatched && { handoff: {
      sourceTaskId: task.id, recipient: "T-147", fields: ["mysqlReadIssue"],
      deliveryState: "pending", handoffId: "ho-" + "b".repeat(32), deliveryId: "del-" + "d".repeat(32),
    } }),
    summary: maria ? "Example MariaDB column check for an independent worker."
      : mysql ? "Example MySQL column check for an independent worker."
      : "Example PostgreSQL column check for an independent worker.",
  } : task);
}

export type StubHandoff = {
  preview: TransferPreview;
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
  if (cmd === "handoff.omitted") {
    if (omittedMode() !== "on" || s.fixtureApplied !== "portable-handoff") return fail;
    const entry = s.handoffs.find((item) => item.preview.handoffId === params.handoffId);
    if (!entry || entry.deliveryState !== "awaiting_confirmation" || !("earlier" in entry.preview)) return fail;
    const { selection, handoffId, sourceTaskId, previewHash, targetThread, expiresAtMs, omittedRanges } = entry.preview;
    const source = s.tasks.find((task) => task.id === sourceTaskId);
    const row = omittedRanges.find((item) => item.itemId === params.itemId);
    if (!source || source.handoff?.handoffId !== handoffId || source.handoff.deliveryState !== "awaiting_confirmation" ||
      expiresAtMs <= Date.now() || !selection.portable.includeRecent || row?.reason !== "budget_exceeded") return fail;
    const current = portableSelection(source, target, "review", [], selection.portable);
    const expected = { handoffId, previewHash, runId: selection.runId, sourceTaskId,
      sourceRevision: selection.sourceRevision, targetThread, itemId: row.itemId };
    if (!current || !matches(current, selection) || !matches(params, expected)) return fail;
    const reviewSent = 33 - Number(row.itemId.slice("recent".length));
    return success({ ...expected, reviewSent, originalBytes: row.originalBytes, expiresAtMs });
  }
  if (cmd === "handoff.prepare") {
    const source = s.tasks.find((task) => task.id === params.sourceTaskId);
    if (!source || !Array.isArray(params.fields)) return fail;
    if ("portable" in params) {
      if (s.fixtureApplied !== "portable-handoff") return fail;
      const choice = portableSelection(source, target, params.purpose as HandoffPurpose, params.fields, params.portable);
      if (!choice || !matches(params, choice)) return fail;
      const preview = portableExample(choice, token, !!source.requestedScope?.includes("worktree:write"));
      for (const prior of s.handoffs) {
        if (prior.preview.sourceTaskId === source.id && prior.deliveryState === "awaiting_confirmation") {
          prior.deliveryState = "rejected";
        }
      }
      s.handoffs.push({ preview: structuredClone(preview), deliveryState: "awaiting_confirmation" });
      source.handoff = { recipient: target.id, fields: preview.selectedItems.map((item) => item.itemId),
        omittedCount: preview.omittedRanges.length, deliveryState: preview.deliveryState,
        handoffId: preview.handoffId, sourceTaskId: source.id };
      return success(preview);
    }
    const selection = handoffSelection(source, target, params.purpose as HandoffPurpose, params.fields as HandoffField[]);
    if (!selection) return fail;
    const owner = selection.fields.includes("mariadbReadIssue") ? mariaOwners.get(s) : undefined;
    if (!matches(params, owner ? { ...selection, sourceSubscriptionId: owner } : selection)) return fail;
    const now = Date.now();
    const diagnostic = selection.fields.find(isReadIssue);
    if (diagnostic === "readIssue" && s.fixtureApplied !== "read-handoff") return fail;
    if (diagnostic === "mysqlReadIssue" && s.fixtureApplied !== "mysql-read-handoff") return fail;
    if (diagnostic === "mariadbReadIssue" && (!owner || s.fixtureApplied !== "mariadb-read-handoff")) return fail;
    const examples: Record<HandoffField, HandoffCode> = {
      readIssue: "postgresRoute",
      mysqlReadIssue: "mysqlPermissions",
      mariadbReadIssue: "mariadbRoute",
      operation: s.fixtureApplied === "portable-handoff" && source.runId === "run-checkout-2"
        ? source.requestedScope?.includes("worktree:write") ? "workspaceChange" : "workspaceRead"
        : source.id === "T-145" ? "database" : "other",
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
    if (preview.sourceRead) {
      const { operationId, dispatchId, startedAtMs, finishedAtMs } = preview.sourceRead;
      issuedReads.set(s, { seen: false, original: {
        operationId, dispatchId, startedAtMs, updatedAtMs: finishedAtMs, expiresAtMs: preview.expiresAtMs,
        state: diagnostic === "mysqlReadIssue" ? "permissions" : "route",
      } });
    }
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
  const decision = handoffDecision(preview, params.deliveryMode);
  const owner = preview.selection.fields.includes("mariadbReadIssue") ? mariaOwners.get(s) : undefined;
  const source = s.tasks.find((task) => task.id === preview.sourceTaskId);
  if (!source?.handoff || source.handoff.handoffId !== preview.handoffId || preview.expiresAtMs <= Date.now() ||
    !matches(params, owner ? { ...decision, sourceSubscriptionId: owner } : decision) || target.agentId !== preview.targetAgent) return fail;
  const selection = "earlier" in preview
    ? portableSelection(source, target, preview.selection.purpose, preview.selection.fields, preview.selection.portable)
    : handoffSelection(source, target, preview.selection.purpose, preview.selection.fields);
  if (!selection || !matches(selection, preview.selection) ||
    (preview.sourceRead && (preview.sourceRead.dispatchId !== source.activeDispatchId || issuedReads.get(s)?.newer))) return fail;
  const deliveryState = params.deliveryMode === "native" ? "pending" : "rejected";
  const deliveryId = deliveryState === "pending" ? "del-" + token : "";
  entry.deliveryState = deliveryState;
  const conflict = new URLSearchParams(location.search).get("handoffWithdrawal");
  if (deliveryState === "rejected" && (conflict === "rejected" || conflict === "awaiting_confirmation")) {
    // No mail is sent. The simulated list contradicts a lost withdrawal reply.
    source.handoff = { ...source.handoff, deliveryId: "del-" + token, deliveryState: conflict };
    return fail;
  }
  source.handoff = { ...source.handoff, deliveryId: deliveryId || null, deliveryState };
  return success({ handoffId: preview.handoffId, deliveryId, deliveryState });
}
