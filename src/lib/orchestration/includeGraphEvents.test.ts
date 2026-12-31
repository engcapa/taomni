import { expect, it } from "vitest";
import { debugEventCursor } from "./debugEvents";
import { canApproveLocal, includeGraph, localCapabilities, selectedDirectory } from "./localPlan";
import { planScope, type RunPlan } from "./runPlan";

const operationId = "eda5c469-4c43-469c-9e26-75af8ee518dc";
const id = "events-since-" + operationId;
const vault = { state: "unlocked", securityEpoch: 5, requiresUnlock: false, transitionPending: false };
type Workspace = Parameters<typeof debugEventCursor>[0];
const workspace: Workspace = {
  generation: "g", windowLabel: "main", selectedTaskId: "target", subscriptionId: "main",
  connected: true, loading: false, error: null, watermarkSeq: "17", capabilities: ["run.plan", includeGraph],
  runs: [{ id: "r", projectId: "p", baseRef: "main", objective: "dependencies", leadAgent: "Codex",
    policyVersion: "1", state: "active", createdAtMs: 1 }],
  tasks: [{ id: "target", title: "dependencies", runId: "r", agentId: "Codex", branch: "b",
    state: "running", dispatchState: "active", slotHeld: true, activeDispatchId: "d", attemptCount: 1, retryFailureStreak: 0,
    requestedScope: ["worktree:read", includeGraph], revision: "3", createdAtMs: 1, updatedAtMs: 3 }],
};
const reading = { seq: "18", generation: "g", runId: "r", entityId: "d", revision: "5",
  eventType: "domain.session.operation", projection: { action: includeGraph, operationId, state: "reading" }, createdAtMs: 42 };
const ready = { ...reading, seq: "19", projection: { ...reading.projection, state: "ready" } };
const result = (...events: unknown[]) => ({ ok: true, requestId: id, seq: String(17 + events.length), result: { events } });
const events = (state: Workspace, ...items: unknown[]) => debugEventCursor(state, state, vault, vault, result(...items), id);

it("keeps project dependency planning separate from general filesystem and clangd permissions", () => {
  const settings = { maxConcurrentSlots: 2, activeSlots: 1, includeGraph: true };
  const raw = ["run.plan", includeGraph, selectedDirectory];
  const context = { windowLabel: "main", capabilities: localCapabilities(raw, "main", settings), ptyPresets: [], acpV2Peer: null };
  const plan: RunPlan = { objective: "dependencies", projectId: "sample", baseRef: "main",
    leadAgent: "Codex", workspaceAction: includeGraph };
  expect(context.capabilities).toEqual(["run.plan", includeGraph]);
  expect(localCapabilities(raw, "external", settings)).toEqual(["run.plan"]);
  expect(localCapabilities(raw, "main", { ...settings, includeGraph: false })).toEqual(["run.plan"]);
  expect(planScope(plan, context)).toEqual(["worktree:read", includeGraph]);
  expect(planScope(plan, { ...context, capabilities: ["run.plan", "lsp.references", "fs.list", selectedDirectory] })).toBeNull();
  for (const change of [{ allowWrite: true }, { requestBranches: true }, { requestDirectory: true },
    { requestModel: true }, { requestFileStat: true }, { requestDocumentEdit: true }, { leadAgent: "builtin-llm" },
    { continuationOf: { runId: "older", createdAtMs: 2, generation: "g" } }] as const) {
    expect(planScope({ ...plan, ...change }, context)).toBeNull();
  }
  const task = workspace.tasks[0];
  expect(canApproveLocal(task, context.capabilities, includeGraph)).toBe(true);
  for (const requestedScope of [["worktree:write", includeGraph], ["worktree:read", selectedDirectory],
    ["worktree:read", includeGraph, "lsp.references"], [includeGraph, includeGraph]]) {
    expect(canApproveLocal({ ...task, requestedScope }, context.capabilities, includeGraph)).toBe(false);
  }
});

it("preserves the original subscription only for contiguous operation states with no topology", () => {
  expect(events(workspace, reading, ready)).toBe("19");
  for (const state of ["consumed", "revoked", "expired"]) {
    expect(events(workspace, reading, ready, { ...ready, seq: "20", projection: { ...ready.projection, state } })).toBe("20");
  }
  const stopping = { ...ready, projection: { ...ready.projection, state: "cancelling" } };
  expect(events(workspace, reading, stopping,
    { ...stopping, seq: "20", projection: { ...stopping.projection, state: "cancelled" } })).toBe("20");
});

it("refreshes after owner, generation, ordering or authority changes and rejects mixed batches", () => {
  for (const bad of [
    { ...ready, seq: "20" }, { ...ready, eventType: "permission.revoked" }, { ...ready, generation: "h" },
    { ...ready, revision: "3" }, { ...ready, entityId: "other" }, { ...ready, runId: "other" },
    ...[{ state: "unknown" }, { state: "consumed" }, { action: selectedDirectory }, { action: "lsp.definition" },
      { view: "publicHeader" }, { links: [] }, { path: "file.cpp" }, { operationId: "0e8d9724-0c4d-4c9b-bd9b-071eac35af1d" }]
      .map((item) => ({ ...ready, projection: { ...ready.projection, ...item } })),
  ]) expect(events(workspace, reading, bad)).toBeUndefined();
  expect(events({ ...workspace, capabilities: [selectedDirectory] }, reading)).toBeUndefined();
  expect(events({ ...workspace, tasks: [...workspace.tasks, ...workspace.tasks] }, reading)).toBeUndefined();
  expect(debugEventCursor(workspace, { ...workspace, subscriptionId: "new" }, vault, vault, result(reading), id)).toBeUndefined();
  expect(debugEventCursor(workspace, workspace, vault, { ...vault, securityEpoch: 6 }, result(reading), id)).toBeUndefined();
});
