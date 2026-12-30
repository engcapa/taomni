import { expect, it } from "vitest";
import { debugEventCursor } from "./debugEvents";
import { headerNavigation, headerRename } from "./localPlan";
import { references, rename } from "./languageJob";

const operationId = "38246a7c-0958-4f4d-917e-3c5a99fd802a";
const unlocked = { state: "unlocked", securityEpoch: 8, requiresUnlock: false, transitionPending: false };
const requestId = "events-since-" + operationId;
type Snapshot = Parameters<typeof debugEventCursor>[0];
const snapshot: Snapshot = {
  generation: "g", windowLabel: "main", selectedTaskId: "t", subscriptionId: "s",
  connected: true, loading: false, error: null, watermarkSeq: "100",
  capabilities: ["run.plan", rename, headerRename],
  runs: [{ id: "r", projectId: "p", baseRef: "main", objective: "read", leadAgent: "Codex",
    policyVersion: "1", state: "active", createdAtMs: 1 }],
  tasks: [{ id: "t", title: "check", runId: "r", agentId: "Codex", branch: "b",
    state: "running", dispatchState: "active", slotHeld: true, activeDispatchId: "d", attemptCount: 1, retryFailureStreak: 0,
    requestedScope: ["worktree:read", rename], revision: "6", createdAtMs: 5, updatedAtMs: 7 }],
};
const reading = { seq: "101", generation: "g", runId: "r", entityId: "d", revision: "1", eventType: "domain.session.operation",
  projection: { action: rename, operationId, state: "reading", view: "publicRename" }, createdAtMs: 42 };
const ready = { ...reading, seq: "102", projection: { ...reading.projection, state: "ready" } };
const cursor = (state: Snapshot, ...events: unknown[]) =>
  debugEventCursor(state, state, unlocked, unlocked, {
    ok: true, requestId, seq: String(100 + events.length), result: { events },
  }, requestId);

it("preserves one owner subscription only across a complete rename receipt series", () => {
  expect(cursor(snapshot, reading, ready)).toBe("102");
  expect(cursor(snapshot, reading, ready, { ...ready, seq: "103", projection: { ...ready.projection, state: "consumed" } })).toBe("103");
  for (const remove of [rename, "run.plan", headerRename]) {
    const capabilities = [...snapshot.capabilities.filter((v) => v !== remove), headerNavigation, "lsp.publicHeaders"];
    expect(cursor({ ...snapshot, capabilities }, reading)).toBeUndefined();
  }
  for (const bad of [{ slotHeld: false }, { activeDispatchId: "other" }, { requestedScope: [rename, "worktree:write"] }]) {
    expect(cursor({ ...snapshot, tasks: [{ ...snapshot.tasks[0], ...bad }] }, reading)).toBeUndefined();
  }
});

it("refreshes for ordinary previews, borrowed views, extra content, inconsistent epochs and mixed event kinds", () => {
  const { view, ...ordinary } = reading.projection;
  expect(view).toBe("publicRename");
  expect(cursor(snapshot, { ...reading, projection: ordinary })).toBeUndefined();
  for (const patch of [{ view: "publicHeaders" }, { action: references }, { text: "x" }, { state: "consumed" },
    { operationId: "7b6beea7-7ea8-4174-904a-f6644d9fc61a" }]) {
    expect(cursor(snapshot, reading, { ...ready, projection: { ...ready.projection, ...patch } })).toBeUndefined();
  }
  for (const patch of [{ generation: "older" }, { runId: "other" }, { seq: "103" }, { revision: "2" },
    { eventType: "permission.revoked" }, { eventType: "domain.unknown" }]) {
    expect(cursor(snapshot, reading, { ...ready, ...patch })).toBeUndefined();
  }
  const response = { ok: true, requestId, seq: "101", result: { events: [reading] } };
  expect(debugEventCursor(snapshot, { ...snapshot }, unlocked, unlocked, response, requestId)).toBeUndefined();
  expect(debugEventCursor(snapshot, snapshot, unlocked, { ...unlocked, securityEpoch: 9 }, response, requestId)).toBeUndefined();
});
