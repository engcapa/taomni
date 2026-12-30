import { expect, it } from "vitest";
import { debugEventCursor } from "./debugEvents";
import { publicDirectory, publicProfile, publicProfiles, publicWordTable } from "./localPlan";

type Current = Parameters<typeof debugEventCursor>[0];
const original: Current = {
  connected: true, loading: false, error: null, generation: "g",
  selectedTaskId: "worker", windowLabel: "main", watermarkSeq: "9", subscriptionId: "owner",
  capabilities: ["run.plan", publicDirectory],
  tasks: [{ id: "worker", title: "Discover", runId: "r", agentId: "Codex", branch: "main",
    state: "running", dispatchState: "active", slotHeld: true, activeDispatchId: "current", attemptCount: 1, retryFailureStreak: 0,
    requestedScope: ["worktree:read", publicDirectory], revision: "3", createdAtMs: 1, updatedAtMs: 1 }],
  runs: [{ id: "r", projectId: "p", baseRef: "main", objective: "select", leadAgent: "Codex", policyVersion: "1",
    state: "active", createdAtMs: 1 }],
};
const operationId = "4f237714-c702-4a7b-8c5c-85cde7d4e476";
const unlocked = { state: "unlocked", transitionPending: false, requiresUnlock: false, securityEpoch: 1 };
const reading = { seq: "10", revision: "2", createdAtMs: 1, generation: "g", entityId: "current", runId: "r",
  eventType: "domain.session.operation", projection: { operationId, action: publicDirectory, state: "reading" } };
const ready = { ...reading, seq: "11", projection: { ...reading.projection, state: "ready" } };
const consumed = { ...reading, seq: "12", projection: { ...reading.projection, state: "consumed" } };
const requestId = "events-since-" + operationId;
function cursor(events: unknown[], prior = original, latest = prior, security = unlocked) {
  return debugEventCursor(prior, latest, unlocked, security,
    { ok: true, requestId, seq: String(events.length + 9), result: { events } }, requestId);
}

it("preserves the directory owner for exact operation states while page history stays private", () => {
  expect(cursor([reading, ready])).toBe("11");
  expect(cursor([reading, ready, consumed])).toBe("12");
  expect(cursor([reading, ready, { ...consumed, projection: { ...consumed.projection, state: "revoked" } }])).toBe("12");
  expect(cursor([reading, ready, { ...ready, seq: "12" }])).toBeUndefined();
});

it("rejects mixed profile modes, page metadata, discontinuities and unrelated event sources", () => {
  for (const change of [
    { generation: "other" }, { seq: "13" }, { revision: "3" }, { entityId: "other" },
    { runId: "other" }, { eventType: "permission.revoked" },
    ...[{ action: publicProfile }, { action: publicProfiles }, { action: publicWordTable },
      { operationId: "95a7bb70-ccf3-4ba3-9276-1c61dd9c16d3" }, { state: "listed" },
      { state: "consumed" }, { pagesReleased: 1 }, { purpose: "docs" }, { view: "publicDevelopmentDirectory" }]
      .map((value) => ({ projection: { ...ready.projection, ...value } })),
  ]) expect(cursor([reading, { ...ready, ...change }])).toBeUndefined();
});

it("cannot carry a directory review across an owner, permission, Vault or active slot change", () => {
  for (const patch of [
    { selectedTaskId: "other" }, { windowLabel: "detached" }, { connected: false }, { loading: true },
    { capabilities: ["run.plan", publicProfile, publicProfiles] }, { tasks: [...original.tasks, ...original.tasks] },
    { runs: [...original.runs, ...original.runs] }, { tasks: [{ ...original.tasks[0], slotHeld: false }] },
  ]) expect(cursor([reading], { ...original, ...patch })).toBeUndefined();
  expect(cursor([reading], original, { ...original, subscriptionId: "new" })).toBeUndefined();
  expect(cursor([reading], original, original, { ...unlocked, transitionPending: true })).toBeUndefined();
  expect(cursor([reading], original, original, { ...unlocked, securityEpoch: 2 })).toBeUndefined();
});
