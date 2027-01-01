import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useOrchestrationStore as fleet } from "./orchestrationStore";
import { useVaultStore as vault } from "./vaultStore";
import { branchPlanOwner } from "./branchPlanOwner";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const required = ["worktree:read", "git.list_branches"];
const capabilities = ["run.approve", "run.plan", "git.list_branches"];
const run = { id: "run", leadAgent: "Codex", projectId: "/safe", baseRef: "main", objective: "A question",
  state: "active" as const, createdAtMs: 41, policyVersion: "v1" };
const task = { id: "task", runId: run.id, title: "Read", agentId: run.leadAgent, branch: "topic", state: "ready" as const,
  planOnly: true, attemptCount: 0, retryFailureStreak: 0, createdAtMs: 42, updatedAtMs: 42, revision: "1", requestedScope: required };
const snap = { tasks: [task], runs: [run], capabilities, windowLabel: "main", generation: "profile", subscriptionId: "sub",
  watermarkSeq: "41", approvals: [], questions: [], settings: { maxConcurrentSlots: 4, activeSlots: 0 } };
const receipt = { runId: run.id, decision: "approve", affectedTasks: 1, branchListApproved: true };
const approve = (scope = required) => fleet.getState().approvePlan(run.id, "approve", run.projectId, run.baseRef, scope);
const approvals = () => invoke.mock.calls.filter(([, args]) => args?.request?.command === "run.approve");
const reply = (requestId: string) => ({ requestId, ok: true, seq: "42", result: receipt, next: "observe_run" });

function deferred() {
  let resolve!: (response: unknown) => void;
  const promise = new Promise((done) => { resolve = done; });
  invoke.mockReturnValueOnce(promise);
  return resolve;
}

beforeEach(() => {
  vault.setState({ ...vault.getInitialState(), state: "unlocked" }, true);
  fleet.setState({ ...fleet.getInitialState(), ...snap, selectedTaskId: task.id, connected: true }, true);
  invoke.mockReset().mockResolvedValue(true);
});

afterEach(() => {
  fleet.setState(fleet.getInitialState(), true);
  vault.setState(vault.getInitialState(), true);
});

it.each(["Claude Code", "Codex"])("accepts only an original authorized %s plan and refreshes the task after receipt", async (agent) => {
  const tasks = [{ ...task, agentId: agent }];
  const runs = [{ ...run, leadAgent: agent }];
  fleet.setState({ tasks, runs });
  invoke.mockImplementationOnce(async (_, { request }) => reply(request.requestId))
    .mockResolvedValueOnce({ ...snap, runs, watermarkSeq: "42", subscriptionId: "new",
      tasks: [{ ...tasks[0], planOnly: false, revision: "2" }] });
  expect(await approve()).toBe(true);
  expect(approvals()).toHaveLength(1);
  expect(approvals()[0][1].request.params).toEqual({ runId: run.id, decision: "approve",
    expectedProjectId: run.projectId, expectedBaseRef: run.baseRef, approvedScope: required });
  expect(fleet.getState().tasks[0].planOnly).toBe(false);
  expect(invoke.mock.calls.some(([, args]) => args?.request?.command === "domain.execute")).toBe(false);
});

it("requires exactly one eligible root in a single active owner run at the command boundary", async () => {
  const original = fleet.getState();
  expect(branchPlanOwner(original, task.id)).toBeTruthy();
  for (const change of [
    { selectedTaskId: "other" }, { windowLabel: "second" }, { subscriptionId: null },
    { runs: [run, run] }, { tasks: [task, task] }, { runs: [{ ...run, state: "frozen" as const }] },
    { tasks: [task, { ...task, id: "sibling", planOnly: false }] }, { tasks: [{ ...task, attemptCount: 1 }] },
    { tasks: [{ ...task, requestedScope: [...required, "worktree:write"] }] },
    { tasks: [{ ...task, activeDispatchId: "other" }] }, { tasks: [{ ...task, parentTaskId: "parent" }] },
    { tasks: [{ ...task, dependsOn: ["dependency"] }] }, { runs: [{ ...run, leadAgent: "other" }] },
    { tasks: [{ ...task, planOnly: false, state: "completed" as const }] },
    { error: "offline" }, { loading: true }, { newRunOpen: true }, { settingsOpen: true },
    { watermarkSeq: "00" }, ...capabilities.map((c) => ({ capabilities: capabilities.filter((k) => c !== k) })),
  ]) {
    fleet.setState({ ...original, ...change }, true);
    expect(branchPlanOwner(fleet.getState(), task.id)).toBeNull();
    expect(await approve()).toBe(false);
  }
  fleet.setState(original, true);
  expect(await approve([...required, "worktree:write"])).toBe(false);
  expect(await approve(["worktree:read"])).toBe(false);
  expect(approvals()).toEqual([]);
});

it.each(["request", "next", "stale", "oversize", "extra", "mixed", "missing", "count", "run", "interval"])(
  "rejects an unbound or contradictory receipt (%s) and refuses to submit it again", async (conflict) => {
    invoke.mockImplementationOnce(async (_, { request }) => {
      const value = reply(request.requestId);
      switch (conflict) {
        case "request": return { ...value, requestId: "other" };
        case "next": return { ...value, next: "plan_cancelled" };
        case "stale": return { ...value, seq: "41" };
        case "oversize": return { ...value, seq: "18446744073709551616" };
        case "extra": return { ...value, result: { ...receipt, names: [] } };
        case "mixed": return { ...value, error: { code: "DENIED" } };
        case "missing": return { ...value, result: { ...receipt, branchListApproved: false } };
        case "count": return { ...value, result: { ...receipt, affectedTasks: 2 } };
        case "run": return { ...value, result: { ...receipt, runId: "other" } };
        default: return { ...value, seq: "42.0" };
      }
    });
    expect(await approve()).toBe(false);
    expect(fleet.getState().error).toBe("orch.error.branchListReceiptMissing");
    expect(await approve()).toBe(false);
    expect(approvals()).toHaveLength(1);
  },
);

it.each(["subscription", "lock", "project", "task"])("prevents a duplicate submit and discards the receipt after transient %s loss", async (kind) => {
  const finish = deferred();
  const pending = approve();
  expect(await approve()).toBe(false);
  expect(approvals()).toHaveLength(1);
  if (kind === "subscription") fleet.setState({ subscriptionId: "replacement" });
  if (kind === "lock") vault.setState({ transitionPending: true });
  if (kind === "project") fleet.setState({ runs: [{ ...run, projectId: "/other" }] });
  if (kind === "task") fleet.setState({ tasks: [{ ...task, updatedAtMs: 999 }] });
  vault.setState({ transitionPending: false });
  fleet.setState({ subscriptionId: snap.subscriptionId, runs: [run], tasks: [task] });
  finish(reply(approvals()[0][1].request.requestId));
  expect(await pending).toBe(false);
  expect(fleet.getState().error).toBe("orch.error.branchListReceiptMissing");
  expect(approvals()).toHaveLength(1);
});
