import { expect, it } from "vitest";
import { debugEventCursor } from "./debugEvents";
import { debugStep, headerNavigation } from "./localPlan";
import { definition, references, rename } from "./languageJob";

const operationId = "38246a7c-0958-4f4d-917e-3c5a99fd802a";
const unlocked = { state: "unlocked", securityEpoch: 8, requiresUnlock: false, transitionPending: false };
const requestId = "events-since-" + operationId;

function snapshot(action: string): Parameters<typeof debugEventCursor>[0] {
  return {
    generation: "g", windowLabel: "main", selectedTaskId: "t", subscriptionId: "s",
    connected: true, loading: false, error: null, watermarkSeq: "100",
    capabilities: ["run.plan", action, headerNavigation, "lsp.publicHeader", "lsp.publicHeaders"],
    runs: [{ id: "r", projectId: "p", baseRef: "main", objective: "read", leadAgent: "Codex",
      policyVersion: "1", state: "active", createdAtMs: 1 }],
    tasks: [{ id: "t", title: "check", runId: "r", agentId: "Codex", branch: "b",
      state: "running", dispatchState: "active", slotHeld: true, activeDispatchId: "d", attemptCount: 1, retryFailureStreak: 0,
      requestedScope: ["worktree:read", action], revision: "6", createdAtMs: 5, updatedAtMs: 7 }],
  };
}

function event(action: string, view?: string, state = "reading", seq = "101") {
  return { seq, generation: "g", runId: "r", entityId: "d", revision: "1", eventType: "domain.session.operation",
    projection: { action, operationId, state, ...(view ? { view } : {}) }, createdAtMs: 42 };
}

const cursor = (state: Parameters<typeof debugEventCursor>[0], ...events: unknown[]) =>
  debugEventCursor(state, state, unlocked, unlocked, {
    ok: true, requestId, seq: String(100 + events.length), result: { events },
  }, requestId);

it("retains only a complete marked header progress stream under a matching owner grant", () => {
  for (const action of [definition, references]) {
    for (const view of ["publicHeader", "publicHeaders"]) {
      const source = snapshot(action);
      const row = event(action, view);
      expect(cursor(source, row, event(action, view, "ready", "102"))).toBe("102");
      expect(cursor(source, event(action, view, "consumed"))).toBe("101");
      for (const grant of [action, "run.plan", "lsp." + view, headerNavigation]) {
        expect(cursor({ ...source, capabilities: source.capabilities.filter((v) => v !== grant) }, row)).toBeUndefined();
      }
    }
  }
});

it("forces the normal full refresh for missing or mixed views, extra payloads, grants and stale dispatches", () => {
  const source = snapshot(references);
  const before = event(references, "publicHeaders");
  const ready = event(references, "publicHeaders", "ready", "102");
  for (const bad of [
    event(references, "publicHeader", "ready", "102"), event(definition, "publicHeaders", "ready", "102"),
    event(references, undefined, "ready", "102"), event(references, "publicHeaders", "ready", "103"),
    { ...ready, eventType: "projection.invalidated" }, { ...ready, eventType: "permission.revoked" },
    { ...ready, entityId: "other" }, { ...ready, revision: "2" }, { ...ready, generation: "old" },
    { ...ready, projection: { ...ready.projection, text: "source" } },
  ]) expect(cursor(source, before, bad)).toBeUndefined();
  expect(cursor(source, event(references))).toBeUndefined();
  expect(cursor(source, event(references, "publicFile"))).toBeUndefined();
  expect(cursor(snapshot(rename), event(rename, "publicHeader"))).toBeUndefined();
});

it("keeps ordinary DAP receipts separate from the new marked header events", () => {
  const debug = snapshot(debugStep);
  expect(cursor(debug, event(debugStep))).toBe("101");
  expect(cursor(debug, event(debugStep, "publicHeader"))).toBeUndefined();
  expect(cursor(debug, event(references, "publicHeader"))).toBeUndefined();
  expect(cursor(snapshot(definition), event(debugStep))).toBeUndefined();
});
