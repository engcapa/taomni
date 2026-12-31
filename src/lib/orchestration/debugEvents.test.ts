import { expect, it } from "vitest";
import { debugEventCursor } from "./debugEvents";
import { debugStep } from "./localPlan";

const operationId = "38246a7c-0958-4f4d-917e-3c5a99fd802a";
const unlocked = { state: "unlocked", securityEpoch: 8, requiresUnlock: false, transitionPending: false };
const requestId = "events-since-" + operationId;
const snapshot = (): Parameters<typeof debugEventCursor>[0] => ({
  generation: "g", windowLabel: "main", selectedTaskId: "t", subscriptionId: "s",
  connected: true, loading: false, error: null, watermarkSeq: "100",
  capabilities: ["run.plan", debugStep],
  runs: [{ id: "r", projectId: "p", baseRef: "main", objective: "inspect", leadAgent: "Codex",
    policyVersion: "1", state: "active", createdAtMs: 1 }],
  tasks: [{ id: "t", title: "check", runId: "r", agentId: "Codex", branch: "b",
    state: "running", dispatchState: "active", slotHeld: true, activeDispatchId: "d", attemptCount: 1, retryFailureStreak: 0,
    requestedScope: ["worktree:read", debugStep], revision: "6", createdAtMs: 5, updatedAtMs: 7 }],
});
const event = (seq = "101", state = "reading") => ({
  seq, generation: "g", runId: "r", entityId: "d", revision: "1", eventType: "domain.session.operation",
  projection: { action: debugStep, operationId, state }, createdAtMs: 42,
});
const response = (events: unknown[], seq = "101") => ({ ok: true, requestId, seq, result: { events } });
const batch = response([event(), event("102", "ready"), event("103", "consumed")], "103");

it("advances a complete receipt-only cursor without treating it as a program result", () => {
  const source = snapshot();
  expect(debugEventCursor(source, source, unlocked, unlocked, batch, requestId)).toBe("103");
  expect(source.watermarkSeq).toBe("100");
  const revoked = response([event("101", "ready"), event("102", "revoked")], "102");
  expect(debugEventCursor(source, source, unlocked, unlocked, revoked, requestId)).toBe("102");
  source.watermarkSeq = "9007199254740993";
  const large = response([event("9007199254740994", "consumed")], "9007199254740994");
  expect(debugEventCursor(source, source, unlocked, unlocked, large, requestId)).toBe("9007199254740994");
});

it("requires a full refresh for mixed, redacted, repeated, discontinuous or unrecognized events", () => {
  const source = snapshot();
  const row = event();
  const next = event("102", "ready");
  for (const bad of [
    response([]), response([row], "102"), response([row], "0101"), response([event("102")]),
    response([row, { ...next, eventType: "projection.invalidated" }], "102"),
    response([row, { ...next, eventType: "permission.revoked" }], "102"),
    response([row, { ...next, revision: "2" }], "102"),
    response([row, { ...next, projection: { ...next.projection, operationId: "081a9fbb-26e6-46f6-8025-f423c3c542f3" } }], "102"),
    response([row, row], "102"), response([row, event("102", "consumed")], "102"),
    response([row, event("102", "unrecognized")], "102"), response([row, event("103", "ready")], "103"),
    { ...batch, requestId: "different" }, { ...batch, ok: false }, { ...batch, next: "partial" },
    { ...batch, result: { ...batch.result, changed: true } },
  ]) {
    expect(debugEventCursor(source, source, unlocked, unlocked, bad, requestId)).toBeUndefined();
  }
  for (const change of [
    { generation: "other" }, { entityId: "other" }, { revision: "0" }, { runId: "other" },
    { eventType: "permission.changed" }, { projected: true }, { projection: null },
    { projection: { ...row.projection, action: "session.get" } },
    { projection: { ...row.projection, state: "scheduled" } },
    { projection: { ...row.projection, value: 17 } }, { projection: { ...row.projection, operationId: "op" } },
  ]) {
    expect(debugEventCursor(source, source, unlocked, unlocked, response([{ ...row, ...change }]), requestId)).toBeUndefined();
  }
});

it("never keeps a stale snapshot, a new vault epoch, another window or a changed grant", () => {
  const source = snapshot();
  expect(debugEventCursor(source, { ...source }, unlocked, unlocked, batch, requestId)).toBeUndefined();
  for (const change of [{ securityEpoch: 9 }, { transitionPending: true }, { requiresUnlock: true }, { state: "locked" }]) {
    expect(debugEventCursor(source, source, unlocked, { ...unlocked, ...change }, batch, requestId)).toBeUndefined();
    expect(debugEventCursor(source, source, { ...unlocked, ...change }, unlocked, batch, requestId)).toBeUndefined();
  }
  const task = source.tasks[0];
  for (const change of [
    { connected: false }, { windowLabel: "detached" }, { subscriptionId: null }, { loading: true }, { error: "read-only" },
    { selectedTaskId: "foreign" }, { capabilities: ["run.plan"] }, { capabilities: [debugStep] },
    { tasks: [{ ...task, activeDispatchId: "other" }] }, { tasks: [{ ...task, dispatchState: "stopping" }] },
    { tasks: [{ ...task, requestedScope: [debugStep, "worktree:write"] }] },
    { tasks: [task, { ...task, id: "other" }] }, { tasks: [{ ...task, planOnly: true }] }, { tasks: [{ ...task, slotHeld: false }] },
    { tasks: [{ ...task, parentTaskId: "parent" }] }, { runs: [] }, { runs: [...source.runs, ...source.runs] },
    { runs: [{ ...source.runs[0], state: "frozen" as const }] },
  ]) {
    const invalid = { ...source, ...change };
    expect(debugEventCursor(invalid, invalid, unlocked, unlocked, batch, requestId)).toBeUndefined();
  }
});

