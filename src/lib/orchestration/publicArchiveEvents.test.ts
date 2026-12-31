import { expect, it } from "vitest";
import { debugEventCursor } from "./debugEvents";
import { publicArchive, publicCells, publicWordTable, workbookDifferences } from "./localPlan";

const operationId = "38246a7c-0958-4f4d-917e-3c5a99fd802a";
const requestId = "events-since-" + operationId;
const unlocked = { state: "unlocked", securityEpoch: 8, requiresUnlock: false, transitionPending: false };
type Snapshot = Parameters<typeof debugEventCursor>[0];
const snapshot: Snapshot = {
  generation: "g", windowLabel: "main", selectedTaskId: "t", subscriptionId: "s",
  connected: true, loading: false, error: null, watermarkSeq: "100", capabilities: ["run.plan", publicArchive],
  runs: [{ id: "r", projectId: "p", baseRef: "main", objective: "read", leadAgent: "Codex",
    policyVersion: "1", state: "active", createdAtMs: 1 }],
  tasks: [{ id: "t", title: "check", runId: "r", agentId: "Codex", branch: "b",
    state: "running", dispatchState: "active", slotHeld: true, activeDispatchId: "d", attemptCount: 1, retryFailureStreak: 0,
    requestedScope: ["worktree:read", publicArchive], revision: "6", createdAtMs: 5, updatedAtMs: 7 }],
};
const reading = { seq: "101", generation: "g", runId: "r", entityId: "d", revision: "1", eventType: "domain.session.operation",
  projection: { action: publicArchive, operationId, state: "reading" }, createdAtMs: 42 };
const ready = { ...reading, seq: "102", projection: { ...reading.projection, state: "ready" } };
const response = (...events: unknown[]) => ({ ok: true, requestId, seq: String(100 + events.length), result: { events } });
const cursor = (state: Snapshot, ...events: unknown[]) =>
  debugEventCursor(state, state, unlocked, unlocked, response(...events), requestId);

it("retains the original owner only for a contiguous bounded status batch for its active public ZIP task", () => {
  expect(cursor(snapshot, reading)).toBe("101");
  expect(cursor(snapshot, reading, ready)).toBe("102");
  expect(cursor(snapshot, reading, ready, { ...ready, seq: "103", projection: { ...ready.projection, state: "consumed" } })).toBe("103");
  const task = snapshot.tasks[0];
  for (const patch of [{ slotHeld: false }, { parentTaskId: "parent" }, { activeDispatchId: "other" }, { planOnly: true },
    { requestedScope: ["worktree:write", publicArchive] }, { requestedScope: ["worktree:read", publicArchive, publicCells] }]) {
    expect(cursor({ ...snapshot, tasks: [{ ...task, ...patch }] }, reading)).toBeUndefined();
  }
  for (const capabilities of [["run.plan", publicCells, workbookDifferences, "viewer.ownerWordTable"], [publicArchive]]) {
    expect(cursor({ ...snapshot, capabilities }, reading)).toBeUndefined();
  }
});

it("requires a full refresh for mixed, noncontinuous, redirected and untrusted ZIP events", () => {
  for (const bad of [
    { ...ready, seq: "103" }, { ...ready, revision: "2" }, { ...ready, entityId: "next" },
    { ...ready, eventType: "permission.revoked" }, { ...ready, generation: "other" },
    ...[{ state: "unknown" }, { state: "consumed" }, { entries: [] }, { memberNumbers: [1] }, { view: "publicRename" },
      { action: "archive.list" }, { action: "archive.extract" }, { action: publicWordTable }, { action: workbookDifferences }, { action: publicCells },
      { operationId: "bd3f9877-f74c-4384-ac7b-f2e0cefa7ce7" }]
      .map((patch) => ({ ...ready, projection: { ...ready.projection, ...patch } })),
  ]) expect(cursor(snapshot, reading, bad)).toBeUndefined();
});

it("drops a late receipt when subscription, Vault or window authority has moved", () => {
  const reply = response(reading);
  expect(debugEventCursor(snapshot, { ...snapshot, subscriptionId: "next" }, unlocked, unlocked, reply, requestId)).toBeUndefined();
  for (const patch of [{ transitionPending: true }, { securityEpoch: 9 }, { requiresUnlock: true }]) {
    expect(debugEventCursor(snapshot, snapshot, unlocked, { ...unlocked, ...patch }, reply, requestId)).toBeUndefined();
  }
  expect(cursor({ ...snapshot, windowLabel: "detached" }, reading)).toBeUndefined();
  expect(cursor({ ...snapshot, selectedTaskId: "other" }, reading)).toBeUndefined();
});
