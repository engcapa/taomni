import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useOrchestrationStore as fleet } from "./orchestrationStore";
import { useVaultStore as vault } from "./vaultStore";
import { modelPlanKey, modelPlanOwner } from "./modelPlanOwner";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const required = ["worktree:read", "model.request"];
const capabilities = ["run.approve", "model.review", "model.responses", "model.gemini", "model.deepseekChat"];
const run = { id: "run", leadAgent: "Codex", projectId: "/safe", baseRef: "main", objective: "A question",
  state: "active" as const, createdAtMs: 41, policyVersion: "v1" };
const task = { id: "task", runId: run.id, title: "Read", agentId: run.leadAgent, branch: "topic", state: "ready" as const,
  planOnly: true, attemptCount: 0, retryFailureStreak: 0, createdAtMs: 42, updatedAtMs: 42, revision: "1", requestedScope: required };
const snap = { tasks: [task], runs: [run], capabilities, windowLabel: "main", generation: "profile", subscriptionId: "sub",
  watermarkSeq: "41", approvals: [], questions: [], settings: { maxConcurrentSlots: 4, activeSlots: 0 } };
const receipt = { runId: run.id, decision: "approve", affectedTasks: 1 };
const approve = (scope = required) => fleet.getState().approvePlan(run.id, "approve", run.projectId, run.baseRef, scope);
const status = () => fleet.getState().modelPlanChecks[modelPlanKey(snap.generation, run.id)]?.status;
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

it.each(["Claude Code", "Codex", "ACP · Gemini", "DeepSeek API"])(
  "accepts the original single read-only %s plan receipt and loads its task independently", async (agent) => {
    const tasks = [{ ...task, agentId: agent }];
    const runs = [{ ...run, leadAgent: agent }];
    fleet.setState({ tasks, runs });
    invoke.mockImplementationOnce(async (_, { request }) => reply(request.requestId))
      .mockResolvedValueOnce({ ...snap, runs, watermarkSeq: "42", subscriptionId: "next",
        tasks: [{ ...tasks[0], planOnly: false, revision: "2" }] });
    expect(await approve()).toBe(true);
    expect(approvals()).toHaveLength(1);
    expect(approvals()[0][1].request.params).toEqual({ runId: run.id, decision: "approve",
      expectedProjectId: run.projectId, expectedBaseRef: run.baseRef, approvedScope: required });
    expect(fleet.getState().tasks[0].planOnly).toBe(false);
    expect(status()).toBeUndefined();
    expect(invoke.mock.calls.some(([cmd]) => cmd === "orchestration_model_review")).toBe(false);
  },
);

it("requires an unambiguous root with a matching review and matching approved scope at the store boundary", async () => {
  const baseline = fleet.getState();
  expect(modelPlanOwner(baseline, task.id)).toBeTruthy();
  for (const change of [
    { selectedTaskId: "other" }, { subscriptionId: null }, { windowLabel: "detached" }, { loading: true },
    { settingsOpen: true }, { newRunOpen: true }, { runs: [run, run] }, { runs: [{ ...run, leadAgent: "Claude Code" }] },
    { tasks: [task, { ...task, id: "extra", state: "pending" as const }] }, { tasks: [task, task] },
    { tasks: [task, { ...task, id: "sibling", state: "completed" as const, planOnly: false }] },
    { tasks: [{ ...task, revision: "-1" }] }, { watermarkSeq: "18446744073709551616" },
    { tasks: [{ ...task, parentTaskId: "parent" }] }, { tasks: [{ ...task, activeDispatchId: "started" }] },
    { tasks: [{ ...task, requestedScope: ["worktree:read"] }] }, { tasks: [{ ...task, requestedScope: [...required, "fs.list"] }] },
    { capabilities: ["run.approve", "model.review"] }, { capabilities: ["model.responses", "model.review"] },
  ]) {
    fleet.setState({ ...baseline, ...change });
    expect(await approve()).toBe(false);
  }
  fleet.setState(baseline);
  expect(modelPlanOwner(baseline, task.id, { ...task, revision: "previous" })).toBeNull();
  for (const scope of [[], ["model.request"], ["worktree:read"], [...required, "worktree:write"], [...required, "model.request"]]) {
    expect(await approve(scope)).toBe(false);
  }
  expect(await fleet.getState().approvePlan(run.id, "approve", "/other", run.baseRef, required)).toBe(false);
  expect(await fleet.getState().approvePlan(run.id, "approve", run.projectId, "other", required)).toBe(false);
  expect(await fleet.getState().approvePlan(run.id, "approve", run.projectId, run.baseRef, required, "delegate")).toBe(false);
  expect(invoke).not.toHaveBeenCalled();
});