it("keeps the HBase group owner for its own state receipts and refreshes for a changed boundary", () => {
  const action = "hbase.get_flags";
  const source = snapshot();
  source.capabilities = ["run.plan", action];
  source.tasks[0].requestedScope = ["worktree:read", action];
  const row = (seq: string, state: string) => ({ ...event(seq), projection: { operationId, action, state } });
  const read = row("101", "reading");
  const ready = row("102", "ready");
  const report = response([read, ready, row("103", "consumed")], "103");
  const cursor = (value: ReturnType<typeof response>) =>
    debugEventCursor(source, source, unlocked, unlocked, value, requestId);
  expect(cursor(report)).toBe("103");
  expect(cursor(response([read, row("102", "cancelling"), row("103", "unconfirmed")], "103"))).toBe("103");
  for (const changed of [
    { ...ready, entityId: "another" }, { ...ready, runId: "other" }, { ...ready, revision: "2" },
    { ...ready, projection: { ...ready.projection, action: "hbase.get" } },
    { ...ready, projection: { ...ready.projection, action: debugStep } },
    { ...ready, projection: { ...ready.projection, flags: [] } },
    { ...ready, projection: { ...ready.projection, operationId: "4" + operationId.slice(1) } },
  ]) expect(cursor(response([read, changed], "102"))).toBeUndefined();
  source.tasks[0].requestedScope.push("delegate.task");
  expect(cursor(report)).toBeUndefined();
  source.tasks[0].requestedScope.pop();
  source.capabilities = ["run.plan", "hbase.flag"];
  expect(cursor(report)).toBeUndefined();
  source.capabilities.push(action);
  source.tasks[0].parentTaskId = "parent";
  expect(cursor(report)).toBeUndefined();
});

it("keeps the versioned object owner for its own state receipts and refreshes for a changed boundary", () => {
  const action = "storage.read_paths";
  const source = snapshot();
  source.capabilities = ["run.plan", "storage.paths"];
  source.tasks[0].requestedScope = ["worktree:read", action];
  const row = (seq: string, state: string) => ({ ...event(seq), projection: { operationId, action, state } });
  const read = row("101", "reading");
  const ready = row("102", "ready");
  const report = response([read, ready, row("103", "consumed")], "103");
  const cursor = (value: ReturnType<typeof response>) =>
    debugEventCursor(source, source, unlocked, unlocked, value, requestId);
  expect(cursor(report)).toBe("103");
  expect(cursor(response([read, row("102", "cancelling"), row("103", "unconfirmed")], "103"))).toBe("103");
  for (const changed of [
    { ...ready, entityId: "another" }, { ...ready, runId: "other" }, { ...ready, revision: "2" },
    { ...ready, projection: { ...ready.projection, action: "storage.read_fields" } },
    { ...ready, projection: { ...ready.projection, action: debugStep } },
    { ...ready, projection: { ...ready.projection, values: [] } },
    { ...ready, projection: { ...ready.projection, operationId: "4" + operationId.slice(1) } },
  ]) expect(cursor(response([read, changed], "102"))).toBeUndefined();
  source.tasks[0].requestedScope.push("delegate.task");
  expect(cursor(report)).toBeUndefined();
  source.tasks[0].requestedScope.pop();
  source.capabilities = ["run.plan", "storage.fields"];
  expect(cursor(report)).toBeUndefined();
  source.capabilities.push("storage.paths");
  source.tasks[0].parentTaskId = "parent";
  expect(cursor(report)).toBeUndefined();
});

it("keeps the score owner for exact progress only and refuses foreign state, projections, gaps and regrants", () => {
  const action = "redis.read_public_scores";
  const source = snapshot();
  source.capabilities = ["run.plan", "redis.publicScores"];
  source.tasks[0].requestedScope = ["worktree:read", action];
  const item = (seq: string, state: string) => ({ ...event(seq), projection: { operationId, action, state } });
  const begin = item("101", "reading");
  const ready = item("102", "ready");
  const report = response([begin, ready, item("103", "consumed")], "103");
  const cursor = (value: ReturnType<typeof response>) => debugEventCursor(source, source, unlocked, unlocked, value, requestId);
  expect(cursor(report)).toBe("103");
  expect(cursor(response([begin, ready, item("103", "revoked")], "103"))).toBe("103");
  expect(cursor(response([begin, item("102", "cancelling"), item("103", "unconfirmed")], "103"))).toBe("103");
  expect(debugEventCursor(source, { ...source, subscriptionId: "replacement" }, unlocked, unlocked, report, requestId)).toBeUndefined();
  for (const other of [
    { ...ready, seq: "104" }, { ...ready, revision: "2" }, { ...ready, generation: "other" },
    { ...ready, entityId: "other" }, { ...ready, eventType: "domain.permission" },
    { ...ready, projection: { ...ready.projection, scores: [] } },
    { ...ready, projection: { ...ready.projection, action: "redis.check_set_members" } },
    { ...ready, projection: { ...ready.projection, operationId: "7" + operationId.slice(1) } },
  ]) expect(cursor(response([begin, other], "102"))).toBeUndefined();
  source.tasks[0].requestedScope.push("worktree:write");
  expect(cursor(report)).toBeUndefined();
  source.tasks[0].requestedScope.pop();
  source.capabilities = ["run.plan", "redis.setMembers"];
  expect(cursor(report)).toBeUndefined();
});
