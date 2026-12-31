import { expect, it } from "vitest";
import { debugEventCursor } from "./debugEvents";
import { canApproveLocal, localCapabilities, publicDirectory, selectedDirectory } from "./localPlan";
import { planScope, type RunPlan } from "./runPlan";

const operationId = "5eb46a7c-0958-4f4d-917e-3c5a99fd802a";
const requestId = "events-since-" + operationId;
const unlocked = { state: "unlocked", securityEpoch: 3, requiresUnlock: false, transitionPending: false };
type Snapshot = Parameters<typeof debugEventCursor>[0];
const snapshot: Snapshot = {
  generation: "g", windowLabel: "main", selectedTaskId: "t", subscriptionId: "sub-main",
  connected: true, loading: false, error: null, watermarkSeq: "10", capabilities: ["run.plan", selectedDirectory],
  runs: [{ id: "r", projectId: "p", baseRef: "main", objective: "review names", leadAgent: "Codex",
    policyVersion: "1", state: "active", createdAtMs: 1 }],
  tasks: [{ id: "t", title: "review names", runId: "r", agentId: "Codex", branch: "b",
    state: "running", dispatchState: "active", slotHeld: true, activeDispatchId: "d", attemptCount: 1, retryFailureStreak: 0,
    requestedScope: ["worktree:read", selectedDirectory], revision: "4", createdAtMs: 1, updatedAtMs: 3 }],
};
const reading = { seq: "11", generation: "g", runId: "r", entityId: "d", revision: "3",
  eventType: "domain.session.operation", projection: { action: selectedDirectory, operationId, state: "reading" }, createdAtMs: 42 };
const ready = { ...reading, seq: "12", projection: { ...reading.projection, state: "ready" } };
const response = (...events: unknown[]) => ({ ok: true, requestId, seq: String(10 + events.length), result: { events } });
const cursor = (state: Snapshot, ...events: unknown[]) =>
  debugEventCursor(state, state, unlocked, unlocked, response(...events), requestId);

it("creates a single plan only with a main-window backend capability and never through the existing list grant", () => {
  const settings = { maxConcurrentSlots: 2, activeSlots: 1, selectedDirectory: true };
  const raw = ["run.plan", publicDirectory, selectedDirectory];
  const ctx = { windowLabel: "main", ptyPresets: [], acpV2Peer: null, capabilities: localCapabilities(raw, "main", settings) };
  const plan: RunPlan = { objective: "Review public names", projectId: "sample", baseRef: "main",
    leadAgent: "Codex", workspaceAction: selectedDirectory };
  expect(ctx.capabilities).toEqual(["run.plan", selectedDirectory]);
  expect(planScope(plan, ctx)).toEqual(["worktree:read", selectedDirectory]);
  expect(localCapabilities(raw, "main", { ...settings, selectedDirectory: false })).toEqual(["run.plan"]);
  expect(localCapabilities(raw, "other", settings)).toEqual(["run.plan"]);
  expect(planScope(plan, { ...ctx, capabilities: ["run.plan", "fs.list", "fs.stat", publicDirectory] })).toBeNull();
  expect(planScope(plan, { ...ctx, windowLabel: "other" })).toBeNull();
  for (const extra of [
    { allowWrite: true }, { leadAgent: "builtin-llm" }, { requestModel: true }, { requestDocumentEdit: true },
    { requestDirectory: true }, { requestBranches: true }, { requestFileStat: true }, { noteAction: "notes.read" as const },
    { requestMysql: true }, { workspaceAction: publicDirectory },
    { continuationOf: { runId: "other", createdAtMs: 1, generation: "g" } },
  ] as const) expect(planScope({ ...plan, ...extra }, ctx)).toBeNull();
  const task = snapshot.tasks[0];
  for (const requestedScope of [["worktree:read", "fs.list"], ["worktree:read", selectedDirectory, "fs.list"],
    [selectedDirectory, selectedDirectory], ["worktree:write", selectedDirectory]]) {
    expect(canApproveLocal({ ...task, requestedScope }, ctx.capabilities, selectedDirectory)).toBe(false);
  }
  expect(canApproveLocal(task, ctx.capabilities, selectedDirectory)).toBe(true);
});

it("keeps a live owner only for contiguous name-free status events on its original subscription", () => {
  expect(cursor(snapshot, reading)).toBe("11");
  expect(cursor(snapshot, reading, ready)).toBe("12");
  for (const state of ["consumed", "revoked", "expired"]) {
    expect(cursor(snapshot, reading, ready, { ...ready, seq: "13", projection: { ...ready.projection, state } })).toBe("13");
  }
  const cancelling = { ...ready, projection: { ...ready.projection, state: "cancelling" } };
  expect(cursor(snapshot, reading, cancelling, { ...ready, seq: "13",
    projection: { ...cancelling.projection, state: "cancelled" } })).toBe("13");
});

it("refreshes on any other grant, unknown event, gap, extra payload, stale epoch or original task change", () => {
  for (const bad of [
    { ...ready, seq: "13" }, { ...ready, revision: "2" }, { ...ready, entityId: "next" },
    { ...ready, eventType: "permission.revoked" }, { ...ready, generation: "other" },
    ...[{ state: "unknown" }, { state: "consumed" }, { names: [] }, { path: "." }, { view: "publicHeader" },
      { action: "fs.list" }, { action: publicDirectory }, { operationId: "bd3f9877-f74c-4384-ac7b-f2e0cefa7ce7" }]
      .map((patch) => ({ ...ready, projection: { ...ready.projection, ...patch } })),
  ]) expect(cursor(snapshot, reading, bad)).toBeUndefined();
  expect(debugEventCursor(snapshot, { ...snapshot, subscriptionId: "new" }, unlocked, unlocked, response(reading), requestId)).toBeUndefined();
  expect(debugEventCursor(snapshot, snapshot, unlocked, { ...unlocked, securityEpoch: 4 }, response(reading), requestId)).toBeUndefined();
  expect(cursor({ ...snapshot, windowLabel: "detached" }, reading)).toBeUndefined();
  for (const patch of [{ slotHeld: false }, { parentTaskId: "parent" }, { activeDispatchId: "other" }, { planOnly: true },
    { requestedScope: ["worktree:write", selectedDirectory] }, { requestedScope: ["worktree:read", selectedDirectory, "fs.list"] }]) {
    expect(cursor({ ...snapshot, tasks: [{ ...snapshot.tasks[0], ...patch }] }, reading)).toBeUndefined();
  }
});