it.each([
  { requestId: "other" }, { next: "plan_cancelled" }, { next: undefined }, { seq: "41" }, { seq: undefined }, { seq: "0" }, { seq: "18446744073709551616" },
  { unrelated: "untrusted" }, { result: { ...receipt, decision: "cancel" } }, { result: { ...receipt, runId: "other" } },
  { result: { ...receipt, affectedTasks: 2 } }, { result: { ...receipt, directoryApproved: true } },
  { ok: false, result: undefined, seq: undefined, error: { code: "SCOPE_DENIED", retryable: false, messageKey: "orch.error.scopeDenied" } },
  { error: { code: "SCOPE_DENIED" } }, { ok: false, error: { code: "IPC", retryable: true, messageKey: "private" } },
])("requires an independent read after a conflicting receipt %j", async (change) => {
  invoke.mockImplementationOnce(async (_, { request }) => ({ ...reply(request.requestId), ...change }));
  expect(await approve()).toBe(false);
  expect(status()).toBe("unknown");
  expect(await approve()).toBe(false);
  expect(approvals()).toHaveLength(1);
  invoke.mockResolvedValueOnce({ ...snap, subscriptionId: "next" });
  await fleet.getState().refresh();
  expect(status()).toBeUndefined();
  expect(approvals()).toHaveLength(1);
});

it("blocks repeat approvals after acceptance even if the next snapshot still presents the plan", async () => {
  invoke.mockImplementationOnce(async (_, { request }) => reply(request.requestId)).mockResolvedValueOnce(snap);
  expect(await approve()).toBe(true);
  expect(status()).toBe("received");
  expect(await approve()).toBe(false);
  expect(approvals()).toHaveLength(1);
});

it.each(["vault", "selection", "subscription", "project", "permission", "error"])(
  "does not trust a success after transient %s loss while a decision is in flight", async (change) => {
    const resolve = deferred();
    const sent = approve();
    expect(status()).toBe("pending");
    const requestId = approvals()[0][1].request.requestId;
    if (change === "vault") vault.setState({ requiresUnlock: true });
    if (change === "selection") fleet.setState({ selectedTaskId: "another" });
    if (change === "subscription") fleet.setState({ subscriptionId: "temporary" });
    if (change === "project") fleet.setState({ runs: [{ ...run, projectId: "/another" }] });
    if (change === "error") fleet.setState({ error: "orch.error.resyncRequired" });
    if (change === "permission") fleet.setState({ capabilities: ["run.approve"] });
    fleet.setState({ ...snap, selectedTaskId: task.id, error: null });
    vault.setState({ requiresUnlock: false });
    expect(await approve()).toBe(false);
    resolve(reply(requestId));
    expect(await sent).toBe(false);
    expect(status()).toBe("unknown");
    expect(approvals()).toHaveLength(1);
    expect(invoke).toHaveBeenCalledTimes(1);
  },
);

it("does not treat a refresh started before the original approval reply as a later read", async () => {
  const finish = deferred();
  const sent = approve();
  const refreshed = deferred();
  const reading = fleet.getState().refresh();
  finish(reply(approvals()[0][1].request.requestId));
  expect(await sent).toBe(false);
  refreshed(snap);
  await reading;
  expect(status()).toBe("unknown");
  expect(await approve()).toBe(false);
  invoke.mockResolvedValueOnce(snap);
  await fleet.getState().refresh();
  expect(status()).toBeUndefined();
  expect(approvals()).toHaveLength(1);
});

it("keeps ordinary cancellation and non-model approvals on their original route", async () => {
  const refresh = vi.fn(async () => undefined);
  fleet.setState({ refresh });
  invoke.mockResolvedValue({ ok: true, result: {} });
  expect(await fleet.getState().approvePlan(run.id, "cancel", run.projectId, run.baseRef)).toBe(true);
  fleet.setState({ tasks: [{ ...task, requestedScope: ["worktree:read"] }] });
  expect(await approve(["worktree:read"])).toBe(true);
  expect(approvals().map(([, args]) => args.request.params.decision)).toEqual(["cancel", "approve"]);
  expect(refresh).toHaveBeenCalledTimes(2);
});

it.each(["missing", "duplicate", "unspecified", "stale"])(
  "retains an accepted decision when the %s projection does not confirm that the original plan ended", async (gap) => {
    const active = { ...task, revision: "2", planOnly: false };
    const tasks = gap === "missing" ? [] : gap === "duplicate" ? [active, task]
      : gap === "unspecified" ? [{ ...task, planOnly: undefined }] : [active];
    invoke.mockImplementationOnce(async (_, { request }) => reply(request.requestId))
      .mockResolvedValueOnce({ ...snap, tasks, watermarkSeq: gap === "stale" ? "41" : "42" });
    expect(await approve()).toBe(true);
    invoke.mockResolvedValueOnce({ ...snap, watermarkSeq: "42" });
    await fleet.getState().refresh();
    expect(status()).toBe("received");
    expect(await approve()).toBe(false);
    expect(approvals()).toHaveLength(1);
    invoke.mockResolvedValueOnce({ ...snap, watermarkSeq: "43", tasks: [active] });
    await fleet.getState().refresh();
    expect(status()).toBeUndefined();
  },
);

it("waits for a verified read after error, then accepts a new decision on a pending plan", async () => {
  fleet.setState({ error: "orch.error.resyncRequired" });
  expect(await approve()).toBe(false);
  expect(invoke).not.toHaveBeenCalled();
  invoke.mockResolvedValueOnce(snap);
  await fleet.getState().refresh();
  invoke.mockImplementationOnce(async (_, { request }) => reply(request.requestId)).mockResolvedValueOnce(snap);
  expect(await approve()).toBe(true);
  expect(approvals()).toHaveLength(1);
});
